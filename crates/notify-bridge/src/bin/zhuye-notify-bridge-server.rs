//! `zhuye-notify-bridge-server` — `plugins/notify-bridge` MCP stdio 入口。

use zhuye_notify_bridge::config::NotifyConfig;
use zhuye_notify_bridge::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_async;

fn main() {
    let cfg = NotifyConfig::from_env();
    eprintln!(
        "[zhuye-notify-bridge] started (channels={:?})",
        cfg.configured_channels()
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-notify-bridge] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-notify-bridge",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            async move { dispatch_tool(&name, &args, &cfg_c).await }
        },
    ));
}
