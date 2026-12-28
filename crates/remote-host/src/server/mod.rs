//! Tailscale P2P 与移动端 Web HTTP/WS 服务端（支持 HTTP/1.1 Keep-Alive、Cookie 鉴权、CSRF 守卫与实时身份热刷新）。

pub mod auth;
mod http;
mod http_dispatch;
mod limits;
mod mobile_api;
mod web;
pub mod ws_bridge;
mod ws_hub;

#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ws_tests;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{RwLock, watch};
use zhuye_remote_ipc::{SidecarPushEvent, TailscaleStatus};

use self::auth::{
    AuthOutcome, authorize_request, authorize_web_shell, extract_request_token, json_err,
    parse_query_map, should_fetch_tailscale, verify_same_origin,
};
use self::http::{
    KEEPALIVE_IDLE_TIMEOUT, is_transient_accept_error, parse_http_headers, peek_headers,
    read_request_body, write_json_response, write_json_with_headers, write_unauthorized,
};
use self::http_dispatch::dispatch_http;
use self::limits::ConnectionLimiter;
use self::mobile_api::{
    dispatch_mobile_api, handle_mobile_auth, handle_mobile_logout, serve_qr_svg,
};
use self::web::{is_web_shell_path, serve_web_asset};
use self::ws_bridge::{handle_ws_pty, handle_ws_session};
pub use self::ws_hub::WsRelayHub;
use crate::runtime_state::SidecarState;
use crate::tailscale;

const TS_IDENTITY_TTL: Duration = Duration::from_secs(30);
const TS_RETRY_COOLDOWN: Duration = Duration::from_secs(5);
const AUTH_WINDOW: Duration = Duration::from_secs(60);
const AUTH_MAX_FAILURES: u32 = 5;
const AUTH_TRACKER_CAP: usize = 1024;

fn auth_failures() -> &'static Mutex<HashMap<IpAddr, (u32, Instant)>> {
    static MAP: OnceLock<Mutex<HashMap<IpAddr, (u32, Instant)>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn check_auth_rate_limit(ip: IpAddr, now: Instant) -> bool {
    let Ok(mut map) = auth_failures().lock() else {
        return true;
    };
    if let Some((count, first_at)) = map.get(&ip).copied() {
        if now.duration_since(first_at) >= AUTH_WINDOW {
            map.remove(&ip);
            return true;
        }
        return count < AUTH_MAX_FAILURES;
    }
    true
}

fn record_auth_result(ip: IpAddr, ok: bool, now: Instant) {
    let Ok(mut map) = auth_failures().lock() else {
        return;
    };
    if ok {
        map.remove(&ip);
        return;
    }
    if map.len() >= AUTH_TRACKER_CAP {
        map.retain(|_, (_, first_at)| now.duration_since(*first_at) < AUTH_WINDOW);
    }
    if map.len() >= AUTH_TRACKER_CAP {
        if let Some(oldest) = map.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| *k) {
            map.remove(&oldest);
        }
    }
    let entry = map.entry(ip).or_insert((0, now));
    if now.duration_since(entry.1) >= AUTH_WINDOW {
        *entry = (1, now);
    } else {
        entry.0 = entry.0.saturating_add(1);
    }
}

#[derive(Default)]
struct CachedTsIdentity {
    fetched_at: Option<Instant>,
    status: Option<TailscaleStatus>,
}

struct ServerContext {
    state: SidecarState,
    hub: WsRelayHub,
    ts_cache: RwLock<CachedTsIdentity>,
    limiter: ConnectionLimiter,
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
    start_with_limiter(
        state,
        hub,
        port,
        update_global,
        ConnectionLimiter::default_limits(),
    )
    .await
}

async fn bind_dual_stack_or_v4(port: u16) -> std::io::Result<TcpListener> {
    #[cfg(target_os = "linux")]
    if let Ok(listener) = TcpListener::bind(SocketAddr::from(([0u16; 8], port))).await {
        return Ok(listener);
    }
    TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await
}

fn normalize_peer_addr(peer: SocketAddr) -> SocketAddr {
    match peer {
        SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(v4) => SocketAddr::new(std::net::IpAddr::V4(v4), v6.port()),
            None => peer,
        },
        SocketAddr::V4(_) => peer,
    }
}

async fn spawn_peer_connection(stream: TcpStream, peer: SocketAddr, ctx: Arc<ServerContext>) {
    let peer = normalize_peer_addr(peer);
    let Some(guard) = ctx.limiter.try_acquire(peer.ip()) else {
        let mut stream = stream;
        tokio::spawn(async move {
            let _ = write_json_response(
                &mut stream,
                503,
                json_err(503, "too many concurrent connections").1,
                false,
            )
            .await;
        });
        return;
    };
    tokio::spawn(async move {
        let _guard = guard;
        handle_connection(stream, peer, ctx).await;
    });
}

async fn start_with_limiter(
    state: SidecarState,
    hub: WsRelayHub,
    port: u16,
    update_global: bool,
    limiter: ConnectionLimiter,
) -> std::io::Result<(u16, watch::Sender<bool>)> {
    let listener = bind_dual_stack_or_v4(port).await?;
    let bound = listener.local_addr()?.port();
    // 非 Linux 平台（如 macOS/Windows）IPV6_V6ONLY 默认为 true，尝试并行绑定 [::] 兼容 Tailscale IPv6。
    #[cfg(not(target_os = "linux"))]
    let listener_v6 = TcpListener::bind(SocketAddr::from(([0u16; 8], bound)))
        .await
        .ok();
    #[cfg(target_os = "linux")]
    let listener_v6: Option<TcpListener> = None;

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
        limiter,
        port: bound,
    });

    tokio::spawn(async move {
        tracing::info!(
            port = bound,
            ipv6_extra = listener_v6.is_some(),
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
                    Ok((stream, peer)) => spawn_peer_connection(stream, peer, Arc::clone(&ctx)).await,
                    Err(e) if is_transient_accept_error(&e) => {
                        tracing::warn!("remote-host transient accept error: {e}");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Err(e) => {
                        tracing::warn!("remote-host fatal accept error: {e}");
                        break;
                    }
                },
                accept6 = async {
                    match listener_v6.as_ref() {
                        Some(l) => l.accept().await,
                        None => std::future::pending().await,
                    }
                } => match accept6 {
                    Ok((stream, peer)) => spawn_peer_connection(stream, peer, Arc::clone(&ctx)).await,
                    Err(e) if is_transient_accept_error(&e) => {
                        tracing::warn!("remote-host transient ipv6 accept error: {e}");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Err(e) => {
                        tracing::warn!("remote-host fatal ipv6 accept error: {e}");
                        break;
                    }
                }
            }
        }
        if update_global {
            state_loop.set_server_port(0);
            state_loop.push_event(SidecarPushEvent::StatusServerStateChanged { port: None });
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
        let parsed = match parse_http_headers(&peeked) {
            Ok(p) => p,
            Err((st, msg)) => {
                let _ = write_json_response(&mut stream, st, json_err(st, msg).1, false).await;
                return;
            }
        };

        let cfg = ctx.state.config();
        let provided_token = extract_request_token(&parsed.headers, parsed.query.as_deref());
        let ts_live = if should_fetch_tailscale(peer.ip()) {
            Some(ctx.current_tailscale().await)
        } else {
            None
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
                &parsed.headers,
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
            if let Err((st, msg)) = read_request_body(&mut stream, &parsed).await {
                let _ = write_json_response(&mut stream, st, msg, false).await;
                return;
            }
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
                let ip = peer.ip();
                let now = Instant::now();
                // 修复原因/依据：防止同一来源 IP 对 /mobile/api/auth 暴力爆破口令。
                if !check_auth_rate_limit(ip, now) {
                    (
                        429,
                        json_err(429, "too many failed auth attempts, retry later").1,
                        vec![("Retry-After", "60".to_string())],
                    )
                } else {
                    let out =
                        handle_mobile_auth(&ctx, ip, &parsed.headers, ts_live.as_ref(), &body)
                            .await;
                    if out.0 == 200 {
                        record_auth_result(ip, true, now);
                    } else if out.0 == 401 || out.0 == 403 {
                        record_auth_result(ip, false, now);
                    }
                    out
                }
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
            &parsed.headers,
            cfg.trust_mode,
            cfg.auth_token.as_deref(),
            self_user_id,
            provided_token.as_deref(),
        )
        .await
        {
            AuthOutcome::Allowed => {}
            AuthOutcome::ShowLogin => {
                let _ = write_unauthorized(&mut stream, "missing or invalid bearer token").await;
                return;
            }
            AuthOutcome::Unauthorized(msg) => {
                let _ = write_unauthorized(&mut stream, msg).await;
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
            // 修复原因/依据：tungstenite 默认 max_message_size 为 64 MiB（remote-ipc 上限的 4 倍），
            // 此处显式收敛防止单连接缓冲超大消息耗尽内存。
            let mut ws_cfg = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
            ws_cfg.max_message_size = Some(zhuye_remote_ipc::codec::MAX_REMOTE_IPC_FRAME_BYTES);
            ws_cfg.max_frame_size = Some(zhuye_remote_ipc::codec::MAX_REMOTE_IPC_FRAME_BYTES);
            let Ok(ws) = tokio_tungstenite::accept_async_with_config(stream, Some(ws_cfg)).await
            else {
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
            if let Err((st, msg)) = read_request_body(&mut stream, &parsed).await {
                let _ = write_json_response(&mut stream, st, msg, false).await;
                return;
            }
            let mut known_hosts = Vec::new();
            if let Some(ref ts) = ts_live {
                if let Some(dns) = ts.dns_name.as_deref().filter(|s| !s.is_empty()) {
                    known_hosts.push(dns.to_string());
                }
                known_hosts.extend(ts.ipv4.iter().cloned());
                known_hosts.extend(ts.ipv6.iter().cloned());
            }
            if !cfg.host.trim().is_empty() {
                known_hosts.push(cfg.host.trim().to_string());
            }
            if serve_qr_svg(
                &mut stream,
                peer.ip(),
                &parsed.headers,
                &query_map,
                &known_hosts,
                ctx.port,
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
            dispatch_mobile_api(
                &ctx,
                peer.ip(),
                ts_live,
                &parsed.method,
                &parsed.path,
                &query_map,
            )
            .await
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
