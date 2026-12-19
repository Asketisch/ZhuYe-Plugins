//! `zhuye-task-board-server` — `plugins/task-board` MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_task_board::config::BoardConfig;
use zhuye_task_board::{dispatch_tool, tools_json};

fn main() {
    let cfg = BoardConfig::from_env();
    eprintln!("[zhuye-task-board] started (wip_limit={})", cfg.wip_limit);
    run_stdio_sync(
        "zhuye-task-board",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
