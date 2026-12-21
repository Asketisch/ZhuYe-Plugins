//! `zhuye-frontend-design-server` — `plugins/frontend-design` MCP stdio 入口。

use zhuye_frontend_design::config::DesignConfig;
use zhuye_frontend_design::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = DesignConfig::from_env();
    eprintln!(
        "[zhuye-frontend-design] started (max_files={})",
        cfg.max_files
    );
    run_stdio_sync(
        "zhuye-frontend-design",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
