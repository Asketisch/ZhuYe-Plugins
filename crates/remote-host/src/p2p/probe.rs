//! Tailscale 多候选地址拼装、手动地址标准化与顺次探测（适配 DERP 中继延迟）。

use std::net::IpAddr;
use std::time::{Duration, Instant};

use zhuye_remote_ipc::{DEFAULT_DAEMON_PORT, SharedWorkspaceEntry, TailscalePeerDevice};

use super::client;

/// 单对端 P2P HTTP 探测超时：适配 DERP(lax) 320ms RTT + 两次连续/复用请求余量。
const PEER_PROBE_TIMEOUT: Duration = Duration::from_secs(6);

/// 标准化手动输入的地址或 URL 为 `http(s)://host:port`。
pub fn normalize_manual_base_url(raw: &str, port_override: Option<u16>) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("对端 IP 或地址不能为空".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("对端地址包含非法控制字符".to_string());
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if let Ok(ip6) = trimmed.parse::<std::net::Ipv6Addr>() {
        let port = port_override.unwrap_or(DEFAULT_DAEMON_PORT);
        return Ok(format!("http://[{ip6}]:{port}"));
    } else if trimmed.starts_with('[') && !trimmed.contains("]:") {
        let port = port_override.unwrap_or(DEFAULT_DAEMON_PORT);
        format!("http://{trimmed}:{port}")
    } else if trimmed.contains(':') {
        format!("http://{trimmed}")
    } else {
        let port = port_override.unwrap_or(DEFAULT_DAEMON_PORT);
        format!("http://{trimmed}:{port}")
    };

    let parsed = url::Url::parse(&with_scheme).map_err(|e| format!("无效的对端 URL: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "对端 URL 缺少主机名/IP".to_string())?;
    let port = port_override
        .or_else(|| parsed.port())
        .unwrap_or(DEFAULT_DAEMON_PORT);
    let host_fmt = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    Ok(format!("{}://{host_fmt}:{port}", parsed.scheme()))
}

pub(super) fn candidate_base_urls(peer: &TailscalePeerDevice, port: u16) -> Vec<String> {
    let mut urls = Vec::new();
    for ip4 in &peer.ipv4 {
        urls.push(format!("http://{ip4}:{port}"));
    }
    if let Some(dns) = peer
        .dns_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        urls.push(format!("http://{dns}:{port}"));
    }
    for ip6 in &peer.ipv6 {
        let clean = ip6.trim().trim_matches(['[', ']']);
        if clean.parse::<IpAddr>().is_ok() {
            urls.push(format!("http://[{clean}]:{port}"));
        }
    }
    urls
}

pub(super) async fn probe_urls_sequence(
    candidates: &[String],
    display_name: &str,
    auth_token: Option<&str>,
) -> Result<
    (
        String,
        zhuye_remote_ipc::TailscalePeerIdentity,
        Vec<SharedWorkspaceEntry>,
        u64,
    ),
    String,
> {
    let mut last_err = "无可用连接地址".to_string();
    for base_url in candidates {
        let started = Instant::now();
        let fut = async {
            let ident = client::fetch_identity_at(base_url, display_name, auth_token).await?;
            let workspaces = if ident.share_workspaces {
                client::fetch_workspaces_at(base_url, display_name, auth_token)
                    .await
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            Ok::<_, String>((ident, workspaces))
        };
        match tokio::time::timeout(PEER_PROBE_TIMEOUT, fut).await {
            Ok(Ok((ident, workspaces))) => {
                let ms = started.elapsed().as_millis().max(1) as u64;
                return Ok((base_url.clone(), ident, workspaces, ms));
            }
            Ok(Err(e)) => {
                last_err = format!("{base_url}: {e}");
            }
            Err(_) => {
                last_err = format!("{base_url}: 连接超时 (>6s，可能经 DERP 中继或服务未开启)");
            }
        }
    }
    Err(last_err)
}
