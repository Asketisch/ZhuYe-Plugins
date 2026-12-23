//! `zhuye-sec-hook` — `PreToolUse` 写入密钥防护钩子。
//!
//! 从 stdin 读入 `HookEvent` JSON，检查 `write` / `edit` / `notebook_edit` 载荷是否疑似
//! 包含硬编码密钥或私钥：
//! - `secret_guard_mode = "off"`：直接 `allow`；
//! - `secret_guard_mode = "warn"`（默认）：注入 `inject` 安全提醒而不阻断操作；
//! - `secret_guard_mode = "block"`：对命中项返回 `deny` 拦截写入。
//!
//! - `secret_guard_mode = "warn"`（默认）：异常或解析失败时注入提醒而不阻断操作；
//! - `secret_guard_mode = "block"`：命中或载荷异常时失败关闭返回 `deny`。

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
