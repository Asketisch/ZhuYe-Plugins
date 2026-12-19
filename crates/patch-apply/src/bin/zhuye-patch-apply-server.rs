//! `zhuye-patch-apply-server` — `plugins/patch-apply` MCP stdio 入口。

use zhuye_patch_apply::config::PatchConfig;
use zhuye_patch_apply::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = PatchConfig::from_env();
    eprintln!(
        "[zhuye-patch-apply] started (allow_write={}, backup={})",
        cfg.allow_write, cfg.create_backup
    );
    run_stdio_sync(
        "zhuye-patch-apply",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
