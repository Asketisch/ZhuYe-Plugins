//! `zhuye-repo-pack-server` — `plugins/repo-pack` MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_repo_pack::config::RepoPackConfig;
use zhuye_repo_pack::{dispatch_tool, tools_json};

fn main() {
    let cfg = RepoPackConfig::from_env();
    eprintln!(
        "[zhuye-repo-pack] started (mask_secrets={})",
        cfg.mask_secrets
    );
    run_stdio_sync(
        "zhuye-repo-pack",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
