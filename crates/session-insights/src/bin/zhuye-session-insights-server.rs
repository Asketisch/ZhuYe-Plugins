//! `zhuye-session-insights-server` —— stdio MCP 二进制入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_session_insights::config::SessionConfig;
use zhuye_session_insights::{dispatch_tool, tools_json};

fn main() {
    let cfg = SessionConfig::from_env();
    run_stdio_sync(
        "zhuye-session-insights-server",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
