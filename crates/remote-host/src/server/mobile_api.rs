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

pub(super) async fn handle_mobile_auth(
    ctx: &ServerContext,
    peer_ip: IpAddr,
    headers: &[(String, String)],
    ts_live: Option<&TailscaleStatus>,
    body: &[u8],
) -> (u16, String, Vec<(&'static str, String)>) {
    let cfg = ctx.state.config();
    let self_uid = ts_live.and_then(|t| t.self_user.as_ref().map(|u| u.user_id));
    let has_token = cfg
        .auth_token
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());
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
        raw.to_string()
    } else {
        let scheme = if is_forwarded_https(peer_ip, headers) {
            "https"
        } else {
            "http"
        };
        let host = header_value(headers, "host").unwrap_or("127.0.0.1:4732");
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
            let host_status = match ctx.state.call_host(HostReverseReq::GetHostStatus).await {
                Ok(HostReverseResp::Json(v)) => v,
                _ => serde_json::json!({}),
            };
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
        "/mobile/api/live-sessions" => {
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
        _ if path.starts_with("/mobile/api/sessions/") && path.ends_with("/snapshot") => {
            if !cfg.share_workspaces {
                return json_err(403, "workspace sharing is disabled on this device");
            }
            let sid = path
                .strip_prefix("/mobile/api/sessions/")
                .and_then(|s| s.strip_suffix("/snapshot"))
                .unwrap_or("")
                .trim();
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
