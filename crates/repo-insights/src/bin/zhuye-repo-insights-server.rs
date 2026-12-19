//! `zhuye-repo-insights-server` — `plugins/repo-insights` 的 MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_repo_insights::config::RepoConfig;
use zhuye_repo_insights::{dispatch_tool, tools_json};

fn main() {
    let cfg = RepoConfig::from_env();
    eprintln!(
        "[zhuye-repo-insights] started (budget={}, allow_codemod_apply={})",
        cfg.max_file_lines_budget, cfg.allow_codemod_apply
    );
    run_stdio_sync(
        "zhuye-repo-insights",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
