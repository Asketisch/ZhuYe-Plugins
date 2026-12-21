//! Tailscale P2P 与移动端 Web HTTP/WS 服务端（支持 HTTP/1.1 Keep-Alive、Cookie 鉴权、CSRF 守卫与实时身份热刷新）。

pub mod auth;
mod http;
mod mobile_api;
mod web;
pub mod ws_bridge;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ws_tests;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{RwLock, watch};
use zhuye_remote_ipc::{HostReverseReq, HostReverseResp, SidecarPushEvent, TailscaleStatus};

use self::auth::{
    AuthOutcome, authorize_request, authorize_web_shell, extract_request_token, json_err,
    parse_query_map, verify_same_origin,
};
use self::http::{
    KEEPALIVE_IDLE_TIMEOUT, MAX_BODY_BYTES, parse_http_headers, peek_headers, write_json_response,
    write_json_with_headers, write_unauthorized,
};
use self::mobile_api::{
    build_identity_json, dispatch_mobile_api, handle_mobile_auth, handle_mobile_logout,
    serve_qr_svg,
};
use self::web::{is_web_shell_path, serve_web_asset};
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
        tracing::info!(
            port = bound,
            "zhuye-remote-host P2P & mobile web server listening"
        );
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

async fn read_request_body(
    stream: &mut TcpStream,
    parsed: &self::http::ParsedHeader,
) -> Result<Vec<u8>, (u16, String)> {
    if parsed.is_chunked {
        return Err(json_err(501, "chunked transfer encoding not supported"));
    }
    if parsed.content_length > MAX_BODY_BYTES {
        return Err(json_err(413, "request body too large"));
    }
    let mut raw = vec![0u8; parsed.header_end + parsed.content_length];
    if tokio::time::timeout(Duration::from_secs(15), stream.read_exact(&mut raw))
        .await
        .is_err()
    {
        return Err(json_err(400, "request body timeout"));
    }
    Ok(raw[parsed.header_end..].to_vec())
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

        // 1) 静态移动端网页外壳路由：受 enable_mobile_web 与网段/WHOIS 守卫，缺 Token 时渲染登录门。
        if parsed.method == "GET" && is_web_shell_path(&parsed.path) {
            if !cfg.enable_mobile_web {
                let _ = write_json_response(
                    &mut stream,
                    404,
                    json_err(404, "mobile web UI is disabled").1,
                    false,
                )
                .await;
                return;
            }
            let auth = authorize_web_shell(
                peer.ip(),
                cfg.trust_mode,
                cfg.auth_token.as_deref(),
                self_user_id,
                provided_token.as_deref(),
            )
            .await;
            let allowed = match auth {
                AuthOutcome::Allowed => true,
                AuthOutcome::ShowLogin => false,
                AuthOutcome::Forbidden(msg) => {
                    let _ =
                        write_json_response(&mut stream, 403, json_err(403, &msg).1, false).await;
                    return;
                }
                AuthOutcome::Unauthorized(msg) => {
                    let _ = write_unauthorized(&mut stream, msg).await;
                    return;
                }
            };
            let _ = read_request_body(&mut stream, &parsed).await;
            if serve_web_asset(
                &mut stream,
                peer.ip(),
                &parsed,
                provided_token.as_deref(),
                allowed,
            )
            .await
            .is_err()
                || !parsed.keep_alive
            {
                return;
            }
            continue;
        }

        // 2) 移动端 Cookie 换取 / 退出（强制 Origin 同源校验，未认证前可调用但仍受 Tailnet 边界约束）。
        if parsed.method == "POST"
            && matches!(
                parsed.path.as_str(),
                "/mobile/api/auth" | "/mobile/api/logout"
            )
        {
            if !cfg.enable_mobile_web {
                let _ = write_json_response(
                    &mut stream,
                    404,
                    json_err(404, "mobile web UI is disabled").1,
                    false,
                )
                .await;
                return;
            }
            if let Err(msg) = verify_same_origin(&parsed.headers) {
                let _ = read_request_body(&mut stream, &parsed).await;
                let _ = write_json_response(&mut stream, 403, json_err(403, msg).1, false).await;
                return;
            }
            let body = match read_request_body(&mut stream, &parsed).await {
                Ok(b) => b,
                Err((st, msg)) => {
                    let _ = write_json_response(&mut stream, st, msg, false).await;
                    return;
                }
            };
            let (st, resp, extra) = if parsed.path == "/mobile/api/auth" {
                handle_mobile_auth(&ctx, peer.ip(), &parsed.headers, ts_live.as_ref(), &body).await
            } else {
                handle_mobile_logout(peer.ip(), &parsed.headers)
            };
            if write_json_with_headers(&mut stream, st, resp, &extra, parsed.keep_alive)
                .await
                .is_err()
                || !parsed.keep_alive
            {
                return;
            }
            continue;
        }

        // 3) 其余全部 API 与 WebSocket：强制完整鉴权。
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
            AuthOutcome::ShowLogin | AuthOutcome::Unauthorized(_) => {
                let _ = write_unauthorized(&mut stream, "missing or invalid bearer token").await;
                return;
            }
            AuthOutcome::Forbidden(msg) => {
                let _ = write_json_response(&mut stream, 403, json_err(403, &msg).1, false).await;
                return;
            }
        }

        // 对浏览器写操作与 WebSocket 升级强制同源 Origin 校验，防 CSRF / CSWSH。
        let is_ws_path = parsed.method == "GET"
            && (parsed.path == "/v1/ws/session" || parsed.path == "/v1/ws/pty");
        if (parsed.method != "GET" || is_ws_path)
            && let Err(msg) = verify_same_origin(&parsed.headers)
        {
            if !is_ws_path {
                let _ = read_request_body(&mut stream, &parsed).await;
            }
            let _ = write_json_response(&mut stream, 403, json_err(403, msg).1, false).await;
            return;
        }

        let query_map = parse_query_map(parsed.query.as_deref());

        if is_ws_path {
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

        if parsed.method == "GET" && parsed.path == "/mobile/api/qr.svg" {
            if !cfg.enable_mobile_web {
                let _ = write_json_response(
                    &mut stream,
                    404,
                    json_err(404, "mobile web UI is disabled").1,
                    false,
                )
                .await;
                return;
            }
            let _ = read_request_body(&mut stream, &parsed).await;
            if serve_qr_svg(
                &mut stream,
                peer.ip(),
                &parsed.headers,
                &query_map,
                parsed.keep_alive,
            )
            .await
            .is_err()
                || !parsed.keep_alive
            {
                return;
            }
            continue;
        }

        let body = match read_request_body(&mut stream, &parsed).await {
            Ok(b) => b,
            Err((st, msg)) => {
                let _ = write_json_response(&mut stream, st, msg, false).await;
                return;
            }
        };

        let (status, resp_body) = if parsed.path.starts_with("/mobile/api/") {
            dispatch_mobile_api(&ctx, ts_live, &parsed.method, &parsed.path, &query_map).await
        } else {
            dispatch_http(
                &ctx,
                ts_live,
                &parsed.method,
                &parsed.path,
                &query_map,
                &body,
            )
            .await
        };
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
                "mobile_web_enabled": cfg.enable_mobile_web,
                "trust_mode": cfg.trust_mode,
                "version": env!("CARGO_PKG_VERSION"),
                "submodule_version": ctx.state.submodule_version(),
            });
            (200, payload.to_string())
        }
        ("GET", "/v1/identity") => build_identity_json(ctx, ts_live).await,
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
