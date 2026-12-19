//! `zhuye-paper-cite-server` — `plugins/paper-cite` MCP stdio 入口。

use zhuye_paper_cite::config::CiteConfig;
use zhuye_paper_cite::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_async;

fn main() {
    let cfg = CiteConfig::from_env();
    eprintln!(
        "[zhuye-paper-cite] started (style={}, allow_network={})",
        cfg.default_style, cfg.allow_network
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-paper-cite] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-paper-cite",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            async move { dispatch_tool(&name, &args, &cfg_c).await }
        },
    ));
}
