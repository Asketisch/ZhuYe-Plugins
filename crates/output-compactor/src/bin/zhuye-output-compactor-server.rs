//! `zhuye-output-compactor-server` — `plugins/output-compactor` 的 MCP stdio 入口。

use zhuye_output_compactor::config::CompactorConfig;
use zhuye_output_compactor::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = CompactorConfig::from_env();
    eprintln!(
        "[zhuye-output-compactor] started (mode={}, archive_fts={})",
        cfg.compact_mode().as_str(),
        cfg.archive_raw_to_fts
    );
    run_stdio_sync(
        "zhuye-output-compactor",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
