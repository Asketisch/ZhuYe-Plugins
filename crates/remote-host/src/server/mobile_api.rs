//! 移动端 Web 专属 `/mobile/api/*` 路由（Cookie 换取、二维码 SVG、实时会话快照与引导信息）。

use std::collections::HashMap;
use std::net::IpAddr;

use serde::Deserialize;
use zhuye_remote_ipc::{HostReverseReq, HostReverseResp, TailscaleStatus, TailscaleTrustMode};

use super::ServerContext;
use super::auth::{
    build_auth_cookie, build_logout_cookie, check_network_boundary, is_forwarded_https, json_err,
    tokens_match,
};
use super::http::{header_value, write_http_response, write_json_with_headers};

fn redact_host_status(host_status: &mut serde_json::Value, share_workspaces: bool) {
    if share_workspaces {
        return;
    }
    // 关闭共享后握手接口不得泄露本机当前工作区路径与活跃会话 ID（纵深防御）。
    if let Some(obj) = host_status.as_object_mut() {
        obj.insert("workspace".into(), serde_json::Value::String(String::new()));
        obj.insert("session_id".into(), serde_json::Value::Null);
    }
}

/// 构造 `GET /status` 响应（`share_workspaces=false` 时清空路径与会话 ID）。
pub(super) async fn build_status_json(ctx: &ServerContext) -> (u16, String) {
    let cfg = ctx.state.config();
    let mut host_status = match ctx.state.call_host(HostReverseReq::GetHostStatus).await {
        Ok(HostReverseResp::Json(v)) => v,
        _ => serde_json::json!({}),
    };
    redact_host_status(&mut host_status, cfg.share_workspaces);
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

pub(super) async fn handle_mobile_auth(
    ctx: &ServerContext,
    peer_ip: IpAddr,
    headers: &[(String, String)],
    ts_live: Option<&TailscaleStatus>,
    body: &[u8],
) -> (u16, String, Vec<(&'static str, String)>) {
    let cfg = ctx.state.config();
    let has_token = cfg
        .auth_token
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());
    let self_uid = ts_live.and_then(|t| t.self_user.as_ref().map(|u| u.user_id));
    if let Err(reason) =
        check_network_boundary(peer_ip, headers, cfg.trust_mode, self_uid, has_token).await
    {
        let (st, msg) = json_err(403, &reason);
        return (st, msg, Vec::new());
    }
    #[derive(Deserialize)]
    struct AuthReq {
        #[serde(default)]
        token: String,
    }
    let req: AuthReq = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            let (st, msg) = json_err(400, &format!("invalid auth json: {e}"));
            return (st, msg, Vec::new());
        }
    };
    let needs_token = matches!(
        cfg.trust_mode,
        TailscaleTrustMode::TokenOnly | TailscaleTrustMode::SameUserPlusToken
    ) || peer_ip.is_loopback();
    if !needs_token {
        return (
            200,
            serde_json::json!({ "ok": true, "auth_required": false }).to_string(),
            Vec::new(),
        );
    }
    if !has_token {
        let (st, msg) = json_err(
            401,
            "auth_token is required for loopback requests under same-user-auto",
        );
        return (st, msg, Vec::new());
    }
    if !tokens_match(cfg.auth_token.as_deref(), Some(req.token.trim())) {
        let (st, msg) = json_err(401, "invalid token");
        return (st, msg, Vec::new());
    }
    let cookie = build_auth_cookie(req.token.trim(), is_forwarded_https(peer_ip, headers));
    (
        200,
        serde_json::json!({ "ok": true, "auth_required": true }).to_string(),
        vec![("Set-Cookie", cookie)],
    )
}

pub(super) fn handle_mobile_logout(
    peer_ip: IpAddr,
    headers: &[(String, String)],
) -> (u16, String, Vec<(&'static str, String)>) {
    let cookie = build_logout_cookie(is_forwarded_https(peer_ip, headers));
    (
        200,
        serde_json::json!({ "ok": true }).to_string(),
        vec![("Set-Cookie", cookie)],
    )
}

/// 生成供桌面/手机扫码分享的轻量二维码 SVG。
pub(super) async fn serve_qr_svg(
    stream: &mut tokio::net::TcpStream,
    peer_ip: IpAddr,
    headers: &[(String, String)],
    query: &HashMap<String, String>,
    known_hosts: &[String],
    default_port: u16,
    keep_alive: bool,
) -> std::io::Result<()> {
    let target = if let Some(raw) = query
        .get("url")
        .map(String::as_str)
        .filter(|s| !s.is_empty())
    {
        let Ok(parsed) = url::Url::parse(raw) else {
            return write_json_with_headers(
                stream,
                400,
                json_err(400, "invalid qr url").1,
                &[],
                keep_alive,
            )
            .await;
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return write_json_with_headers(
                stream,
                400,
                json_err(400, "only http/https qr urls allowed").1,
                &[],
                keep_alive,
            )
            .await;
        }
        if !is_allowed_qr_host(&parsed, known_hosts) {
            return write_json_with_headers(
                stream,
                400,
                json_err(
                    400,
                    "qr url host must be loopback, tailscale, *.ts.net, or known local address",
                )
                .1,
                &[],
                keep_alive,
            )
            .await;
        }
        raw.to_string()
    } else {
        let scheme = if is_forwarded_https(peer_ip, headers) {
            "https"
        } else {
            "http"
        };
        let fallback = format!("127.0.0.1:{default_port}");
        let host = header_value(headers, "host")
            .filter(|h| {
                url::Url::parse(&format!("{scheme}://{h}/"))
                    .ok()
                    .is_some_and(|u| is_allowed_qr_host(&u, known_hosts))
            })
            .unwrap_or(&fallback);
        format!("{scheme}://{host}/")
    };

    match zhuye_remote_ipc::encode_qr(&target) {
        Ok(mat) => {
            let svg = mat.to_svg(4);
            let extra = [("Cache-Control", "no-store".to_string())];
            write_http_response(
                stream,
                200,
                "image/svg+xml; charset=utf-8",
                &extra,
                svg.as_bytes(),
                keep_alive,
            )
            .await
        }
        Err(msg) => {
            write_json_with_headers(stream, 400, json_err(400, &msg).1, &[], keep_alive).await
        }
    }
}

pub(super) fn is_allowed_qr_host(parsed: &url::Url, known_hosts: &[String]) -> bool {
    let Some(target_host) = parsed.host_str() else {
        return false;
    };
    let clean = target_host.trim_matches(['[', ']']).trim_end_matches('.');
    if clean.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = clean.parse::<IpAddr>()
        && crate::tailscale::whois::is_tailscale_or_loopback_ip(ip)
    {
        return true;
    }
    if clean.to_ascii_lowercase().ends_with(".ts.net") {
        return true;
    }
    // 修复原因/依据：不再盲信客户端可伪造的 Host 请求头，仅放行已知本机监听/Tailscale 地址。
    known_hosts.iter().any(|k| {
        let kc = k.trim().trim_matches(['[', ']']).trim_end_matches('.');
        !kc.is_empty() && clean.eq_ignore_ascii_case(kc)
    })
}

/// 聚合共享工作区内的实时活跃会话列表 JSON（供 `/v1/live-sessions` 与 `/mobile/api/live-sessions` 复用）。
pub(super) async fn fetch_live_sessions_json(ctx: &ServerContext) -> (u16, String) {
    let cfg = ctx.state.config();
    if !cfg.share_workspaces {
        return json_err(403, "workspace sharing is disabled on this device");
    }
    match ctx.state.call_host(HostReverseReq::ListLiveSessions).await {
        Ok(HostReverseResp::LiveSessions(list)) => (
            200,
            serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string()),
        ),
        Ok(_) => (200, "[]".to_string()),
        Err(e) => json_err(500, &e),
    }
}

/// 聚合指定会话快照 JSON（供 `/v1/sessions/{sid}/snapshot` 与 `/mobile/api/sessions/{sid}/snapshot` 复用）。
pub(super) async fn fetch_session_snapshot_json(
    ctx: &ServerContext,
    sid: &str,
    query: &HashMap<String, String>,
) -> (u16, String) {
    let cfg = ctx.state.config();
    if !cfg.share_workspaces {
        return json_err(403, "workspace sharing is disabled on this device");
    }
    let sid = sid.trim();
    if sid.is_empty() || sid.contains('/') {
        return json_err(400, "invalid session id");
    }
    let workspace = query
        .get("workspace")
        .map(|s| s.trim_matches(['\r', '\n', '\0']).to_string())
        .filter(|s| !s.trim().is_empty());
    match ctx
        .state
        .call_host(HostReverseReq::GetSessionSnapshot {
            sid: sid.to_string(),
            workspace,
        })
        .await
    {
        Ok(HostReverseResp::Json(v)) => (200, v.to_string()),
        Ok(_) => json_err(500, "unexpected host reply for session snapshot"),
        Err(e) => json_err(500, &e),
    }
}

pub(super) async fn dispatch_mobile_api(
    ctx: &ServerContext,
    peer_ip: IpAddr,
    ts_live: Option<TailscaleStatus>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
) -> (u16, String) {
    let cfg = ctx.state.config();
    if !cfg.enable_mobile_web {
        return json_err(404, "mobile web UI is disabled");
    }
    if method != "GET" {
        return json_err(405, &format!("method {method} not allowed; use GET {path}"));
    }
    match path {
        "/mobile/api/bootstrap" => {
            let ts = match ts_live {
                Some(t) => t,
                None => ctx.current_tailscale().await,
            };
            let mut host_status = match ctx.state.call_host(HostReverseReq::GetHostStatus).await {
                Ok(HostReverseResp::Json(v)) => v,
                _ => serde_json::json!({}),
            };
            redact_host_status(&mut host_status, cfg.share_workspaces);
            let auth_required = matches!(
                cfg.trust_mode,
                TailscaleTrustMode::TokenOnly | TailscaleTrustMode::SameUserPlusToken
            ) || peer_ip.is_loopback();
            let payload = serde_json::json!({
                "host_name": ts.host_name.unwrap_or_default(),
                "dns_name": ts.dns_name.unwrap_or_default(),
                "tailnet_name": ts.tailnet_name.unwrap_or_default(),
                "ipv4": ts.ipv4,
                "port": ctx.port,
                "version": env!("CARGO_PKG_VERSION"),
                "submodule_version": ctx.state.submodule_version(),
                "share_workspaces": cfg.share_workspaces,
                "allow_remote_write": cfg.allow_remote_write,
                "trust_mode": cfg.trust_mode,
                "auth_required": auth_required,
                "desktop": host_status,
            });
            (200, payload.to_string())
        }
        "/mobile/api/live-sessions" => fetch_live_sessions_json(ctx).await,
        _ if path.starts_with("/mobile/api/sessions/") && path.ends_with("/snapshot") => {
            let sid = path
                .strip_prefix("/mobile/api/sessions/")
                .and_then(|s| s.strip_suffix("/snapshot"))
                .unwrap_or("");
            fetch_session_snapshot_json(ctx, sid, query).await
        }
        _ => json_err(404, "unknown mobile api route"),
    }
}

/// 构造 `/v1/identity` 本机节点身份快照 JSON。
pub(super) async fn build_identity_json(
    ctx: &ServerContext,
    ts_live: Option<TailscaleStatus>,
) -> (u16, String) {
    let cfg = ctx.state.config();
    let ts = match ts_live {
        Some(t) => t,
        None => ctx.current_tailscale().await,
    };
    let user = ts.self_user.as_ref();
    let mut ips = ts.ipv4.clone();
    ips.extend(ts.ipv6.iter().cloned());
    let identity = zhuye_remote_ipc::TailscalePeerIdentity {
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
