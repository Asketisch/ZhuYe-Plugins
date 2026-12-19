//! `zhuye-spec-review-server` — `plugins/spec-review` 的 MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_sync;
use zhuye_spec_review::config::SpecReviewConfig;
use zhuye_spec_review::{dispatch_tool, tools_json};

fn main() {
    let cfg = SpecReviewConfig::from_env();
    eprintln!(
        "[zhuye-spec-review] started (specs_dir={}, allow_writes={})",
        cfg.specs_dir, cfg.allow_writes
    );
    run_stdio_sync(
        "zhuye-spec-review",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
