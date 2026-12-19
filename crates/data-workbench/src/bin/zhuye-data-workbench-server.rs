//! `zhuye-data-workbench-server` — `plugins/data-workbench` 的 MCP stdio 入口。

use zhuye_data_workbench::config::DataConfig;
use zhuye_data_workbench::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = DataConfig::from_env();
    eprintln!(
        "[zhuye-data-workbench] started (allow_writes={}, row_limit={})",
        cfg.allow_writes, cfg.default_row_limit
    );
    run_stdio_sync(
        "zhuye-data-workbench",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
