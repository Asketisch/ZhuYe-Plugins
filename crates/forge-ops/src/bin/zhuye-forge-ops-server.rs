//! `zhuye-forge-ops-server` —— stdio async MCP 二进制入口。

use zhuye_forge_ops::config::ForgeConfig;
use zhuye_forge_ops::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_async;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let cfg = ForgeConfig::from_env();
    run_stdio_async(
        "zhuye-forge-ops-server",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_clone = cfg.clone();
            async move { dispatch_tool(name, args, cfg_clone).await }
        },
    )
    .await;
}
