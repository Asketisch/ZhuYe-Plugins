//! `zhuye-notify-hook` — `TurnSettled` 多渠道自动通知钩子。

use std::io::Read;

use zhuye_notify_bridge::config::NotifyConfig;
use zhuye_notify_bridge::handle_turn_settled_hook;

fn main() {
    let cfg = NotifyConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        println!("{{\"decision\":\"allow\"}}");
        return;
    };
    let decision = rt.block_on(handle_turn_settled_hook(&raw, &cfg));
    println!("{decision}");
}
