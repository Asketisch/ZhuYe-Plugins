//! `zhuye-safety-hook` — `PreToolUse` 高危命令与敏感凭据读取防护钩子。
//!
//! 监听 `bash`、`delete`、`read` 工具调用：
//! - `mode = "off"`：直接放行；
//! - `mode = "warn"`：返回 `inject` 提醒不阻断；
//! - `mode = "standard"`（默认）：拦截明显破坏性命令与敏感凭据读取；
//! - `mode = "strict"`：额外对 `eval` / 动态包装 / 非构建目录 `rm -rf` 触发人工 `ask`。

use std::io::Read;

use zhuye_safety_net::config::SafetyNetConfig;
use zhuye_safety_net::evaluate_pre_tool_hook;

fn main() {
    let cfg = SafetyNetConfig::from_env();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let decision = evaluate_pre_tool_hook(&raw, &cfg);
    println!("{decision}");
}
