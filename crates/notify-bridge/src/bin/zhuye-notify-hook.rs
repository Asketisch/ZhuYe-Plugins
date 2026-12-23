//! `zhuye-notify-hook` — `TurnSettled` 多渠道自动通知钩子。

use std::io::{Read, Write};

use serde_json::json;
use zhuye_notify_bridge::config::NotifyConfig;
use zhuye_notify_bridge::handle_turn_settled_hook;
use zhuye_plugin_mcp::run_fail_open;

fn main() {
    let decision = run_fail_open(|| {
        let cfg = NotifyConfig::from_env();
        let mut raw = String::new();
        let _ = std::io::stdin().read_to_string(&mut raw);
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return json!({ "decision": "allow" });
        };
        rt.block_on(handle_turn_settled_hook(&raw, &cfg))
    });
    let _ = writeln!(std::io::stdout(), "{decision}");
}
