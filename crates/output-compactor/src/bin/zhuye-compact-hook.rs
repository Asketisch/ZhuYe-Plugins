//! `zhuye-compact-hook` — `PostToolUse` bash 输出压缩与 FTS5 归档钩子。
//!
//! 当 `bash` 返回大体积冗余输出时，经 `rewrite_tool_output` 将精简版本回传给模型，
//! 并把原始完整输出归档进本地 SQLite FTS5 供按需检索。任何异常均静默回退 `allow` 并以 0 退出。

use std::io::{Read, Write};

use zhuye_output_compactor::config::CompactorConfig;
use zhuye_output_compactor::evaluate_post_tool_hook;
use zhuye_plugin_mcp::run_fail_open;

fn main() {
    let decision = run_fail_open(|| {
        let cfg = CompactorConfig::from_env();
        let mut raw = String::new();
        let _ = std::io::stdin().read_to_string(&mut raw);
        evaluate_post_tool_hook(&raw, &cfg)
    });
    let _ = writeln!(std::io::stdout(), "{decision}");
}
