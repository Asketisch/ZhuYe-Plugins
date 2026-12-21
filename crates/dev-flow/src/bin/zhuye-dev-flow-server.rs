//! `zhuye-dev-flow-server` — `plugins/dev-flow` MCP stdio 入口。

use zhuye_dev_flow::config::FlowConfig;
use zhuye_dev_flow::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = FlowConfig::from_env();
    eprintln!("[zhuye-dev-flow] started (allow_vague={})", cfg.allow_vague);
    run_stdio_sync(
        "zhuye-dev-flow",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
