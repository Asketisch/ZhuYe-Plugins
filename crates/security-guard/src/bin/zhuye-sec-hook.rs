//! `zhuye-sec-hook` — `PreToolUse` 写入密钥防护钩子。
//!
//! 从 stdin 读入 `HookEvent` JSON，检查 `write` / `edit` / `notebook_edit` 载荷是否疑似
//! 包含硬编码密钥或私钥：
//! - `secret_guard_mode = "off"`：直接 `allow`；
//! - `secret_guard_mode = "warn"`（默认）：注入 `inject` 安全提醒而不阻断操作；
//! - `secret_guard_mode = "block"`：对命中项返回 `deny` 拦截写入。
//!
//! 无论解析异常或无命中均以退出码 0 正常退出，避免异常破坏主流程。

use std::io::Read;

use zhuye_security_guard::config::SecurityConfig;
use zhuye_security_guard::evaluate_pre_tool_hook;

fn main() {
    let cfg = SecurityConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let decision = evaluate_pre_tool_hook(&raw, &cfg);
    println!("{decision}");
}
