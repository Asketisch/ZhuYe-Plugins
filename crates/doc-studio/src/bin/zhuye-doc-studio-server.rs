//! `zhuye-doc-studio-server` — `plugins/doc-studio` 的 MCP stdio 入口。

use zhuye_doc_studio::config::DocConfig;
use zhuye_doc_studio::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = DocConfig::from_env();
    eprintln!(
        "[zhuye-doc-studio] started (font={}, overwrite={})",
        cfg.docx_font_family, cfg.overwrite_existing
    );
    run_stdio_sync(
        "zhuye-doc-studio",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
