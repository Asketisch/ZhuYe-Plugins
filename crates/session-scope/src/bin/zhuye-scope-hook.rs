//! `zhuye-scope-hook` — `PreToolUse` 会话级文件系统边界守卫。

use std::io::Read;

use zhuye_session_scope::config::ScopeConfig;
use zhuye_session_scope::evaluate_pre_tool_hook;

fn main() {
    let cfg = ScopeConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    println!("{}", evaluate_pre_tool_hook(&raw, &cfg));
}
