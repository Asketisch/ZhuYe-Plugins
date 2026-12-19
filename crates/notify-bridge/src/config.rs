//! `notify-bridge` 插件配置（所有密钥字段在日志与状态输出中一律脱敏）。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyConfig {
    /// 是否启用 TurnSettled 自动通知 Hook。
    pub enabled: bool,
    /// 启用本地操作系统原生通知（macOS osascript / Linux notify-send）。
    pub desktop_notify: bool,
    /// 飞书 / Lark 自定义机器人 Webhook URL 与可选签名密钥。
    pub feishu_webhook_url: String,
    pub feishu_secret: String,
    /// 企业微信机器人 Webhook URL。
    pub wecom_webhook_url: String,
    /// 钉钉机器人 Webhook URL 与可选加签密钥。
    pub dingtalk_webhook_url: String,
    pub dingtalk_secret: String,
    /// Slack Incoming Webhook URL。
    pub slack_webhook_url: String,
    /// Discord Incoming Webhook URL。
    pub discord_webhook_url: String,
    /// Telegram Bot Token 与 Chat ID。
    pub telegram_bot_token: String,
    pub telegram_chat_id: String,
    /// 通用 JSON Webhook URL 与可选 Bearer Token。
    pub generic_webhook_url: String,
    pub generic_bearer_token: String,
    /// 是否在回合报错时始终触发通知。
    pub notify_on_error: bool,
    /// 普通成功回合至少调用多少个工具后才通知（避免简单寒暄刷屏）。
    pub min_tool_calls: u64,
    /// 通知防抖冷却秒数。
    pub cooldown_secs: u64,
    /// 是否允许向内网/回环地址发送 Webhook（默认 false，防 SSRF）。
    pub allow_private_webhooks: bool,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            desktop_notify: true,
            feishu_webhook_url: String::new(),
            feishu_secret: String::new(),
            wecom_webhook_url: String::new(),
            dingtalk_webhook_url: String::new(),
            dingtalk_secret: String::new(),
            slack_webhook_url: String::new(),
            discord_webhook_url: String::new(),
            telegram_bot_token: String::new(),
            telegram_chat_id: String::new(),
            generic_webhook_url: String::new(),
            generic_bearer_token: String::new(),
            notify_on_error: true,
            min_tool_calls: 3,
            cooldown_secs: 30,
            allow_private_webhooks: false,
        }
    }
}

impl NotifyConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.cooldown_secs = cfg.cooldown_secs.min(3600);
        cfg
    }

    /// 返回当前已配置的渠道名称列表（不含敏感凭据）。
    pub fn configured_channels(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.desktop_notify {
            out.push("desktop");
        }
        if !self.feishu_webhook_url.trim().is_empty() {
            out.push("feishu");
        }
        if !self.wecom_webhook_url.trim().is_empty() {
            out.push("wecom");
        }
        if !self.dingtalk_webhook_url.trim().is_empty() {
            out.push("dingtalk");
        }
        if !self.slack_webhook_url.trim().is_empty() {
            out.push("slack");
        }
        if !self.discord_webhook_url.trim().is_empty() {
            out.push("discord");
        }
        if !self.telegram_bot_token.trim().is_empty() && !self.telegram_chat_id.trim().is_empty() {
            out.push("telegram");
        }
        if !self.generic_webhook_url.trim().is_empty() {
            out.push("generic");
        }
        out
    }
}
