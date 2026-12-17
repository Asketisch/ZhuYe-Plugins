//! Tailscale P2P 与 HTTP 状态服务鉴权、Query 解码与恒定时间口令校验。

use std::collections::HashMap;
use std::net::IpAddr;

use zhuye_remote_ipc::TailscaleTrustMode;

use crate::tailscale::whois::{is_tailscale_or_loopback_ip, verify_same_user_peer};

/// 恒定时间字节串比对，防止计时侧信道。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthOutcome {
    Allowed,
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

pub fn extract_request_token(headers: &[(String, String)], query: Option<&str>) -> Option<String> {
    if let Some((_, val)) = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        && let Some(token) = val
            .strip_prefix("Bearer ")
            .or_else(|| val.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())
    {
        return Some(token.to_string());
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

fn tokens_match(expected: Option<&str>, provided: Option<&str>) -> bool {
    let Some(exp) = expected.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(got) = provided else {
        return false;
    };
    constant_time_eq(exp.as_bytes(), got.as_bytes())
}

pub async fn authorize_request(
    peer_ip: IpAddr,
    trust_mode: TailscaleTrustMode,
    expected_token: Option<&str>,
    self_user_id: Option<i64>,
    provided_token: Option<&str>,
) -> AuthOutcome {
    let has_token = expected_token.is_some_and(|t| !t.trim().is_empty());

    if trust_mode == TailscaleTrustMode::TokenOnly {
        return if tokens_match(expected_token, provided_token) {
            AuthOutcome::Allowed
        } else {
            AuthOutcome::Unauthorized("missing or invalid bearer token")
        };
    }

    if !is_tailscale_or_loopback_ip(peer_ip) {
        return AuthOutcome::Forbidden(format!(
            "source ip {peer_ip} is outside tailscale CGNAT/ULA and loopback"
        ));
    }

    if peer_ip.is_loopback() {
        return match trust_mode {
            TailscaleTrustMode::SameUserAuto => {
                if !has_token || tokens_match(expected_token, provided_token) {
                    AuthOutcome::Allowed
                } else {
                    AuthOutcome::Unauthorized("missing or invalid bearer token")
                }
            }
            TailscaleTrustMode::SameUserPlusToken | TailscaleTrustMode::TokenOnly => {
                if tokens_match(expected_token, provided_token) {
                    AuthOutcome::Allowed
                } else {
                    AuthOutcome::Unauthorized("missing or invalid bearer token")
                }
            }
        };
    }

    let Some(expected_uid) = self_user_id else {
        return AuthOutcome::Forbidden(
            "tailscale self user_id unavailable for whois verification".into(),
        );
    };
    if let Err(reason) = verify_same_user_peer(peer_ip, expected_uid).await {
        return AuthOutcome::Forbidden(reason);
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
