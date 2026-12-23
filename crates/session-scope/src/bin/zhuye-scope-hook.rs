//! `zhuye-scope-hook` — `PreToolUse` 会话级文件系统边界守卫。

use std::io::Read;

use serde_json::json;
use zhuye_plugin_mcp::PLUGIN_CONFIG_ENV;
use zhuye_session_scope::config::ScopeConfig;
use zhuye_session_scope::evaluate_pre_tool_hook;

fn main() {
    if let Ok(raw_cfg) = std::env::var(PLUGIN_CONFIG_ENV)
        && !raw_cfg.trim().is_empty()
        && serde_json::from_str::<ScopeConfig>(&raw_cfg).is_err()
    {
        println!(
            "{}",
            json!({
                "decision": "deny",
                "reason": "[session-scope:invalid-config] ZHUYE_PLUGIN_CONFIG_JSON 解析失败，为防丢失 deny_globs 策略拒绝放行"
            })
        );
        return;
    }
    let cfg = ScopeConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    println!("{}", evaluate_pre_tool_hook(&raw, &cfg));
}
