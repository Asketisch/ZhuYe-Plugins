//! `zhuye-session-scope-server` — `plugins/session-scope` MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_session_scope::config::ScopeConfig;
use zhuye_session_scope::{dispatch_tool, tools_json};

fn main() {
    let cfg = ScopeConfig::from_env();
    eprintln!(
        "[zhuye-session-scope] started (mode={})",
        cfg.scope_mode().as_str()
    );
    run_stdio_sync(
        "zhuye-session-scope",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
