//! `zhuye-bin-recon-server` — `plugins/bin-recon` MCP stdio 入口。

use zhuye_bin_recon::config::ReconConfig;
use zhuye_bin_recon::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = ReconConfig::from_env();
    eprintln!(
        "[zhuye-bin-recon] started (allow_external_tools={})",
        cfg.allow_external_tools
    );
    run_stdio_sync(
        "zhuye-bin-recon",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
