//! `zhuye-change-sandbox-server` — `plugins/change-sandbox` MCP stdio 入口。

use zhuye_change_sandbox::config::ShadowConfig;
use zhuye_change_sandbox::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = ShadowConfig::from_env();
    run_stdio_sync(
        "zhuye-change-sandbox",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
