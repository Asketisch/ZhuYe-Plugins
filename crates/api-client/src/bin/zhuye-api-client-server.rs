//! `zhuye-api-client-server` — `plugins/api-client` 的 MCP stdio 入口。

use std::sync::Arc;

use zhuye_api_client::config::ApiConfig;
use zhuye_api_client::webhook::WebhookHub;
use zhuye_api_client::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_async;

fn main() {
    let cfg = ApiConfig::from_env();
    let hub = Arc::new(WebhookHub::default());
    eprintln!(
        "[zhuye-api-client] started (allow_private_networks={}, timeout={}s)",
        cfg.allow_private_networks, cfg.timeout_secs
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-api-client] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-api-client",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            let hub_c = Arc::clone(&hub);
            async move { dispatch_tool(&name, &args, &cfg_c, &hub_c).await }
        },
    ));
}
