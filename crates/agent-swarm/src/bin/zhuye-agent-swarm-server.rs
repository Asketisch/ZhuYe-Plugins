//! `zhuye-agent-swarm-server` — `plugins/agent-swarm` MCP stdio 入口。

use zhuye_agent_swarm::config::SwarmConfig;
use zhuye_agent_swarm::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = SwarmConfig::from_env();
    run_stdio_sync(
        "zhuye-agent-swarm",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
