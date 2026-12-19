//! `zhuye-diagram-studio-server` — `plugins/diagram-studio` 的 MCP stdio 入口。

use zhuye_diagram_studio::config::DiagramConfig;
use zhuye_diagram_studio::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = DiagramConfig::from_env();
    eprintln!(
        "[zhuye-diagram-studio] started (theme={}, strict_mermaid={})",
        cfg.default_theme, cfg.strict_mermaid
    );
    run_stdio_sync(
        "zhuye-diagram-studio",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
