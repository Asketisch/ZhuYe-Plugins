//! `zhuye-web-research-server` — `plugins/web-research` 的 MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_async;
use zhuye_web_research::config::WebResearchConfig;
use zhuye_web_research::{dispatch_tool, tools_json};

fn main() {
    let cfg = WebResearchConfig::from_env();
    eprintln!(
        "[zhuye-web-research] started (allow_network={}, cache_ttl={}m)",
        cfg.allow_network, cfg.cache_ttl_minutes
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-web-research] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-web-research",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            async move { dispatch_tool(&name, &args, &cfg_c).await }
        },
    ));
}
