//! `zhuye-shadow-hook` — `PreToolUse` 写前影子快照钩子。
//!
//! 宿主对命令型钩子 fail-closed（超时或非零退出都会拒绝这次工具调用），所以这里的一切都只为
//! 「以 0 退出并输出 allow」服务：留影逻辑有 panic 兜底，输出失败也不抛出。

use std::io::{Read, Write};

use zhuye_change_sandbox::config::ShadowConfig;
use zhuye_change_sandbox::run_shadow_hook;

fn main() {
    let cfg = ShadowConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let decision = run_shadow_hook(&raw, &cfg);
    // println! 在管道断开时会 panic 并以非零码退出
    let _ = writeln!(std::io::stdout().lock(), "{decision}");
}
