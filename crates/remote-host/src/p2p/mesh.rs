//! Tailscale 多候选探测（IPv4 -> MagicDNS -> IPv6）、6s DERP 超时、手动 IP 直连与持久化管理。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Mutex;
use zhuye_remote_ipc::{
    DEFAULT_DAEMON_PORT, DiscoveredTailscalePeer, HostReverseReq, HostReverseResp,
    RemoteSessionInfo, TailscaleMeshDiscovery, TailscalePeerDevice, TailscalePeerEndpoint,
    parse_tailscale_peer_key, tailscale_peer_key,
};

pub use super::probe::normalize_manual_base_url;
use super::probe::{candidate_base_urls, probe_urls_sequence};
use super::ws_client::TailscaleSessionHandle;
use crate::runtime_state::{SidecarState, write_atomic};
use crate::tailscale;

/// 内存中保活的 Tailscale 端点与 P2P 会话集合。
#[derive(Clone, Default)]
pub struct P2pManager {
    inner: Arc<Mutex<P2pManagerInner>>,
}

#[derive(Default)]
pub(crate) struct P2pManagerInner {
    pub endpoints: HashMap<String, TailscalePeerEndpoint>,
    pub sessions: HashMap<String, Arc<TailscaleSessionHandle>>,
    pub rollout_cache: HashMap<String, Vec<zhuye_protocol::RolloutRecord>>,
    pub session_running_cache: HashMap<String, bool>,
}

impl P2pManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) async fn inner_lock(&self) -> tokio::sync::MutexGuard<'_, P2pManagerInner> {
        self.inner.lock().await
    }

    pub async fn register_endpoint(
        &self,
        state: &SidecarState,
        ep: TailscalePeerEndpoint,
    ) -> String {
        let key = tailscale_peer_key(&ep.node_id);
        {
            let mut g = self.inner.lock().await;
            g.endpoints.insert(key.clone(), ep.clone());
        }
        if !state.is_isolated()
            && let Some(path) = peers_file(state)
        {
            let mut disk = load_persisted_peers(state);
            disk.insert(key.clone(), ep);
            let list: Vec<&TailscalePeerEndpoint> = disk.values().collect();
            if let Ok(json) = serde_json::to_string_pretty(&list) {
                let _ = write_atomic(&path, json.as_bytes());
            }
        }
        key
    }

    pub async fn resolve_endpoint(
        &self,
        state: &SidecarState,
        host_key: &str,
    ) -> Option<TailscalePeerEndpoint> {
        let node_id = parse_tailscale_peer_key(host_key)?;
        let key = tailscale_peer_key(node_id);
        let mut g = self.inner.lock().await;
        if let Some(ep) = g.endpoints.get(&key) {
            return Some(ep.clone());
        }
        if !state.is_isolated()
            && let Some(ep) = load_persisted_peers(state).remove(&key)
        {
            g.endpoints.insert(key, ep.clone());
            return Some(ep);
        }
        None
    }

    pub async fn active_sessions(&self) -> Vec<RemoteSessionInfo> {
        let g = self.inner.lock().await;
        g.sessions
            .iter()
            .map(|(sid, h)| RemoteSessionInfo {
                sid: sid.clone(),
                host: h.peer_key.clone(),
                cwd: h.current_cwd(),
                is_foreground: false,
                connected: h.is_connected(),
                disconnect_reason: h.disconnect_reason(),
            })
            .collect()
    }
}

fn peers_file(state: &SidecarState) -> Option<PathBuf> {
    state.data_path(&["tailscale-peers.json"])
}

pub fn load_persisted_peers(state: &SidecarState) -> HashMap<String, TailscalePeerEndpoint> {
    let Some(path) = peers_file(state) else {
        return HashMap::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str::<Vec<TailscalePeerEndpoint>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .map(|ep| (tailscale_peer_key(&ep.node_id), ep))
        .collect()
}

async fn probe_single_peer(
    peer: TailscalePeerDevice,
    port: u16,
    auth_token: Option<String>,
) -> DiscoveredTailscalePeer {
    let display = if !peer.host_name.is_empty() {
        peer.host_name.clone()
    } else {
        peer.dns_name
            .clone()
            .unwrap_or_else(|| peer.node_id.clone())
    };
    let mut ips = peer.ipv4.clone();
    ips.extend(peer.ipv6.iter().cloned());
    let urls = candidate_base_urls(&peer, port);
    let fallback_base = urls.first().cloned().unwrap_or_default();

    if !peer.online {
        return DiscoveredTailscalePeer {
            node_id: peer.node_id.clone(),
            peer_key: tailscale_peer_key(&peer.node_id),
            display_name: display,
            dns_name: peer.dns_name.unwrap_or_default(),
            host_name: peer.host_name,
            tailscale_ips: ips,
            os: peer.os.unwrap_or_default(),
            online: false,
            same_user: peer.is_same_user,
            has_ssh_host_keys: peer.has_ssh_host_keys,
            owner_login: String::new(),
            owner_display_name: String::new(),
            profile_pic_url: None,
            server_port: port,
            base_url: fallback_base,
            service_reachable: false,
            share_workspaces: false,
            allow_remote_write: false,
            desktop_version: None,
            submodule_version: None,
            workspaces: Vec::new(),
            probe_error: Some("设备在 Tailnet 中离线".to_string()),
            latency_ms: None,
            manual: false,
        };
    }

    match probe_urls_sequence(&urls, &display, auth_token.as_deref()).await {
        Ok((chosen_url, ident, workspaces, ms)) => DiscoveredTailscalePeer {
            // 修复原因/依据：CLI 探测到的 peer.node_id 为权威标识，防止远端伪造 ident.node_id 覆写其他节点条目。
            node_id: peer.node_id.clone(),
            peer_key: tailscale_peer_key(&peer.node_id),
            display_name: if ident.host_name.is_empty() {
                display
            } else {
                ident.host_name.clone()
            },
            dns_name: if ident.dns_name.is_empty() {
                peer.dns_name.unwrap_or_default()
            } else {
                ident.dns_name
            },
            host_name: peer.host_name,
            tailscale_ips: if ident.tailscale_ips.is_empty() {
                ips
            } else {
                ident.tailscale_ips
            },
            os: if ident.os.is_empty() {
                peer.os.unwrap_or_default()
            } else {
                ident.os
            },
            online: true,
            same_user: peer.is_same_user,
            has_ssh_host_keys: peer.has_ssh_host_keys,
            owner_login: ident.login_name,
            owner_display_name: ident.display_name,
            profile_pic_url: ident.profile_pic_url,
            server_port: ident.server_port,
            base_url: chosen_url,
            service_reachable: true,
            share_workspaces: ident.share_workspaces,
            allow_remote_write: ident.allow_remote_write,
            desktop_version: Some(ident.desktop_version),
            submodule_version: Some(ident.submodule_version),
            workspaces,
            probe_error: None,
            latency_ms: Some(ms),
            manual: false,
        },
        Err(reason) => DiscoveredTailscalePeer {
            node_id: peer.node_id.clone(),
            peer_key: tailscale_peer_key(&peer.node_id),
            display_name: display,
            dns_name: peer.dns_name.unwrap_or_default(),
            host_name: peer.host_name,
            tailscale_ips: ips,
            os: peer.os.unwrap_or_default(),
            online: true,
            same_user: peer.is_same_user,
            has_ssh_host_keys: peer.has_ssh_host_keys,
            owner_login: String::new(),
            owner_display_name: String::new(),
            profile_pic_url: None,
            server_port: port,
            base_url: fallback_base,
            service_reachable: false,
            share_workspaces: false,
            allow_remote_write: false,
            desktop_version: None,
            submodule_version: None,
            workspaces: Vec::new(),
            probe_error: Some(reason),
            latency_ms: None,
            manual: false,
        },
    }
}

/// 手动通过 `IP` / `IP:port` / `URL` 直接探测并持久化对端桌面节点（不依赖本机 Tailscale CLI）。
pub async fn probe_manual_peer(
    state: &SidecarState,
    p2p: &P2pManager,
    raw_target: &str,
    port_override: Option<u16>,
) -> Result<DiscoveredTailscalePeer, String> {
    // 修复原因/依据：手动或持久化节点探测不得自动携带本机 auth_token，防止凭据泄漏到未授权对端。
    probe_manual_peer_inner(state, p2p, raw_target, port_override, None, false, false).await
}

/// 供 MCP 工具调用的手动探测入口：校验目标属于 Tailscale CGNAT/ULA/`*.ts.net`，且绝不自动发送本机 `auth_token`。
pub async fn probe_manual_peer_mcp(
    state: &SidecarState,
    p2p: &P2pManager,
    raw_target: &str,
    port_override: Option<u16>,
    peer_token: Option<&str>,
) -> Result<DiscoveredTailscalePeer, String> {
    probe_manual_peer_inner(
        state,
        p2p,
        raw_target,
        port_override,
        peer_token,
        false,
        true,
    )
    .await
}

async fn probe_manual_peer_inner(
    state: &SidecarState,
    p2p: &P2pManager,
    raw_target: &str,
    port_override: Option<u16>,
    explicit_peer_token: Option<&str>,
    allow_local_token_for_tailnet: bool,
    require_tailscale_target: bool,
) -> Result<DiscoveredTailscalePeer, String> {
    let base_url = normalize_manual_base_url(raw_target, port_override)?;
    let is_ts = super::probe::is_tailscale_url(&base_url);
    if require_tailscale_target && !is_ts {
        return Err(
            "安全限制：MCP tailscale_probe_peer 仅允许探测 Tailscale 网段（100.64.0.0/10、fd7a:115c:a1e0::/48）或 *.ts.net 地址"
                .to_string(),
        );
    }
    let cfg = state.config();
    // 修复原因/依据：严禁将本机 cfg.auth_token 自动发往任意目标地址或未经授权的 MCP 探测目标。
    let effective_token: Option<String> = explicit_peer_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            if allow_local_token_for_tailnet && is_ts {
                cfg.auth_token.clone()
            } else {
                None
            }
        });
    let (url_ok, ident, workspaces, ms) = probe_urls_sequence(
        std::slice::from_ref(&base_url),
        &base_url,
        effective_token.as_deref(),
    )
    .await?;

    let node_id = if ident.node_id.is_empty() {
        url_ok.clone()
    } else {
        ident.node_id.clone()
    };
    let display_name = if !ident.host_name.is_empty() {
        ident.host_name.clone()
    } else if !ident.dns_name.is_empty() {
        ident.dns_name.clone()
    } else {
        raw_target.trim().to_string()
    };
    let discovered = DiscoveredTailscalePeer {
        node_id: node_id.clone(),
        peer_key: tailscale_peer_key(&node_id),
        display_name,
        dns_name: ident.dns_name,
        host_name: ident.host_name,
        tailscale_ips: ident.tailscale_ips,
        os: ident.os,
        online: true,
        same_user: true,
        has_ssh_host_keys: false,
        owner_login: ident.login_name,
        owner_display_name: ident.display_name,
        profile_pic_url: ident.profile_pic_url,
        server_port: ident.server_port,
        base_url: url_ok,
        service_reachable: true,
        share_workspaces: ident.share_workspaces,
        allow_remote_write: ident.allow_remote_write,
        desktop_version: Some(ident.desktop_version),
        submodule_version: Some(ident.submodule_version),
        workspaces,
        probe_error: None,
        latency_ms: Some(ms),
        manual: true,
    };
    let ep = discovered.to_endpoint(effective_token);
    p2p.register_endpoint(state, ep).await;
    Ok(discovered)
}

/// 扫描本机 Tailscale 身份、同账号对端节点，并并发探测已持久化/手动指定对端。
pub async fn discover_mesh(
    state: &SidecarState,
    p2p: &P2pManager,
    local_server_port: Option<u16>,
    extra_manual_targets: &[String],
) -> TailscaleMeshDiscovery {
    let cfg = state.config();
    let local_status = tailscale::detect().await;
    let port = if cfg.port == 0 {
        DEFAULT_DAEMON_PORT
    } else {
        cfg.port
    };

    let mut probed = futures_util::future::join_all(
        local_status
            .peers
            .iter()
            .filter(|p| p.is_same_user)
            .cloned()
            // 修复原因/依据：与手动探测一致，确认对端确为 ZhuYe 前不得主动携带本机 auth_token，
            // 防止同账号设备上的未授权进程窃取本机口令。
            .map(|p| probe_single_peer(p, port, None)),
    )
    .await;

    for peer in &probed {
        if peer.service_reachable {
            let tok = if super::probe::is_tailscale_url(&peer.base_url) {
                cfg.auth_token.clone()
            } else {
                None
            };
            let ep = peer.to_endpoint(tok);
            p2p.register_endpoint(state, ep).await;
        }
    }

    // 合并配置 `manual_peers` 与额外目标以及已持久化的手动节点（保留已保存的 peer token）。
    let mut manual_targets: Vec<(String, Option<String>)> = Vec::new();
    for raw in cfg
        .manual_peers
        .split([',', ';', '\n'])
        .chain(extra_manual_targets.iter().map(String::as_str))
    {
        if !raw.trim().is_empty()
            && let Ok(u) = normalize_manual_base_url(raw, Some(port))
            && !manual_targets.iter().any(|(eu, _)| eu == &u)
        {
            manual_targets.push((u, None));
        }
    }
    for ep in load_persisted_peers(state).into_values() {
        let already = probed.iter().any(|p| p.node_id == ep.node_id);
        if !already {
            if let Some((_, tok_slot)) =
                manual_targets.iter_mut().find(|(eu, _)| eu == &ep.base_url)
            {
                if tok_slot.is_none() {
                    *tok_slot = ep.auth_token;
                }
            } else {
                manual_targets.push((ep.base_url, ep.auth_token));
            }
        }
    }

    for (target, saved_token) in manual_targets {
        let already_covered = probed
            .iter()
            .any(|p| p.service_reachable && p.base_url == target);
        if !already_covered
            && let Ok(manual_peer) = probe_manual_peer_inner(
                state,
                p2p,
                &target,
                None,
                saved_token.as_deref(),
                false,
                false,
            )
            .await
        {
            if let Some(slot) = probed.iter_mut().find(|p| p.node_id == manual_peer.node_id) {
                *slot = manual_peer;
            } else {
                probed.push(manual_peer);
            }
        }
    }

    probed.sort_by(|a, b| {
        b.service_reachable
            .cmp(&a.service_reachable)
            .then_with(|| b.online.cmp(&a.online))
            .then_with(|| {
                a.display_name
                    .to_ascii_lowercase()
                    .cmp(&b.display_name.to_ascii_lowercase())
            })
    });

    let local_shared_workspaces = match state
        .call_host(HostReverseReq::ListLocalSharedWorkspaces)
        .await
    {
        Ok(HostReverseResp::SharedWorkspaces(list)) => list,
        _ => Vec::new(),
    };

    TailscaleMeshDiscovery {
        local_status,
        local_server_port,
        local_shared_workspaces,
        peers: probed,
    }
}
