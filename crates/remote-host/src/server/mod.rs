//! Tailscale P2P 与 HTTP `/status` 服务端（支持 HTTP/1.1 Keep-Alive 与实时身份热刷新）。

pub mod auth;
mod http;
pub mod ws_bridge;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{RwLock, watch};
use zhuye_remote_ipc::{
    HostReverseReq, HostReverseResp, SidecarPushEvent, TailscalePeerIdentity, TailscaleStatus,
};

use self::auth::{
    AuthOutcome, authorize_request, extract_request_token, json_err, parse_query_map,
};
use self::http::{
    KEEPALIVE_IDLE_TIMEOUT, MAX_BODY_BYTES, parse_http_headers, peek_headers, write_json_response,
    write_unauthorized,
};
pub use self::ws_bridge::WsRelayHub;
use self::ws_bridge::{handle_ws_pty, handle_ws_session};
use crate::runtime_state::SidecarState;
use crate::tailscale;

const TS_IDENTITY_TTL: Duration = Duration::from_secs(30);
const TS_RETRY_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Default)]
struct CachedTsIdentity {
    fetched_at: Option<Instant>,
    status: Option<TailscaleStatus>,
}

struct ServerContext {
    state: SidecarState,
    hub: WsRelayHub,
    ts_cache: RwLock<CachedTsIdentity>,
    port: u16,
}

impl ServerContext {
    async fn current_tailscale(&self) -> TailscaleStatus {
        {
            let guard = self.ts_cache.read().await;
            if let (Some(ts_at), Some(st)) = (guard.fetched_at, guard.status.as_ref()) {
                let ttl = if st.self_user.is_some() {
                    TS_IDENTITY_TTL
                } else {
                    TS_RETRY_COOLDOWN
                };
                if ts_at.elapsed() < ttl {
                    return st.clone();
                }
            }
        }
        let fresh = tailscale::detect().await;
        let mut guard = self.ts_cache.write().await;
        guard.fetched_at = Some(Instant::now());
        guard.status = Some(fresh.clone());
        fresh
    }
}

pub fn running_port(state: &SidecarState) -> Option<u16> {
    state.server_port()
}

pub async fn start_global(state: SidecarState, hub: WsRelayHub, port: u16) -> Result<u16, String> {
    stop_global(&state).await;
    let (bound, stop_tx) = start_with_options(state.clone(), hub, port, true)
        .await
        .map_err(|e| format!("bind status/P2P server failed: {e}"))?;
    state.set_server_stop(Some(stop_tx)).await;
    state.push_event(SidecarPushEvent::StatusServerStateChanged { port: Some(bound) });
    Ok(bound)
}

pub async fn stop_global(state: &SidecarState) {
    if let Some(tx) = state.take_server_stop().await {
        let _ = tx.send(true);
    }
    state.set_server_port(0);
    state.push_event(SidecarPushEvent::StatusServerStateChanged { port: None });
}

pub async fn start_with_options(
    state: SidecarState,
    hub: WsRelayHub,
    port: u16,
    update_global: bool,
) -> std::io::Result<(u16, watch::Sender<bool>)> {
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?.port();
    let initial_ts = if state.is_isolated() {
        None
    } else {
        Some(tailscale::detect().await)
    };
    let (stop_tx, mut stop_rx) = watch::channel(false);
    if update_global {
        state.set_server_port(bound);
    }

    let state_loop = state.clone();
    let ctx = Arc::new(ServerContext {
        state,
        hub,
        ts_cache: RwLock::new(CachedTsIdentity {
            fetched_at: initial_ts.as_ref().map(|_| Instant::now()),
            status: initial_ts,
        }),
        port: bound,
    });

    tokio::spawn(async move {
        tracing::info!(port = bound, "zhuye-remote-host P2P server listening");
        loop {
            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        break;
                    }
                }
                accept = listener.accept() => match accept {
                    Ok((stream, peer)) => {
                        let c = Arc::clone(&ctx);
                        tokio::spawn(async move {
                            handle_connection(stream, peer, c).await;
                        });
                    }
                    Err(e) => {
                        tracing::warn!("remote-host server accept error: {e}");
                        break;
                    }
                }
            }
        }
        if update_global {
            state_loop.set_server_port(0);
        }
    });

    Ok((bound, stop_tx))
}

async fn handle_connection(mut stream: TcpStream, peer: SocketAddr, ctx: Arc<ServerContext>) {
    let mut first = true;
    loop {
        let wait = if first {
            Duration::from_secs(5)
        } else {
            KEEPALIVE_IDLE_TIMEOUT
        };
        first = false;

        let Some(peeked) = peek_headers(&stream, wait).await else {
            return;
        };
        let Some(parsed) = parse_http_headers(&peeked) else {
            let _ = write_json_response(
                &mut stream,
                400,
                json_err(400, "malformed http request").1,
                false,
            )
            .await;
            return;
        };

        let cfg = ctx.state.config();
        let provided_token = extract_request_token(&parsed.headers, parsed.query.as_deref());
        let ts_live = if peer.ip().is_loopback() || parsed.path == "/v1/identity" {
            None
        } else {
            Some(ctx.current_tailscale().await)
        };
        let self_user_id = ts_live
            .as_ref()
            .and_then(|ts| ts.self_user.as_ref().map(|u| u.user_id));

        match authorize_request(
            peer.ip(),
            cfg.trust_mode,
            cfg.auth_token.as_deref(),
            self_user_id,
            provided_token.as_deref(),
        )
        .await
        {
            AuthOutcome::Allowed => {}
            AuthOutcome::Unauthorized(msg) => {
                let _ = write_unauthorized(&mut stream, msg).await;
                return;
            }
            AuthOutcome::Forbidden(msg) => {
                let _ = write_json_response(&mut stream, 403, json_err(403, &msg).1, false).await;
                return;
            }
        }

        let query_map = parse_query_map(parsed.query.as_deref());

        if parsed.method == "GET"
            && (parsed.path == "/v1/ws/session" || parsed.path == "/v1/ws/pty")
        {
            if !parsed.is_ws_upgrade {
                let _ = write_json_response(
                    &mut stream,
                    426,
                    json_err(426, "websocket upgrade required").1,
                    false,
                )
                .await;
                return;
            }
            let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            if parsed.path == "/v1/ws/session" {
                handle_ws_session(ws, ctx.state.clone(), ctx.hub.clone(), query_map).await;
            } else {
                handle_ws_pty(ws, ctx.state.clone(), ctx.hub.clone(), query_map).await;
            }
            return;
        }

        if parsed.content_length > MAX_BODY_BYTES {
            let _ = write_json_response(
                &mut stream,
                413,
                json_err(413, "request body too large").1,
                false,
            )
            .await;
            return;
        }
        let mut raw = vec![0u8; parsed.header_end + parsed.content_length];
        if tokio::time::timeout(Duration::from_secs(15), stream.read_exact(&mut raw))
            .await
            .is_err()
        {
            return;
        }
        let body = &raw[parsed.header_end..];

        let (status, resp_body) = dispatch_http(
            &ctx,
            ts_live,
            &parsed.method,
            &parsed.path,
            &query_map,
            body,
        )
        .await;
        if write_json_response(&mut stream, status, resp_body, parsed.keep_alive)
            .await
            .is_err()
            || !parsed.keep_alive
        {
            return;
        }
    }
}

async fn dispatch_http(
    ctx: &ServerContext,
    ts_live: Option<TailscaleStatus>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &[u8],
) -> (u16, String) {
    let get_only = [
        "/status",
        "/v1/identity",
        "/v1/workspaces",
        "/v1/fs/browse",
        "/v1/sessions",
    ];
    if get_only.contains(&path) && method != "GET" {
        return json_err(405, &format!("method {method} not allowed; use GET {path}"));
    }

    let cfg = ctx.state.config();
    match (method, path) {
        ("GET", "/status") => {
            let host_status = match ctx.state.call_host(HostReverseReq::GetHostStatus).await {
                Ok(HostReverseResp::Json(v)) => v,
                _ => serde_json::json!({}),
            };
            let payload = serde_json::json!({
                "status": "ok",
                "ready": host_status.get("ready").and_then(|v| v.as_bool()).unwrap_or(true),
                "model": host_status.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                "workspace": host_status.get("workspace").and_then(|v| v.as_str()).unwrap_or(""),
                "active_agent": host_status.get("active_agent").and_then(|v| v.as_str()),
                "session_id": host_status.get("session_id").and_then(|v| v.as_str()),
                "share_workspaces": cfg.share_workspaces,
                "allow_remote_write": cfg.allow_remote_write,
                "trust_mode": cfg.trust_mode,
                "version": env!("CARGO_PKG_VERSION"),
                "submodule_version": ctx.state.submodule_version(),
            });
            (200, payload.to_string())
        }
        ("GET", "/v1/identity") => {
            let ts = match ts_live {
                Some(t) => t,
                None => ctx.current_tailscale().await,
            };
            let user = ts.self_user.as_ref();
            let mut ips = ts.ipv4.clone();
            ips.extend(ts.ipv6.iter().cloned());
            let identity = TailscalePeerIdentity {
                node_id: ts
                    .self_node_id
                    .clone()
                    .or_else(|| ts.dns_name.clone())
                    .unwrap_or_else(|| "local-node".to_string()),
                dns_name: ts.dns_name.unwrap_or_default(),
                host_name: ts.host_name.unwrap_or_default(),
                tailscale_ips: ips,
                user_id: user.map(|u| u.user_id),
                login_name: user.map(|u| u.login_name.clone()).unwrap_or_default(),
                display_name: user
                    .map(|u| {
                        if u.display_name.is_empty() {
                            u.login_name.clone()
                        } else {
                            u.display_name.clone()
                        }
                    })
                    .unwrap_or_default(),
                profile_pic_url: user.and_then(|u| u.profile_pic_url.clone()),
                os: std::env::consts::OS.to_string(),
                desktop_version: env!("CARGO_PKG_VERSION").to_string(),
                submodule_version: ctx.state.submodule_version(),
                share_workspaces: cfg.share_workspaces,
                allow_remote_write: cfg.allow_remote_write,
                server_port: ctx.port,
            };
            (
                200,
                serde_json::to_string(&identity).unwrap_or_else(|_| "{}".to_string()),
            )
        }
        ("GET", "/v1/workspaces") => {
            if !cfg.share_workspaces {
                return (200, "[]".to_string());
            }
            match ctx
                .state
                .call_host(HostReverseReq::ListLocalSharedWorkspaces)
                .await
            {
                Ok(HostReverseResp::SharedWorkspaces(list)) => (
                    200,
                    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string()),
                ),
                Ok(_) => (200, "[]".to_string()),
                Err(e) => json_err(500, &e),
            }
        }
        _ => match ctx
            .state
            .call_host(HostReverseReq::LocalWorkspaceHttpRpc {
                method: method.to_string(),
                path: path.to_string(),
                query: query.clone(),
                body: body.to_vec(),
            })
            .await
        {
            Ok(HostReverseResp::HttpReply { status, body }) => (status, body),
            Ok(_) => json_err(500, "unexpected host reply for workspace rpc"),
            Err(e) => json_err(500, &e),
        },
    }
}
