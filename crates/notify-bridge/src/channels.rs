//! 多渠道通知发送、飞书/钉钉 HMAC-SHA256 签名、SSRF 防护与 OS 原生通知。

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha2::Sha256;
use url::{Host, Url};
use zhuye_plugin_mcp::{is_blocked_hostname, is_restricted_ip};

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

/// 校验 Telegram Bot Token，阻断路径/查询/权威段注入字符。
pub fn validate_telegram_token(token: &str) -> Result<&str, String> {
    let trimmed = token.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            matches!(c, '/' | '?' | '#' | '@' | '\\') || c.is_whitespace() || c.is_control()
        })
    {
        return Err("无效的 Telegram bot token".to_string());
    }
    Ok(trimmed)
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
                // 剥离 DNS FQDN 尾点，防止 `localhost.` 绕过黑名单检查。
                let clean = d.trim_end_matches('.');
                if is_blocked_hostname(clean) {
                    return Err(format!("SSRF 防护：拒绝访问受限 Webhook 主机 `{d}`"));
                }
            }
            Some(Host::Ipv4(v4)) if is_restricted_ip(std::net::IpAddr::V4(v4)) => {
                return Err(format!("SSRF 防护：拒绝内网/回环 Webhook IP `{v4}`"));
            }
            Some(Host::Ipv6(v6)) if is_restricted_ip(std::net::IpAddr::V6(v6)) => {
                return Err(format!("SSRF 防护：拒绝内网/回环 Webhook IP `{v6}`"));
            }
            None => return Err("Webhook URL 缺少主机名".to_string()),
            _ => {}
        }
    }
    Ok(parsed)
}

/// HTTP 通知请求超时（秒），必须严格小于 `plugins/notify-bridge/hooks/hooks.json` 的 `timeout`（10s）。
pub const HTTP_TIMEOUT_SECS: u64 = 7;

/// 多渠道发送共享的总截止预算（秒），确保钩子总耗时严格低于 `hooks.json` 的 10s 超时。
pub const TOTAL_NOTIFY_DEADLINE_SECS: u64 = 8;

/// 单次原生桌面通知命令最长等待时长（秒）。
const DESKTOP_CMD_MAX_SECS: u64 = 3;

/// 向全部已配置渠道（或 `target_channels` 子集）发送通知。
pub async fn send_notifications(
    cfg: &NotifyConfig,
    title: &str,
    message: &str,
    level: &str,
    target_channels: Option<&[String]>,
) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(TOTAL_NOTIFY_DEADLINE_SECS);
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
        let r = match remaining_budget(deadline) {
            Some(rem) => send_desktop_notification(
                title,
                message,
                rem.min(Duration::from_secs(DESKTOP_CMD_MAX_SECS)),
            ),
            None => Err("已超出通知总耗时预算".to_string()),
        };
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
            deadline,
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
            deadline,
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
        let r = post_json(
            &client,
            &url,
            &body,
            None,
            cfg.allow_private_webhooks,
            deadline,
        )
        .await;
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
            deadline,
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
            deadline,
        )
        .await;
        results.push(json!({ "channel": "discord", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    if !cfg.telegram_bot_token.trim().is_empty()
        && !cfg.telegram_chat_id.trim().is_empty()
        && allowed("telegram")
    {
        let r = match validate_telegram_token(&cfg.telegram_bot_token) {
            Ok(tok) => {
                let url = format!("https://api.telegram.org/bot{tok}/sendMessage");
                let body = json!({ "chat_id": cfg.telegram_chat_id.trim(), "text": full_text });
                post_json(
                    &client,
                    &url,
                    &body,
                    None,
                    cfg.allow_private_webhooks,
                    deadline,
                )
                .await
            }
            Err(e) => Err(e),
        };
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
            deadline,
        )
        .await;
        results.push(json!({ "channel": "generic", "ok": r.is_ok(), "detail": r.err().unwrap_or_else(|| "sent".into()) }));
    }
    results
}

fn remaining_budget(deadline: Instant) -> Option<Duration> {
    let now = Instant::now();
    if now >= deadline {
        None
    } else {
        Some((deadline - now).min(Duration::from_secs(HTTP_TIMEOUT_SECS)))
    }
}

async fn post_json(
    client: &reqwest::Client,
    raw_url: &str,
    body: &Value,
    bearer: Option<&str>,
    allow_private: bool,
    deadline: Instant,
) -> Result<(), String> {
    let rem = remaining_budget(deadline).ok_or_else(|| "已超出通知总耗时预算".to_string())?;
    let url = validate_webhook_url(raw_url, allow_private)?;
    // 对域名执行 DNS 解析校验并钉定解析结果（阻断 DNS rebinding 指向私网地址）
    let pinned_client = if !allow_private && let Some(Host::Domain(domain)) = url.host() {
        let clean_domain = domain.trim_end_matches('.');
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs: Vec<_> =
            tokio::time::timeout(rem, tokio::net::lookup_host((clean_domain, port)))
                .await
                .map_err(|_| "DNS 解析超时（已达总耗时预算）".to_string())?
                .map_err(|e| format!("DNS 解析失败: {e}"))?
                .collect();
        if addrs.is_empty() {
            return Err(format!("SSRF 防护：DNS 未返回 `{domain}` 的任何地址"));
        }
        for sa in &addrs {
            if is_restricted_ip(sa.ip()) {
                return Err(format!("SSRF 防护：域名解析至私网/保留地址 {}", sa.ip()));
            }
        }
        let req_rem =
            remaining_budget(deadline).ok_or_else(|| "已超出通知总耗时预算".to_string())?;
        Some(
            reqwest::Client::builder()
                .timeout(req_rem)
                .redirect(Policy::none())
                .resolve_to_addrs(domain, &addrs)
                .build()
                .map_err(|e| format!("构建钉定 HTTP 客户端失败: {e}"))?,
        )
    } else {
        None
    };
    let req_rem = remaining_budget(deadline).ok_or_else(|| "已超出通知总耗时预算".to_string())?;
    let active_client = pinned_client.as_ref().unwrap_or(client);
    let mut req = active_client.post(url).timeout(req_rem).json(body);
    if let Some(tok) = bearer {
        req = req.bearer_auth(tok);
    }
    let resp = tokio::time::timeout(req_rem, req.send())
        .await
        .map_err(|_| "Webhook 发送超时（已达总耗时预算）".to_string())?
        .map_err(|e| format!("Webhook 发送失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Webhook 返回 HTTP {}", resp.status()));
    }
    Ok(())
}

fn drain_to_eof_discard<R: Read>(mut reader: R) {
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn run_desktop_cmd_bounded(mut cmd: Command, label: &str, timeout: Duration) -> Result<(), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("调用 {label} 失败: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let t_out = stdout.map(|s| thread::spawn(move || drain_to_eof_discard(s)));
    let t_err = stderr.map(|s| thread::spawn(move || drain_to_eof_discard(s)));
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(t) = t_out {
                    let _ = t.join();
                }
                if let Some(t) = t_err {
                    let _ = t.join();
                }
                return if status.success() {
                    Ok(())
                } else {
                    Err(format!("{label} 退出码 {status}"))
                };
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // 超时后仅丢弃 drain 线程句柄而不 join，防止子孙进程继承管道造成挂死。
                    drop((t_out, t_err));
                    return Err(format!("{label} 执行超时（>{}ms）", timeout.as_millis()));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                drop((t_out, t_err));
                return Err(format!("等待 {label} 失败: {e}"));
            }
        }
    }
}

fn send_desktop_notification(title: &str, message: &str, timeout: Duration) -> Result<(), String> {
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
        let mut cmd = Command::new("osascript");
        cmd.args(["-e", &script]);
        run_desktop_cmd_bounded(cmd, "osascript", timeout)
    } else if cfg!(target_os = "linux") {
        let mut cmd = Command::new("notify-send");
        // 增加 `--` 结束选项解析，防止标题以 `-` 开头被识别为命令行参数。
        cmd.args(["--", title, message]);
        run_desktop_cmd_bounded(cmd, "notify-send", timeout)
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
        assert!(
            TOTAL_NOTIFY_DEADLINE_SECS < timeout_secs,
            "TOTAL_NOTIFY_DEADLINE_SECS={TOTAL_NOTIFY_DEADLINE_SECS} must be < hooks.json timeout={timeout_secs}"
        );
    }

    #[test]
    fn validate_webhook_and_telegram_token_reject_bypass() {
        assert!(validate_webhook_url("http://localhost./hook", false).is_err());
        assert!(validate_webhook_url("http://0.1.2.3/hook", false).is_err());
        assert!(validate_webhook_url("http://198.18.0.1/hook", false).is_err());
        assert!(validate_telegram_token("123:abc/../../evil").is_err());
        assert!(validate_telegram_token("123:abc?x=1").is_err());
        assert!(validate_telegram_token("123:abc@host").is_err());
        assert!(validate_telegram_token("123456:AAH_valid-token_01").is_ok());
    }
}
