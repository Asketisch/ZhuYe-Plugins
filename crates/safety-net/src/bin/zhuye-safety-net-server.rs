//! `zhuye-safety-net-server` — `plugins/safety-net` 的 MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_safety_net::config::SafetyNetConfig;
use zhuye_safety_net::{dispatch_tool, tools_json};

fn main() {
    let cfg = SafetyNetConfig::from_env();
    eprintln!(
        "[zhuye-safety-net] started (mode={}, protect_secret_reads={})",
        cfg.safety_mode().as_str(),
        cfg.protect_secret_reads
    );
    run_stdio_sync(
        "zhuye-safety-net",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
