//! `zhuye-infra-ops-server` — `plugins/infra-ops` 的 MCP stdio 入口。

use zhuye_infra_ops::config::InfraConfig;
use zhuye_infra_ops::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = InfraConfig::from_env();
    eprintln!(
        "[zhuye-infra-ops] started (allow_container_mutations={}, tail={})",
        cfg.allow_container_mutations, cfg.default_log_tail
    );
    run_stdio_sync(
        "zhuye-infra-ops",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
