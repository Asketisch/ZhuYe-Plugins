//! `zhuye-sec-hook` — `PreToolUse` 写入密钥防护钩子。
//!
//! 从 stdin 读入 `HookEvent` JSON，检查 `write` / `edit` / `notebook_edit` 载荷是否疑似
//! 包含硬编码密钥或私钥：
//! - `secret_guard_mode = "off"`：直接 `allow`；
//! - `secret_guard_mode = "warn"`（默认）：注入 `inject` 安全提醒而不阻断操作；
//! - `secret_guard_mode = "block"`：对命中项返回 `deny` 拦截写入。
//!
//! - `secret_guard_mode = "warn"`（默认）：异常或解析失败时注入提醒而不阻断操作；
//! - `secret_guard_mode = "block"`：命中或载荷异常时失败关闭返回 `deny`。

use std::io::{Read, Write};

use serde_json::{Value, json};
use zhuye_plugin_mcp::run_hook_guarded;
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

fn main() {
    let cfg = SecurityConfig::from_env();
    let mode = cfg.secret_guard_mode.clone();
    let decision = run_hook_guarded(
        || {
            let mut raw = String::new();
            let _ = std::io::stdin().read_to_string(&mut raw);
            evaluate_pre_tool_hook(&raw, &cfg)
        },
        || panic_decision(&mode),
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
