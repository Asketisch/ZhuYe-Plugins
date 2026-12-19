//! `zhuye-error-procedures-server` — `plugins/error-procedures` MCP stdio 入口。

use zhuye_error_procedures::config::ProceduresConfig;
use zhuye_error_procedures::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = ProceduresConfig::from_env();
    eprintln!(
        "[zhuye-error-procedures] started (enabled={}, builtins={})",
        cfg.enabled, cfg.include_builtins
    );
    run_stdio_sync(
        "zhuye-error-procedures",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
