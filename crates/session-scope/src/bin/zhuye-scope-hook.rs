//! `zhuye-scope-hook` — `PreToolUse` 会话级文件系统边界守卫。

use std::io::{Read, Write};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{PLUGIN_CONFIG_ENV, run_hook_guarded};
use zhuye_session_scope::config::{ScopeConfig, ScopeMode};
use zhuye_session_scope::evaluate_pre_tool_hook;

fn panic_decision(mode: ScopeMode) -> Value {
    match mode {
        ScopeMode::Off => json!({ "decision": "allow" }),
        ScopeMode::Warn => json!({
            "decision": "inject",
            "content": "[session-scope:panic] 钩子内部异常，本次文件访问未完成边界校验"
        }),
        ScopeMode::Ask => json!({
            "decision": "ask",
            "reason": "[session-scope:panic] 钩子内部异常，无法完成边界校验，请人工确认"
        }),
        ScopeMode::Enforce => json!({
            "decision": "deny",
            "reason": "[session-scope:panic] 钩子内部异常，enforce 模式下拒绝放行"
        }),
    }
}

fn main() {
    let fallback_mode = std::env::var(PLUGIN_CONFIG_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| serde_json::from_str::<ScopeConfig>(&s).ok())
        .map(|c| c.scope_mode())
        .unwrap_or(ScopeMode::Enforce);
    let decision = run_hook_guarded(
        || {
            if let Ok(raw_cfg) = std::env::var(PLUGIN_CONFIG_ENV)
                && !raw_cfg.trim().is_empty()
                && serde_json::from_str::<ScopeConfig>(&raw_cfg).is_err()
            {
                return json!({
                    "decision": "deny",
                    "reason": "[session-scope:invalid-config] ZHUYE_PLUGIN_CONFIG_JSON 解析失败，为防丢失 deny_globs 策略拒绝放行"
                });
            }
            let cfg = ScopeConfig::from_env();
            let mut raw = String::new();
            let _ = std::io::stdin().read_to_string(&mut raw);
            evaluate_pre_tool_hook(&raw, &cfg)
        },
        || panic_decision(fallback_mode),
    );
    // 宿主提前关闭管道时忽略 BrokenPipe，避免钩子进程异常 panic。
    let _ = writeln!(std::io::stdout().lock(), "{decision}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_decision_respects_scope_mode() {
        assert_eq!(panic_decision(ScopeMode::Off)["decision"], json!("allow"));
        assert_eq!(panic_decision(ScopeMode::Warn)["decision"], json!("inject"));
        assert_eq!(panic_decision(ScopeMode::Ask)["decision"], json!("ask"));
        assert_eq!(
            panic_decision(ScopeMode::Enforce)["decision"],
            json!("deny")
        );
        assert!(
            run_hook_guarded(
                || -> Value { panic!("boom") },
                || panic_decision(ScopeMode::Enforce)
            )["reason"]
                .as_str()
                .unwrap()
                .contains("session-scope:panic")
        );
    }
}
