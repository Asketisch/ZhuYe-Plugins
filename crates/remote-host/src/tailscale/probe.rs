//! Tailscale CLI 多候选探测、`status --json=true` 单命令解析与网卡 CGNAT IP 兜底检测。
//!
//! 修复策略：
//! 1. macOS 优先直调 `/Applications/Tailscale.app/Contents/MacOS/Tailscale` 原生二进制，绕开
//!    `/usr/local/bin/tailscale` `/bin/sh` 包装脚本与潜在冲突的 Homebrew CLI，失败再回退 `$PATH`；
//! 2. 去掉前置串行 `tailscale version` 子进程，直接跑 `status --json=true`（3000ms 超时）并从顶层
//!    `"Version"` 字段读取版本号；
//! 3. 候选均失败或超时时探测本机网络接口 `100.64.0.0/10` IP 写入诊断信息，不再误置 `installed: false`。

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;
use zhuye_remote_ipc::{
    DEFAULT_DAEMON_PORT, TAILSCALE_BIN_ENV, TailscalePeerDevice, TailscaleStatus,
    TailscaleUserProfile,
};

use super::whois::is_tailscale_or_loopback_ip;

/// 单次 `tailscale status --json=true` 最长等待时间（兼容冷启动或虚拟网卡唤醒）。
const PROBE_TIMEOUT: Duration = Duration::from_millis(3000);

/// 枚举并去重可用的 `tailscale` CLI 候选可执行文件路径（有序优先级）。
pub fn resolve_tailscale_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_if_new = |p: PathBuf| {
        if !p.as_os_str().is_empty() && seen.insert(p.clone()) {
            out.push(p);
        }
    };

    if let Some(ov) = std::env::var_os(TAILSCALE_BIN_ENV).filter(|v| !v.is_empty()) {
        push_if_new(PathBuf::from(ov));
        return out;
    }

    #[cfg(target_os = "macos")]
    {
        let mac_app_cli = PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale");
        if mac_app_cli.is_file() {
            push_if_new(mac_app_cli);
        }
    }

    let exe_name = if cfg!(target_os = "windows") {
        "tailscale.exe"
    } else {
        "tailscale"
    };

    let mut path_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_os) = std::env::var_os("PATH") {
        path_dirs.extend(std::env::split_paths(&path_os));
    }
    for extra in ["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/bin"] {
        let ep = PathBuf::from(extra);
        if !path_dirs.contains(&ep) {
            path_dirs.push(ep);
        }
    }
    for dir in path_dirs {
        let cand = dir.join(exe_name);
        if cand.is_file() {
            push_if_new(cand);
        }
    }

    #[cfg(target_os = "windows")]
    for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
            let cand = PathBuf::from(base).join("Tailscale").join("tailscale.exe");
            if cand.is_file() {
                push_if_new(cand);
            }
        }
    }

    drop(push_if_new);
    if out.is_empty() {
        out.push(PathBuf::from(exe_name));
    }
    out
}

/// 返回最高优先级的 `tailscale` 可执行路径（供快速路径与兼容单测调用）。
pub fn resolve_tailscale_bin() -> PathBuf {
    resolve_tailscale_candidates()
        .into_iter()
        .next()
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(target_os = "windows") {
                "tailscale.exe"
            } else {
                "tailscale"
            })
        })
}

/// 探测本地 Tailscale daemon 状态（始终安全降级，绝不阻塞启动）。
pub async fn detect() -> TailscaleStatus {
    match run_probe().await {
        Ok(mut status) => {
            status.suggested_remote_host = derive_suggested_host(&status);
            status
        }
        Err((has_bin, reason)) => {
            let local_ips = collect_local_tailscale_ipv4().await;
            let mut st = degraded(None, reason.clone());
            st.installed = has_bin;
            if !local_ips.is_empty() {
                st.ipv4 = local_ips;
                st.suggested_remote_host = derive_suggested_host(&st);
                st.message = Some(format!(
                    "{reason}（本机接口检测到 Tailscale IP: {}，可直接通过“手动 IP 直连”访问对端）",
                    st.ipv4.join(", ")
                ));
            }
            st
        }
    }
}

/// 返回本机服务运行与连接指引（附可选 HTTPS PWA 代理安全前提）。
pub async fn daemon_command_preview() -> String {
    format!(
        "tailscale up && listen <tailscale-ip>:{p} (optional HTTPS PWA with auth_token set & not same-user-plus-token: tailscale serve --bg {p})",
        p = DEFAULT_DAEMON_PORT
    )
}

fn short_version(raw: Option<&str>) -> Option<String> {
    let clean = raw?.trim().trim_start_matches(['v', 'V']);
    if clean.is_empty() {
        return None;
    }
    Some(clean.split('-').next().unwrap_or(clean).to_string())
}

/// 解析 `tailscale status --json=true` 原始字节为结构化 `TailscaleStatus`。
pub fn parse_status_json(bytes: &[u8], version: Option<String>) -> Result<TailscaleStatus, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("parse tailscale json: {e}"))?;

    let running = value
        .get("BackendState")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("Running"));
    let parsed_ver =
        version.or_else(|| short_version(value.get("Version").and_then(|v| v.as_str())));

    let self_obj = value.get("Self");
    let self_node_id = self_obj
        .and_then(|s| s.get("ID"))
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let dns_name = self_obj
        .and_then(|s| s.get("DNSName"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty());
    let host_name = self_obj
        .and_then(|s| s.get("HostName"))
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .filter(|s| !s.is_empty());
    let tailnet_name = value
        .get("MagicDNSSuffix")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            value
                .get("CurrentTailnet")
                .and_then(|t| t.get("Name"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned)
        });

    let self_uid = self_obj
        .and_then(|s| s.get("UserID"))
        .and_then(|v| v.as_i64());
    let user_map = parse_user_map(value.get("User"));
    let self_user = self_uid.and_then(|uid| user_map.get(&uid).cloned());

    let (ipv4, ipv6) = extract_ip_lists(
        value
            .get("TailscaleIPs")
            .or_else(|| self_obj.and_then(|s| s.get("TailscaleIPs"))),
    );

    let mut peers = Vec::new();
    if let Some(peer_obj) = value.get("Peer").and_then(|v| v.as_object()) {
        for (key, p) in peer_obj {
            let node_id = p
                .get("ID")
                .and_then(|v| v.as_str())
                .unwrap_or(key.as_str())
                .to_string();
            let p_host = p
                .get("HostName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let p_dns = p
                .get("DNSName")
                .and_then(|v| v.as_str())
                .map(|s| s.trim_end_matches('.').to_string())
                .filter(|s| !s.is_empty());
            if p_host.is_empty() && p_dns.is_none() {
                continue;
            }
            let p_uid = p.get("UserID").and_then(|v| v.as_i64());
            let is_same_user = self_uid.is_some_and(|su| p_uid == Some(su));
            let (p_v4, p_v6) = extract_ip_lists(p.get("TailscaleIPs"));
            let has_ssh_host_keys = p
                .get("sshHostKeys")
                .and_then(|v| v.as_array())
                .is_some_and(|arr| !arr.is_empty());
            peers.push(TailscalePeerDevice {
                node_id,
                host_name: if p_host.is_empty() {
                    p_dns
                        .as_deref()
                        .and_then(|d| d.split('.').next())
                        .unwrap_or("peer")
                        .to_string()
                } else {
                    p_host
                },
                dns_name: p_dns,
                os: p.get("OS").and_then(|v| v.as_str()).map(ToOwned::to_owned),
                user_id: p_uid,
                is_same_user,
                ipv4: p_v4,
                ipv6: p_v6,
                online: p.get("Online").and_then(|v| v.as_bool()).unwrap_or(false),
                active: p.get("Active").and_then(|v| v.as_bool()).unwrap_or(false),
                last_seen: p
                    .get("LastSeen")
                    .and_then(|v| v.as_str())
                    .map(ToOwned::to_owned),
                has_ssh_host_keys,
            });
        }
    }
    peers.sort_by(|a, b| {
        b.is_same_user
            .cmp(&a.is_same_user)
            .then_with(|| b.online.cmp(&a.online))
            .then_with(|| {
                a.host_name
                    .to_ascii_lowercase()
                    .cmp(&b.host_name.to_ascii_lowercase())
            })
    });

    let mut status = TailscaleStatus {
        installed: true,
        running,
        version: parsed_ver,
        dns_name,
        host_name,
        tailnet_name,
        ipv4,
        ipv6,
        suggested_remote_host: None,
        message: if !running {
            Some("Tailscale 已安装但当前未运行或尚未登录".to_string())
        } else {
            None
        },
        self_node_id,
        self_user,
        peers,
    };
    status.suggested_remote_host = derive_suggested_host(&status);
    Ok(status)
}

fn parse_user_map(val: Option<&serde_json::Value>) -> HashMap<i64, TailscaleUserProfile> {
    let mut map = HashMap::new();
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return map;
    };
    for (k, u) in obj {
        let uid = u
            .get("ID")
            .and_then(|v| v.as_i64())
            .or_else(|| k.parse::<i64>().ok());
        let Some(user_id) = uid else { continue };
        let login_name = u
            .get("LoginName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let display_name = u
            .get("DisplayName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&login_name)
            .to_string();
        let profile_pic_url = u
            .get("ProfilePicURL")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        map.insert(
            user_id,
            TailscaleUserProfile {
                user_id,
                login_name,
                display_name,
                profile_pic_url,
            },
        );
    }
    map
}

fn extract_ip_lists(val: Option<&serde_json::Value>) -> (Vec<String>, Vec<String>) {
    let mut ipv4 = Vec::new();
    let mut ipv6 = Vec::new();
    if let Some(addrs) = val.and_then(|v| v.as_array()) {
        for ip in addrs {
            if let Some(s) = ip.as_str() {
                if s.contains(':') {
                    ipv6.push(s.to_string());
                } else {
                    ipv4.push(s.to_string());
                }
            }
        }
    }
    (ipv4, ipv6)
}

async fn run_one_candidate(bin: &Path) -> Result<TailscaleStatus, (bool, String)> {
    let mut st_cmd = Command::new(bin);
    st_cmd
        .kill_on_drop(true)
        .args(["status", "--json=true"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::win_process::apply_windows_no_window_tokio(&mut st_cmd);
    let output = tokio::time::timeout(PROBE_TIMEOUT, st_cmd.output())
        .await
        .map_err(|_| (true, format!("{} status --json 超时 (>3s)", bin.display())))?
        .map_err(|e| {
            let exists = bin.is_file();
            (exists, format!("启动 {} 失败: {e}", bin.display()))
        })?;

    if output.status.success() {
        return parse_status_json(&output.stdout, None).map_err(|e| (true, e));
    }

    // 部分离线状态下 tailscale status --json=true 仍可能输出 JSON 并以非 0 退出；先尝试解析 JSON。
    if !output.stdout.is_empty()
        && let Ok(parsed) = parse_status_json(&output.stdout, None)
    {
        return Ok(parsed);
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let msg = if stderr.is_empty() {
        format!("{} status 退出码 {:?}", bin.display(), output.status.code())
    } else {
        stderr
    };
    Err((true, msg))
}

async fn run_probe() -> Result<TailscaleStatus, (bool, String)> {
    let candidates = resolve_tailscale_candidates();
    let mut any_exists = false;
    let mut last_err = "未找到 tailscale CLI 可执行文件".to_string();

    for bin in candidates {
        match run_one_candidate(&bin).await {
            Ok(status) => return Ok(status),
            Err((exists, reason)) => {
                any_exists |= exists;
                last_err = reason;
            }
        }
    }
    Err((any_exists, last_err))
}

/// 兜底探测本机网络接口中是否已激活 Tailscale CGNAT IPv4（`100.64.0.0/10`）。
pub(crate) async fn collect_local_tailscale_ipv4() -> Vec<String> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("/sbin/ifconfig");
        c.arg("-a");
        c
    } else if cfg!(target_os = "linux") {
        let mut c = Command::new("ip");
        c.args(["-4", "-o", "addr", "show"]);
        c
    } else {
        Command::new("ipconfig")
    };
    cmd.kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_millis(800), cmd.output()).await else {
        return Vec::new();
    };
    parse_cgnat_ips_from_iface_text(&String::from_utf8_lossy(&out.stdout))
}

/// 从 `ifconfig` / `ip addr` / `ipconfig` 文本中提取不重复的非回环 `100.64.0.0/10` 地址。
pub fn parse_cgnat_ips_from_iface_text(text: &str) -> Vec<String> {
    let mut ips = Vec::new();
    for raw_tok in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        if raw_tok.matches('.').count() != 3 {
            continue;
        }
        if let Ok(v4) = raw_tok.parse::<Ipv4Addr>() {
            let ip = std::net::IpAddr::V4(v4);
            if !v4.is_loopback()
                && is_tailscale_or_loopback_ip(ip)
                && !ips.contains(&raw_tok.to_string())
            {
                ips.push(raw_tok.to_string());
            }
        }
    }
    ips
}

fn derive_suggested_host(status: &TailscaleStatus) -> Option<String> {
    if let Some(dns) = &status.dns_name {
        return Some(format!("{dns}:{}", DEFAULT_DAEMON_PORT));
    }
    if let Some(ip) = status.ipv4.first() {
        return Some(format!("{ip}:{}", DEFAULT_DAEMON_PORT));
    }
    None
}

fn degraded(version: Option<String>, message: String) -> TailscaleStatus {
    TailscaleStatus {
        installed: false,
        running: false,
        version,
        dns_name: None,
        host_name: None,
        tailnet_name: None,
        ipv4: Vec::new(),
        ipv6: Vec::new(),
        suggested_remote_host: None,
        message: Some(message),
        self_node_id: None,
        self_user: None,
        peers: Vec::new(),
    }
}
