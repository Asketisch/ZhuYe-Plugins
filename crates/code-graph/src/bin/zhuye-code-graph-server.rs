//! `zhuye-code-graph-server` — `plugins/code-graph` MCP stdio 入口。

use zhuye_code_graph::config::CodeGraphConfig;
use zhuye_code_graph::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = CodeGraphConfig::from_env();
    eprintln!("[zhuye-code-graph] started (max_files={})", cfg.max_files);
    run_stdio_sync(
        "zhuye-code-graph",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
