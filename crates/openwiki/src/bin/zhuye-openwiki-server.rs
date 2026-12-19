//! `zhuye-openwiki-server` — `plugins/openwiki` 的 MCP stdio 入口。

use zhuye_openwiki::config::OpenWikiConfig;
use zhuye_openwiki::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = OpenWikiConfig::from_env();
    eprintln!(
        "[zhuye-openwiki] started (wiki_dir={}, allow_write={})",
        cfg.wiki_dir, cfg.allow_write
    );
    run_stdio_sync(
        "zhuye-openwiki",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
