//! `zhuye-think-graph-server` — `plugins/think-graph` MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_think_graph::config::ThinkGraphConfig;
use zhuye_think_graph::{dispatch_tool, tools_json};

fn main() {
    let cfg = ThinkGraphConfig::from_env();
    eprintln!(
        "[zhuye-think-graph] started (max_thoughts={}, allow_writes={})",
        cfg.max_thoughts, cfg.allow_writes
    );
    run_stdio_sync(
        "zhuye-think-graph",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
