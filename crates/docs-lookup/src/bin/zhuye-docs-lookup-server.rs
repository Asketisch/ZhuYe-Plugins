//! `zhuye-docs-lookup-server` — `plugins/docs-lookup` MCP stdio 入口。

use zhuye_docs_lookup::config::DocsLookupConfig;
use zhuye_docs_lookup::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_async;

fn main() {
    let cfg = DocsLookupConfig::from_env();
    eprintln!(
        "[zhuye-docs-lookup] started (allow_network={}, context7_key={})",
        cfg.allow_network,
        !cfg.context7_api_key.trim().is_empty()
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-docs-lookup] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-docs-lookup",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            async move { dispatch_tool(&name, &args, &cfg_c).await }
        },
    ));
}
