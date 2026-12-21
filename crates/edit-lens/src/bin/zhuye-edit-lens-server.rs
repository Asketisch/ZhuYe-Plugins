//! `zhuye-edit-lens-server` — `plugins/edit-lens` MCP stdio 入口。

use zhuye_edit_lens::config::LensConfig;
use zhuye_edit_lens::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = LensConfig::from_env();
    run_stdio_sync(
        "zhuye-edit-lens",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
