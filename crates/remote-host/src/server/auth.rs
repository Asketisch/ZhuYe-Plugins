//! Tailscale P2P 与移动端 Web 服务鉴权、Cookie 提取、同源 CSRF/CSWSH 防护与恒定时间口令校验。

use std::collections::HashMap;
use std::net::IpAddr;

use zhuye_remote_ipc::TailscaleTrustMode;

use super::http::{header_value, parse_cookie_value};
use crate::tailscale::whois::{is_tailscale_or_loopback_ip, verify_same_user_peer};

/// 移动端浏览器同源会话 Cookie 名。
pub const MOBILE_AUTH_COOKIE: &str = "zhuye_mobile_auth";

/// 恒定时间字节串比对：先经 SHA-256 映射为固定 32 字节摘要，消除长度相关的计时侧信道。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let mut diff = 0u8;
    for (&x, &y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 判定当前请求是否需要拉取本机 Tailscale 身份供网段/WHOIS 鉴权使用。
/// 非回环请求（含 `/v1/identity`）一律拉取，避免 `SameUserAuto`/`SameUserPlusToken` 误拒 403。
pub fn should_fetch_tailscale(peer_ip: IpAddr) -> bool {
    !peer_ip.is_loopback()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthOutcome {
    Allowed,
    ShowLogin,
    Unauthorized(&'static str),
    Forbidden(String),
}

pub fn json_err(status: u16, msg: &str) -> (u16, String) {
    (status, serde_json::json!({ "error": msg }).to_string())
}

pub fn percent_decode(raw: &str) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn parse_query_map(query: Option<&str>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(q) = query else { return map };
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

/// 依次从 `Authorization: Bearer`、移动端 `HttpOnly` Cookie、`?token=` 提取令牌。
pub fn extract_request_token(headers: &[(String, String)], query: Option<&str>) -> Option<String> {
    if let Some(val) = header_value(headers, "authorization")
        && let Some(token) = val
            .strip_prefix("Bearer ")
            .or_else(|| val.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())
    {
        return Some(token.to_string());
    }
    if let Some(cookie_tok) = parse_cookie_value(headers, MOBILE_AUTH_COOKIE) {
        return Some(percent_decode(&cookie_tok));
    }
    let query = query?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "token"
            && !v.is_empty()
        {
            return Some(percent_decode(v));
        }
    }
    None
}

pub(super) fn query_has_token(query: Option<&str>) -> bool {
    query.is_some_and(|q| {
        q.split('&').any(|p| {
            p.split_once('=')
                .is_some_and(|(k, v)| k == "token" && !v.is_empty())
        })
    })
}

pub fn tokens_match(expected: Option<&str>, provided: Option<&str>) -> bool {
    let Some(exp) = expected.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(got) = provided else {
        return false;
    };
    constant_time_eq(exp.as_bytes(), got.as_bytes())
}

/// 浏览器请求若携带 `Origin`，强制校验其 `host[:port]` 与 `Host` 同源，阻断 CSRF 与 CSWSH。
pub fn verify_same_origin(headers: &[(String, String)]) -> Result<(), &'static str> {
    let Some(origin_raw) = header_value(headers, "origin") else {
        return Ok(());
    };
    let origin = origin_raw.trim();
    if origin.is_empty() || origin.eq_ignore_ascii_case("null") {
        return Err("cross-origin request blocked (null origin)");
    }
    let Some(host_raw) = header_value(headers, "host")
        .map(str::trim)
        .filter(|h| !h.is_empty())
    else {
        return Err("missing Host header for Origin check");
    };
    let Ok(parsed) = url::Url::parse(origin) else {
        return Err("invalid Origin header");
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("unsupported Origin scheme");
    }
    let origin_host = parsed.host_str().unwrap_or("");
    let origin_authority = match parsed.port() {
        Some(p) => format!("{origin_host}:{p}"),
        None => origin_host.to_string(),
    };
    if origin_authority.eq_ignore_ascii_case(host_raw) {
        return Ok(());
    }
    // 允许反向代理（如 tailscale serve）在默认端口省略 `:443` / `:80` 的场景。
    let host_no_default = host_raw
        .strip_suffix(":443")
        .filter(|_| parsed.scheme() == "https")
        .or_else(|| {
            host_raw
                .strip_suffix(":80")
                .filter(|_| parsed.scheme() == "http")
        })
        .unwrap_or(host_raw);
    if origin_authority.eq_ignore_ascii_case(host_no_default) {
        return Ok(());
    }
    Err("cross-origin request blocked (Origin/Host mismatch)")
}

/// 仅当请求来自本机回环（如 `tailscale serve` 反代）且首段 `X-Forwarded-Proto` 为 `https` 时标记 Cookie `Secure`。
pub fn is_forwarded_https(peer_ip: IpAddr, headers: &[(String, String)]) -> bool {
    peer_ip.is_loopback()
        && header_value(headers, "x-forwarded-proto").is_some_and(|v| {
            v.split(',')
                .next()
                .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
        })
}

/// 判断请求是否携带反向代理转发头（如 `tailscale serve` 反代至 `127.0.0.1`）。
/// 绝不信任这些头做免口令身份放行；仅用于阻断“反代 loopback 冒充本机免检”。
pub fn is_proxied_request(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, _)| {
        k.eq_ignore_ascii_case("x-forwarded-for")
            || k.eq_ignore_ascii_case("x-forwarded-proto")
            || k.eq_ignore_ascii_case("x-forwarded-host")
            || k.eq_ignore_ascii_case("x-real-ip")
            || k.eq_ignore_ascii_case("forwarded")
            || k.eq_ignore_ascii_case("tailscale-user-login")
            || k.eq_ignore_ascii_case("tailscale-user-name")
            || k.eq_ignore_ascii_case("tailscale-user-profile-pic")
    })
}

pub fn build_auth_cookie(token: &str, secure: bool) -> String {
    let encoded: String = token
        .bytes()
        .flat_map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                vec![b as char]
            }
            _ => format!("%{b:02X}").chars().collect(),
        })
        .collect();
    let sec = if secure { "; Secure" } else { "" };
    format!("{MOBILE_AUTH_COOKIE}={encoded}; HttpOnly; SameSite=Strict; Path=/{sec}")
}

pub fn build_logout_cookie(secure: bool) -> String {
    let sec = if secure { "; Secure" } else { "" };
    format!("{MOBILE_AUTH_COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{sec}")
}

/// 校验非 `TokenOnly` 模式的来源 IP 边界（Tailscale CGNAT/ULA 或非反代 loopback）与 WHOIS 同账户。
pub async fn check_network_boundary(
    peer_ip: IpAddr,
    headers: &[(String, String)],
    trust_mode: TailscaleTrustMode,
    self_user_id: Option<i64>,
    has_token: bool,
) -> Result<(), String> {
    check_network_boundary_with(
        peer_ip,
        headers,
        trust_mode,
        self_user_id,
        has_token,
        |ip, uid| async move { verify_same_user_peer(ip, uid).await.map(|_| ()) },
    )
    .await
}

/// 可注入 WHOIS 校验函数的网络边界检查，便于单元测试覆盖非回环/CGNAT 与反代分支。
pub async fn check_network_boundary_with<F, Fut>(
    peer_ip: IpAddr,
    headers: &[(String, String)],
    trust_mode: TailscaleTrustMode,
    self_user_id: Option<i64>,
    has_token: bool,
    verify_peer: F,
) -> Result<(), String>
where
    F: FnOnce(IpAddr, i64) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    if trust_mode == TailscaleTrustMode::TokenOnly {
        return Ok(());
    }
    if !is_tailscale_or_loopback_ip(peer_ip) {
        return Err(format!(
            "source ip {peer_ip} is outside tailscale CGNAT/ULA and loopback"
        ));
    }
    if peer_ip.is_loopback() {
        // 修复原因：tailscale serve 等反代会把远端请求变成 127.0.0.1，
        // 携带转发头时不得按本机免检放行，否则会绕过同账号 WHOIS 校验。
        if is_proxied_request(headers) {
            return match trust_mode {
                TailscaleTrustMode::SameUserAuto if has_token => Ok(()),
                TailscaleTrustMode::SameUserAuto => Err(
                    "proxied loopback request requires auth_token (tailscale whois cannot verify forwarded peer)"
                        .into(),
                ),
                TailscaleTrustMode::SameUserPlusToken => Err(
                    "proxied loopback request cannot verify tailscale whois under same-user-plus-token"
                        .into(),
                ),
                TailscaleTrustMode::TokenOnly => Ok(()),
            };
        }
        return Ok(());
    }
    let Some(expected_uid) = self_user_id else {
        return Err("tailscale self user_id unavailable for whois verification".into());
    };
    verify_peer(peer_ip, expected_uid).await?;
    Ok(())
}

pub async fn authorize_request(
    peer_ip: IpAddr,
    headers: &[(String, String)],
    trust_mode: TailscaleTrustMode,
    expected_token: Option<&str>,
    self_user_id: Option<i64>,
    provided_token: Option<&str>,
) -> AuthOutcome {
    authorize_request_with(
        peer_ip,
        headers,
        trust_mode,
        expected_token,
        self_user_id,
        provided_token,
        |ip, uid| async move { verify_same_user_peer(ip, uid).await.map(|_| ()) },
    )
    .await
}

/// 可注入 WHOIS 校验函数的请求鉴权实现。
pub async fn authorize_request_with<F, Fut>(
    peer_ip: IpAddr,
    headers: &[(String, String)],
    trust_mode: TailscaleTrustMode,
    expected_token: Option<&str>,
    self_user_id: Option<i64>,
    provided_token: Option<&str>,
    verify_peer: F,
) -> AuthOutcome
where
    F: FnOnce(IpAddr, i64) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let has_token = expected_token.is_some_and(|t| !t.trim().is_empty());

    if trust_mode == TailscaleTrustMode::TokenOnly {
        return if tokens_match(expected_token, provided_token) {
            AuthOutcome::Allowed
        } else {
            AuthOutcome::Unauthorized("missing or invalid bearer token")
        };
    }

    if let Err(reason) = check_network_boundary_with(
        peer_ip,
        headers,
        trust_mode,
        self_user_id,
        has_token,
        verify_peer,
    )
    .await
    {
        return AuthOutcome::Forbidden(reason);
    }

    if peer_ip.is_loopback() {
        // 修复原因：本机回环不得免鉴权（避免本机任意进程/其他用户未授权读写共享工作区），
        // 且与 ZhuYe-Plugins / ZhuYe-Mobile 提示文案保持一致；反代转发头已在上方拦截为 403。
        if !has_token {
            return AuthOutcome::Unauthorized(
                "auth_token is required for loopback requests under same-user-auto",
            );
        }
        return if tokens_match(expected_token, provided_token) {
            AuthOutcome::Allowed
        } else {
            AuthOutcome::Unauthorized("missing or invalid bearer token")
        };
    }

    match trust_mode {
        TailscaleTrustMode::SameUserAuto => AuthOutcome::Allowed,
        TailscaleTrustMode::SameUserPlusToken | TailscaleTrustMode::TokenOnly => {
            if tokens_match(expected_token, provided_token) {
                AuthOutcome::Allowed
            } else {
                AuthOutcome::Unauthorized(
                    "tailscale user matched but bearer token missing or invalid",
                )
            }
        }
    }
}

/// 静态网页外壳鉴权：网段/WHOIS/反代边界未通过仍返回 `Forbidden`；仅缺 Token 时放行纯静态登录壳。
pub async fn authorize_web_shell(
    peer_ip: IpAddr,
    headers: &[(String, String)],
    trust_mode: TailscaleTrustMode,
    expected_token: Option<&str>,
    self_user_id: Option<i64>,
    provided_token: Option<&str>,
) -> AuthOutcome {
    match authorize_request(
        peer_ip,
        headers,
        trust_mode,
        expected_token,
        self_user_id,
        provided_token,
    )
    .await
    {
        AuthOutcome::Unauthorized(_) => AuthOutcome::ShowLogin,
        other => other,
    }
}
