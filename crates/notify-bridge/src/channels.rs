//! 多渠道通知发送、飞书/钉钉 HMAC-SHA256 签名、SSRF 防护与 OS 原生通知。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::Command;
use std::time::Duration;

use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha2::Sha256;
use url::{Host, Url};

use crate::config::NotifyConfig;

type HmacSha256 = Hmac<Sha256>;

/// 计算飞书/Lark 自定义机器人签名（`HMAC-SHA256(key = "{ts}\n{secret}", msg = "")`）。
pub fn sign_feishu(timestamp_secs: i64, secret: &str) -> String {
    let string_to_sign = format!("{timestamp_secs}\n{secret}");
    let mut mac = HmacSha256::new_from_slice(string_to_sign.as_bytes()).expect("hmac key");
    mac.update(b"");
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

/// 计算钉钉机器人签名（`HMAC-SHA256(key = secret, msg = "{ts_ms}\n{secret}")` 并 URL 编码）。
pub fn sign_dingtalk(timestamp_ms: i64, secret: &str) -> String {
    let string_to_sign = format!("{timestamp_ms}\n{secret}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(string_to_sign.as_bytes());
    let b64 = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    url::form_urlencoded::byte_serialize(b64.as_bytes()).collect()
}

/// 校验 Webhook URL 是否满足协议与 SSRF 约束。
pub fn validate_webhook_url(raw: &str, allow_private: bool) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("无效 Webhook URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!(
            "仅允许 http/https Webhook，拒绝 `{}`",
            parsed.scheme()
        ));
    }
    if !allow_private {
        match parsed.host() {
            Some(Host::Domain(d)) => {
                let low = d.to_ascii_lowercase();
                if low == "localhost"
                    || low.ends_with(".localhost")
                    || low.ends_with(".local")
                    || low.ends_with(".internal")
                {
                    return Err(format!("SSRF 防护：拒绝访问受限 Webhook 主机 `{d}`"));
                }
            }
            Some(Host::Ipv4(v4)) if is_private_v4(v4) => {
                return Err(format!("SSRF 防护：拒绝内网/回环 Webhook IP `{v4}`"));
            }
            Some(Host::Ipv6(v6)) if is_private_v6(v6) => {
                return Err(format!("SSRF 防护：拒绝内网/回环 Webhook IP `{v6}`"));
            }
            None => return Err("Webhook URL 缺少主机名".to_string()),
            _ => {}
        }
    }
    Ok(parsed)
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_unspecified()
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

fn is_private_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_private_v4(v4);
    }
    let seg = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg[0] & 0xfe00) == 0xfc00
        || (seg[0] & 0xffc0) == 0xfe80
}

/// HTTP 通知请求超时（秒），必须严格小于 `plugins/notify-bridge/hooks/hooks.json` 的 `timeout`（10s）。
pub const HTTP_TIMEOUT_SECS: u64 = 7;

/// 向全部已配置渠道（或 `target_channels` 子集）发送通知。
pub async fn send_notifications(
    cfg: &NotifyConfig,
    title: &str,
    message: &str,
    level: &str,
    target_channels: Option<&[String]>,
) -> Vec<Value> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .redirect(Policy::none())
        .build()
        .unwrap_or_default();

    let allowed = |ch: &str| {
        target_channels
            .is_none_or(|list| list.is_empty() || list.iter().any(|x| x.eq_ignore_ascii_case(ch)))
    };

    let full_text = format!(
        "[ZhuYe · {}] {title}\n{message}",
        level.to_ascii_uppercase()
    );
    let mut results = Vec::new();

    if cfg.desktop_notify && allowed("desktop") {
        let r = send_desktop_notification(title, message);
        results.push(json!({ "channel": "desktop", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.feishu_webhook_url.trim().is_empty() && allowed("feishu") {
        let mut body = json!({ "msg_type": "text", "content": { "text": full_text } });
        if !cfg.feishu_secret.trim().is_empty() {
            let ts = Utc::now().timestamp();
            let sign = sign_feishu(ts, cfg.feishu_secret.trim());
            body["timestamp"] = json!(ts.to_string());
            body["sign"] = json!(sign);
        }
        let r = post_json(
            &client,
            &cfg.feishu_webhook_url,
            &body,
            None,
            cfg.allow_private_webhooks,
        )
        .await;
        results.push(json!({ "channel": "feishu", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.wecom_webhook_url.trim().is_empty() && allowed("wecom") {
        let body = json!({ "msgtype": "markdown", "markdown": { "content": format!("**{title}**\n{message}") } });
        let r = post_json(
            &client,
            &cfg.wecom_webhook_url,
            &body,
            None,
            cfg.allow_private_webhooks,
        )
        .await;
        results.push(json!({ "channel": "wecom", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.dingtalk_webhook_url.trim().is_empty() && allowed("dingtalk") {
        let mut url = cfg.dingtalk_webhook_url.trim().to_string();
        if !cfg.dingtalk_secret.trim().is_empty() {
            let ts_ms = Utc::now().timestamp_millis();
            let sign = sign_dingtalk(ts_ms, cfg.dingtalk_secret.trim());
            let sep = if url.contains('?') { '&' } else { '?' };
            url.push_str(&format!("{sep}timestamp={ts_ms}&sign={sign}"));
        }
        let body = json!({ "msgtype": "text", "text": { "content": full_text } });
        let r = post_json(&client, &url, &body, None, cfg.allow_private_webhooks).await;
        results.push(json!({ "channel": "dingtalk", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.slack_webhook_url.trim().is_empty() && allowed("slack") {
        let body = json!({ "text": format!("*{title}*\n{message}") });
        let r = post_json(
            &client,
            &cfg.slack_webhook_url,
            &body,
            None,
            cfg.allow_private_webhooks,
        )
        .await;
        results.push(json!({ "channel": "slack", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.discord_webhook_url.trim().is_empty() && allowed("discord") {
        let body = json!({ "content": full_text });
        let r = post_json(
            &client,
            &cfg.discord_webhook_url,
            &body,
            None,
            cfg.allow_private_webhooks,
        )
        .await;
        results.push(json!({ "channel": "discord", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.telegram_bot_token.trim().is_empty()
        && !cfg.telegram_chat_id.trim().is_empty()
        && allowed("telegram")
    {
        let url = format!(
            "https://api.telegram.org/bot{}/sendMessage",
            cfg.telegram_bot_token.trim()
        );
        let body = json!({ "chat_id": cfg.telegram_chat_id.trim(), "text": full_text });
        let r = post_json(&client, &url, &body, None, cfg.allow_private_webhooks).await;
        results.push(json!({ "channel": "telegram", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.generic_webhook_url.trim().is_empty() && allowed("generic") {
        let body = json!({
            "source": "zhuye-notify-bridge",
            "ts": Utc::now().to_rfc3339(),
            "level": level,
            "title": title,
            "message": message,
        });
        let bearer = (!cfg.generic_bearer_token.trim().is_empty())
            .then_some(cfg.generic_bearer_token.trim());
        let r = post_json(
            &client,
            &cfg.generic_webhook_url,
            &body,
            bearer,
            cfg.allow_private_webhooks,
        )
        .await;
        results.push(json!({ "channel": "generic", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    results
}

async fn post_json(
    client: &reqwest::Client,
    raw_url: &str,
    body: &Value,
    bearer: Option<&str>,
    allow_private: bool,
) -> Result<(), String> {
    let url = validate_webhook_url(raw_url, allow_private)?;
    // 对域名执行 DNS 解析校验并钉定解析结果（阻断 DNS rebinding 指向私网地址）
    let pinned_client = if !allow_private && let Some(Host::Domain(domain)) = url.host() {
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs: Vec<_> = tokio::net::lookup_host((domain, port))
            .await
            .map_err(|e| format!("DNS 解析失败: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("SSRF 防护：DNS 未返回 `{domain}` 的任何地址"));
        }
        for sa in &addrs {
            let blocked = match sa.ip() {
                IpAddr::V4(v4) => is_private_v4(v4),
                IpAddr::V6(v6) => is_private_v6(v6),
            };
            if blocked {
                return Err(format!("SSRF 防护：域名解析至私网/保留地址 {}", sa.ip()));
            }
        }
        Some(
            reqwest::Client::builder()
                .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
                .redirect(Policy::none())
                .resolve_to_addrs(domain, &addrs)
                .build()
                .map_err(|e| format!("构建钉定 HTTP 客户端失败: {e}"))?,
        )
    } else {
        None
    };
    let active_client = pinned_client.as_ref().unwrap_or(client);
    let mut req = active_client.post(url).json(body);
    if let Some(tok) = bearer {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Webhook 发送失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Webhook 返回 HTTP {}", resp.status()));
    }
    Ok(())
}

fn send_desktop_notification(title: &str, message: &str) -> Result<(), String> {
    let safe_title = title
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ");
    let safe_msg = message
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ");
    if cfg!(target_os = "macos") {
        let script = format!("display notification \"{safe_msg}\" with title \"{safe_title}\"");
        let status = Command::new("osascript")
            .args(["-e", &script])
            .status()
            .map_err(|e| format!("调用 osascript 失败: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("osascript 退出码 {status}"))
        }
    } else if cfg!(target_os = "linux") {
        let status = Command::new("notify-send")
            .args([title, message])
            .status()
            .map_err(|e| format!("调用 notify-send 失败: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("notify-send 退出码 {status}"))
        }
    } else {
        Err("当前平台暂不支持免依赖原生桌面弹窗，请配置 IM Webhook 渠道".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_timeout_stays_below_hooks_json_timeout() {
        let raw = include_str!("../../../plugins/notify-bridge/hooks/hooks.json");
        let parsed: Value = serde_json::from_str(raw).unwrap();
        let timeout_secs = parsed["hooks"]["TurnSettled"][0]["hooks"][0]["timeout"]
            .as_u64()
            .expect("TurnSettled timeout");
        assert!(
            HTTP_TIMEOUT_SECS < timeout_secs,
            "HTTP_TIMEOUT_SECS={HTTP_TIMEOUT_SECS} must be < hooks.json timeout={timeout_secs}"
        );
    }
}
