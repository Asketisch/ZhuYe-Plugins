//! `zhuye-proc-hook` — `PostToolUseFailure` / 错误态 `PostToolUse` 经验卡按需注入钩子。

use std::io::{Read, Write};

use zhuye_error_procedures::config::ProceduresConfig;
use zhuye_error_procedures::evaluate_error_hook;
use zhuye_plugin_mcp::run_fail_open;

fn main() {
    let decision = run_fail_open(|| {
        let cfg = ProceduresConfig::from_env();
        let mut raw = String::new();
        let _ = std::io::stdin().read_to_string(&mut raw);
        evaluate_error_hook(&raw, &cfg)
    });
    let _ = writeln!(std::io::stdout(), "{decision}");
}
