//! `zhuye-qa-bench-server` —— stdio async MCP 二进制入口。

use zhuye_plugin_mcp::run_stdio_async;
use zhuye_qa_bench::config::QaConfig;
use zhuye_qa_bench::{dispatch_tool, tools_json};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let cfg = QaConfig::from_env();
    run_stdio_async(
        "zhuye-qa-bench-server",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_clone = cfg.clone();
            async move { dispatch_tool(name, args, cfg_clone).await }
        },
    )
    .await;
}
