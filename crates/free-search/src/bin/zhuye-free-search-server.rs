//! `zhuye-free-search-server` — `plugins/free-search` MCP stdio 入口。

use zhuye_free_search::config::FreeSearchConfig;
use zhuye_free_search::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_async;

fn main() {
    let cfg = FreeSearchConfig::from_env();
    eprintln!(
        "[zhuye-free-search] started (engines={:?})",
        cfg.enabled_engines()
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-free-search] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-free-search",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            async move { dispatch_tool(&name, &args, &cfg_c).await }
        },
    ));
}
