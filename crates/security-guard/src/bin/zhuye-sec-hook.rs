//! `zhuye-sec-hook` — `PreToolUse` 写入密钥防护钩子。
//!
//! 从 stdin 读入 `HookEvent` JSON，检查 `write` / `edit` / `notebook_edit` 载荷是否疑似
//! 包含硬编码密钥或私钥：
//! - `secret_guard_mode = "off"`：直接 `allow`；
//! - `secret_guard_mode = "warn"`（默认）：注入 `inject` 安全提醒而不阻断操作（异常或解析失败时亦注入提醒）；
//! - `secret_guard_mode = "block"`：命中或载荷异常时失败关闭返回 `deny`。

use std::io::{Read, Write};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{PLUGIN_CONFIG_ENV, run_hook_guarded};
use zhuye_security_guard::config::SecurityConfig;
use zhuye_security_guard::evaluate_pre_tool_hook;

fn panic_decision(mode: &str) -> Value {
    match mode {
        "off" => json!({ "decision": "allow" }),
        "block" => json!({
            "decision": "deny",
            "reason": "[security-guard:panic] 钩子内部异常，block 模式下拒绝放行"
        }),
        _ => json!({
            "decision": "inject",
            "content": "[security-guard:panic] 钩子内部异常，本次写入未完成密钥扫描"
        }),
    }
}

fn check_invalid_config(raw: Option<&str>) -> Option<Value> {
    let text = raw?.trim();
    if !text.is_empty() && serde_json::from_str::<SecurityConfig>(text).is_err() {
        // 修复原因/依据：配置解析失败若静默回退默认 warn 模式，可能将用户配置的 block 降级，因此必须 fail-closed。
        return Some(json!({
            "decision": "deny",
            "reason": "[security-guard:invalid-config] ZHUYE_PLUGIN_CONFIG_JSON 解析失败，为防策略降级拒绝放行"
        }));
    }
    None
}

fn main() {
    let raw_cfg = std::env::var(PLUGIN_CONFIG_ENV).ok();
    let fallback_mode = raw_cfg
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| serde_json::from_str::<SecurityConfig>(s).ok())
        .map_or_else(|| "block".to_string(), |c| c.secret_guard_mode);
    let decision = run_hook_guarded(
        || {
            if let Some(deny) = check_invalid_config(raw_cfg.as_deref()) {
                return deny;
            }
            let cfg = SecurityConfig::from_env();
            let mut raw = String::new();
            let _ = std::io::stdin().read_to_string(&mut raw);
            evaluate_pre_tool_hook(&raw, &cfg)
        },
        || panic_decision(&fallback_mode),
    );
    // 宿主提前关闭管道时忽略 BrokenPipe，避免钩子进程异常 panic。
    let _ = writeln!(std::io::stdout().lock(), "{decision}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_decision_respects_security_mode() {
        assert_eq!(panic_decision("off")["decision"], json!("allow"));
        assert_eq!(panic_decision("warn")["decision"], json!("inject"));
        assert_eq!(panic_decision("block")["decision"], json!("deny"));
        assert!(
            run_hook_guarded(|| -> Value { panic!("boom") }, || panic_decision("block"))["reason"]
                .as_str()
                .unwrap()
                .contains("security-guard:panic")
        );
    }
}
