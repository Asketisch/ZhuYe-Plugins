//! `zhuye-config-vault-server` — `plugins/config-vault` MCP stdio 入口。

use zhuye_config_vault::config::VaultConfig;
use zhuye_config_vault::{dispatch_tool, tools_json};
use zhuye_plugin_mcp::run_stdio_sync;

fn main() {
    let cfg = VaultConfig::from_env();
    eprintln!(
        "[zhuye-config-vault] started (allow_restore={})",
        cfg.allow_restore
    );
    run_stdio_sync(
        "zhuye-config-vault",
        env!("CARGO_PKG_VERSION"),
        tools_json(),
        |name, args| dispatch_tool(name, args, &cfg),
    );
}
