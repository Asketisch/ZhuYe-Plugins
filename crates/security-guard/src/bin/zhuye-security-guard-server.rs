//! `zhuye-security-guard-server` — `plugins/security-guard` 的 MCP stdio 入口。

use zhuye_plugin_mcp::run_stdio_async;
use zhuye_security_guard::config::SecurityConfig;
use zhuye_security_guard::{dispatch_tool, tools_json};

fn main() {
    let cfg = SecurityConfig::from_env();
    eprintln!(
        "[zhuye-security-guard] started (guard_mode={}, online_osv={})",
        cfg.secret_guard_mode, cfg.enable_online_osv
    );
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("[zhuye-security-guard] failed to initialize tokio runtime");
        std::process::exit(1);
    };
    rt.block_on(run_stdio_async(
        "zhuye-security-guard",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        move |name, args| {
            let cfg_c = cfg.clone();
            async move { dispatch_tool(&name, &args, &cfg_c).await }
        },
    ));
}
