//! `zhuye_notify_bridge` —— 多渠道通知桥 MCP 工具与 `TurnSettled` 自动通知钩子。

pub mod channels;
pub mod config;

use std::fs::{OpenOptions, create_dir_all};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, ok_json, opt_str, opt_str_vec, opt_u64, readonly_tool, req_str, zhuye_home_dir,
};

use crate::channels::send_notifications;
use crate::config::NotifyConfig;

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            {
                "name": "notify_send",
                "description": "向已配置的通知渠道（飞书/企业微信/钉钉/Slack/Discord/Telegram/通用 Webhook/桌面原生弹窗）发送任务里程碑或告警通知。",
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "message": { "type": "string" },
                        "level": { "type": "string", "enum": ["info", "success", "warning", "error"], "default": "info" },
                        "channels": { "type": "array", "items": { "type": "string" }, "description": "可选限定渠道名" }
                    },
                    "required": ["title", "message"]
                }
            },
            {
                "name": "notify_test",
                "description": "向已配置渠道发送一条轻量连通性测试消息。",
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "channels": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            readonly_tool(
                "notify_status",
                "查看已启用的通知渠道、冷却阈值与 TurnSettled 触发策略（严禁回显任何 Webhook/Token 明文）。",
                json!({ "type": "object", "properties": {} })
            ),
            readonly_tool(
                "notify_history",
                "读取近期通知投递历史（`$ZHUYE_HOME/notify-bridge/history.jsonl`）。",
                json!({
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                    }
                })
            )
        ]
    })
}

/// 分发异步 MCP 工具调用。
pub async fn dispatch_tool(name: &str, args: &Value, cfg: &NotifyConfig) -> Value {
    match name {
        "notify_send" => {
            let title = match req_str(args, "title") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let message = match req_str(args, "message") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let level = opt_str(args, "level").unwrap_or("info");
            let ch_vec = opt_str_vec(args, "channels");
            let filter = (!ch_vec.is_empty()).then_some(ch_vec.as_slice());
            let results = send_notifications(cfg, title, message, level, filter).await;
            let _ = append_history(&history_path(), title, level, &results);
            let sent_count = results
                .iter()
                .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
                .count();
            ok_json(&json!({ "sent_count": sent_count, "results": results }))
        }
        "notify_test" => {
            let ch_vec = opt_str_vec(args, "channels");
            let filter = (!ch_vec.is_empty()).then_some(ch_vec.as_slice());
            let results = send_notifications(
                cfg,
                "ZhuYe 通知连通性测试",
                "如果你收到这条消息，说明 notify-bridge 配置正常。",
                "info",
                filter,
            )
            .await;
            let _ = append_history(&history_path(), "ZhuYe 通知连通性测试", "info", &results);
            ok_json(&json!({ "tested_count": results.len(), "results": results }))
        }
        "notify_status" => ok_json(&json!({
            "enabled": cfg.enabled,
            "configured_channels": cfg.configured_channels(),
            "notify_on_error": cfg.notify_on_error,
            "min_tool_calls": cfg.min_tool_calls,
            "cooldown_secs": cfg.cooldown_secs,
            "allow_private_webhooks": cfg.allow_private_webhooks,
        })),
        "notify_history" => {
            let limit = opt_u64(args, "limit", 20).clamp(1, 100) as usize;
            ok_json(&read_history(&history_path(), limit))
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

/// 评估并按需投递 `TurnSettled` 事件通知（始终返回 `allow`，不阻塞主回合）。
pub async fn handle_turn_settled_hook(raw: &str, cfg: &NotifyConfig) -> Value {
    if !cfg.enabled || raw.trim().is_empty() {
        return json!({ "decision": "allow" });
    }
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return json!({ "decision": "allow" });
    };
    let had_error = ev
        .get("had_error")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let tool_calls = ev.get("tool_calls").and_then(Value::as_u64).unwrap_or(0);
    let should_fire = (had_error && cfg.notify_on_error) || tool_calls >= cfg.min_tool_calls;
    if !should_fire {
        return json!({ "decision": "allow" });
    }
    if in_cooldown(&cooldown_marker_path(), cfg.cooldown_secs) {
        return json!({ "decision": "allow" });
    }

    let summary = ev
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("回合已完成")
        .chars()
        .take(300)
        .collect::<String>();
    let ws = ev.get("workspace").and_then(Value::as_str).unwrap_or("");
    let total_tokens = ev.get("total_tokens").and_then(Value::as_u64).unwrap_or(0);
    let (title, level) = if had_error {
        ("任务执行异常".to_string(), "error")
    } else {
        ("长任务已完成".to_string(), "success")
    };
    let msg = format!(
        "工作区：{ws}\n工具调用：{tool_calls} 次 · Tokens：{total_tokens}\n摘要：{summary}"
    );
    let results = send_notifications(cfg, &title, &msg, level, None).await;
    let _ = touch_cooldown(&cooldown_marker_path());
    let _ = append_history(&history_path(), &title, level, &results);
    json!({ "decision": "allow" })
}

pub fn history_path() -> PathBuf {
    zhuye_home_dir().join("notify-bridge").join("history.jsonl")
}

fn cooldown_marker_path() -> PathBuf {
    zhuye_home_dir().join("notify-bridge").join(".last_sent")
}

fn in_cooldown(path: &Path, secs: u64) -> bool {
    if secs == 0 {
        return false;
    }
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(last_ts) = raw.trim().parse::<i64>() else {
        return false;
    };
    Utc::now().timestamp() - last_ts < secs as i64
}

fn touch_cooldown(path: &Path) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        create_dir_all(p)?;
    }
    std::fs::write(path, Utc::now().timestamp().to_string())
}

fn append_history(path: &Path, title: &str, level: &str, results: &[Value]) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        create_dir_all(p)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(
        f,
        "{}",
        json!({
            "ts": Utc::now().to_rfc3339(),
            "title": title,
            "level": level,
            "results": results,
        })
    )
}

fn read_history(path: &Path, limit: usize) -> Value {
    if !path.is_file() {
        return json!({ "count": 0, "items": [] });
    }
    let Ok(f) = std::fs::File::open(path) else {
        return json!({ "count": 0, "items": [] });
    };
    let mut items = Vec::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            items.push(v);
            if items.len() > limit {
                items.remove(0);
            }
        }
    }
    items.reverse();
    json!({ "count": items.len(), "items": items })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn webhook_signatures_and_ssrf_guards_work() {
        let s1 = channels::sign_feishu(1700000000, "my-secret");
        assert!(!s1.is_empty());
        let s2 = channels::sign_dingtalk(1700000000000, "my-secret");
        assert!(!s2.is_empty());
        assert!(channels::validate_webhook_url("http://127.0.0.1:8080/hook", false).is_err());
        assert!(channels::validate_webhook_url("http://169.254.169.254/latest", false).is_err());
        assert!(
            channels::validate_webhook_url("https://hooks.slack.com/services/a/b/c", false).is_ok()
        );
    }

    #[tokio::test]
    async fn sends_to_generic_webhook_and_slack_mock() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/generic"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/slack"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        let cfg = NotifyConfig {
            desktop_notify: false,
            allow_private_webhooks: true,
            generic_webhook_url: format!("{}/generic", server.uri()),
            slack_webhook_url: format!("{}/slack", server.uri()),
            ..NotifyConfig::default()
        };
        let res = send_notifications(&cfg, "构建完成", "全部测试通过", "success", None).await;
        assert_eq!(res.len(), 2);
        assert!(res.iter().all(|r| r["ok"] == json!(true)));
    }
}
