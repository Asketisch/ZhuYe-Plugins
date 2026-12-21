//! `zhuye-lens-hook` — `PostToolUse` 编辑后即时诊断钩子。
//!
//! 宿主对命令型钩子 fail-closed（超时或非零退出都算失败），所以诊断逻辑有 panic 兜底、
//! 时间预算不超过 `hooks.json` 的超时，输出失败也不抛出。

use std::io::{Read, Write};

use zhuye_edit_lens::config::LensConfig;
use zhuye_edit_lens::event::run_lens_hook;

fn main() {
    let cfg = LensConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let decision = run_lens_hook(&raw, &cfg);
    // println! 在管道断开时会 panic 并以非零码退出
    let _ = writeln!(std::io::stdout().lock(), "{decision}");
}
