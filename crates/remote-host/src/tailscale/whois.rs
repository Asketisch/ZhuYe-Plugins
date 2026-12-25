//! Tailscale 对端网段校验与 `tailscale whois --json` 同用户鉴权实现。

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use super::probe::resolve_tailscale_candidates;

const WHOIS_TIMEOUT: Duration = Duration::from_millis(3000);
const WHOIS_CACHE_TTL: Duration = Duration::from_secs(30);

/// `tailscale whois --json` 解析后的来访节点与用户身份。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleWhoisInfo {
    pub user_id: i64,
    pub login_name: String,
    pub display_name: String,
    pub node_id: String,
    pub node_name: String,
}

type WhoisCache = HashMap<(PathBuf, IpAddr), (Instant, TailscaleWhoisInfo)>;
static WHOIS_CACHE: LazyLock<Mutex<WhoisCache>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// 判断 IP 是否属于本机回环或 Tailscale 虚拟网段（`100.64.0.0/10` / `fd7a:115c:a1e0::/48`）。
pub fn is_tailscale_or_loopback_ip(ip: IpAddr) -> bool {
    if ip.is_loopback() {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            let bits = u32::from(v4);
            (bits & 0xffc0_0000) == 0x6440_0000
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_tailscale_or_loopback_ip(IpAddr::V4(mapped));
            }
            let seg = v6.segments();
            seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
        }
    }
}

/// 解析 `tailscale whois --json <ip>` 原始输出。
pub fn parse_whois_json(bytes: &[u8]) -> Result<TailscaleWhoisInfo, String> {
    let v: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("parse whois json: {e}"))?;
    let profile = v.get("UserProfile");
    let user_id = profile
        .and_then(|p| p.get("ID"))
        .and_then(|x| x.as_i64())
        .or_else(|| {
            v.get("Node")
                .and_then(|n| n.get("User"))
                .and_then(|x| x.as_i64())
        })
        .ok_or_else(|| "whois output missing user_id".to_string())?;
    let login_name = profile
        .and_then(|p| p.get("LoginName"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let display_name = profile
        .and_then(|p| p.get("DisplayName"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&login_name)
        .to_string();
    let node = v.get("Node");
    let node_id = node
        .and_then(|n| n.get("ID"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let node_name = node
        .and_then(|n| n.get("ComputedName"))
        .or_else(|| node.and_then(|n| n.get("Name")))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim_end_matches('.')
        .to_string();
    Ok(TailscaleWhoisInfo {
        user_id,
        login_name,
        display_name,
        node_id,
        node_name,
    })
}

/// 查询来访 IP 对应的 Tailscale 用户与节点（支持多候选二进制回退与 30s 短缓存）。
pub async fn whois_peer_ip(peer_ip: IpAddr) -> Result<TailscaleWhoisInfo, String> {
    let candidates = resolve_tailscale_candidates();
    let mut last_err = "no tailscale binary candidate".to_string();
    let ip_str = peer_ip.to_string();

    for bin in candidates {
        {
            let mut guard = WHOIS_CACHE.lock();
            guard.retain(|_, (ts, _)| ts.elapsed() < WHOIS_CACHE_TTL);
            if let Some((_, cached)) = guard.get(&(bin.clone(), peer_ip)) {
                return Ok(cached.clone());
            }
        }

        let mut cmd = Command::new(&bin);
        cmd.kill_on_drop(true)
            .args(["whois", "--json", &ip_str])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::win_process::apply_windows_no_window_tokio(&mut cmd);

        let Ok(out_res) = tokio::time::timeout(WHOIS_TIMEOUT, cmd.output()).await else {
            last_err = format!("{} whois timed out for {ip_str}", bin.display());
            continue;
        };
        let out = match out_res {
            Ok(o) => o,
            Err(e) => {
                last_err = format!("spawn {} whois failed: {e}", bin.display());
                continue;
            }
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            last_err = format!("tailscale whois failed for {ip_str}: {}", err.trim());
            continue;
        }
        let info = match parse_whois_json(&out.stdout) {
            Ok(i) => i,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let mut guard = WHOIS_CACHE.lock();
        guard.retain(|_, (ts, _)| ts.elapsed() < WHOIS_CACHE_TTL);
        if guard.len() >= 256 {
            guard.clear();
        }
        guard.insert((bin, peer_ip), (Instant::now(), info.clone()));
        return Ok(info);
    }

    Err(last_err)
}

/// 校验来访 IP 属于同一 Tailscale 账户 `expected_user_id`。
pub async fn verify_same_user_peer(
    peer_ip: IpAddr,
    expected_user_id: i64,
) -> Result<TailscaleWhoisInfo, String> {
    if !is_tailscale_or_loopback_ip(peer_ip) {
        return Err(format!("peer IP {peer_ip} is not in Tailscale CGNAT/ULA"));
    }
    let info = whois_peer_ip(peer_ip).await?;
    if info.user_id != expected_user_id {
        return Err(format!(
            "tailscale user mismatch: peer={} ({}) != self={expected_user_id}",
            info.user_id, info.login_name
        ));
    }
    Ok(info)
}
