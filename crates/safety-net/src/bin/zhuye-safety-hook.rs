//! `zhuye-safety-hook` — `PreToolUse` 高危命令与敏感凭据读取防护钩子。
//!
//! 监听 `bash`、`delete`、`read` 工具调用：
//! - `mode = "off"`：直接放行；
//! - `mode = "warn"`：返回 `inject` 提醒不阻断；
//! - `mode = "standard"`（默认）：拦截明显破坏性命令与敏感凭据读取；
//! - `mode = "strict"`：额外对 `eval` / 动态包装 / 非构建目录 `rm -rf` 触发人工 `ask`。

use std::io::{Read, Write};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{PLUGIN_CONFIG_ENV, run_hook_guarded};
use zhuye_safety_net::config::{SafetyMode, SafetyNetConfig};
use zhuye_safety_net::evaluate_pre_tool_hook;

fn panic_decision(mode: SafetyMode) -> Value {
    match mode {
        SafetyMode::Off => json!({ "decision": "allow" }),
        SafetyMode::Warn => json!({
            "decision": "inject",
            "content": "[safety-net:panic] 钩子内部异常，本次调用未完成安全校验"
        }),
        SafetyMode::Standard => json!({
            "decision": "ask",
            "reason": "[safety-net:panic] 钩子内部异常，无法完成安全校验，请人工确认"
        }),
        SafetyMode::Strict => json!({
            "decision": "deny",
            "reason": "[safety-net:panic] 钩子内部异常，strict 模式下拒绝放行"
        }),
    }
}

fn check_invalid_config(raw: Option<&str>) -> Option<Value> {
    let text = raw?.trim();
    if !text.is_empty() && serde_json::from_str::<SafetyNetConfig>(text).is_err() {
        // 修复原因/依据：配置解析失败若静默回退默认配置，会丢失 extra_block_rules 等安全策略，因此必须 fail-closed。
        return Some(json!({
            "decision": "deny",
            "reason": "[safety-net:invalid-config] ZHUYE_PLUGIN_CONFIG_JSON 解析失败，为防丢失安全策略拒绝放行"
        }));
    }
    None
}

fn main() {
    let raw_cfg = std::env::var(PLUGIN_CONFIG_ENV).ok();
    let fallback_mode = raw_cfg
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| serde_json::from_str::<SafetyNetConfig>(s).ok())
        .map_or(SafetyMode::Strict, |c| c.safety_mode());
    let decision = run_hook_guarded(
        || {
            if let Some(deny) = check_invalid_config(raw_cfg.as_deref()) {
                return deny;
            }
            let cfg = SafetyNetConfig::from_env();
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
    fn panic_decision_respects_safety_mode() {
        assert_eq!(panic_decision(SafetyMode::Off)["decision"], json!("allow"));
        assert_eq!(
            panic_decision(SafetyMode::Warn)["decision"],
            json!("inject")
        );
        assert_eq!(
            panic_decision(SafetyMode::Standard)["decision"],
            json!("ask")
        );
        assert_eq!(
            panic_decision(SafetyMode::Strict)["decision"],
            json!("deny")
        );
        assert!(
            run_hook_guarded(
                || -> Value { panic!("boom") },
                || panic_decision(SafetyMode::Strict)
            )["reason"]
                .as_str()
                .unwrap()
                .contains("safety-net:panic")
        );
    }
}
