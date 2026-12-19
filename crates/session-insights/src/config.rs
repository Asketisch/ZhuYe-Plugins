//! `session-insights` 插件配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    /// 可选自定义会话日志目录；为空时自动探测 `$ZHUYE_HOME/rollouts` 或 `$ZHUYE_HOME/sessions`。
    pub sessions_dir: String,
    /// `AGENTS.md` 建议体积上限（KiB），超出时给出精简警告。
    pub agents_budget_kb: usize,
    /// `SKILL.md` 建议行数上限。
    pub skill_budget_lines: usize,
    /// 导出评测夹具前是否强制经过脱敏过滤（默认 true）。
    pub redact_before_export: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            sessions_dir: String::new(),
            agents_budget_kb: 32,
            skill_budget_lines: 500,
            redact_before_export: true,
        }
    }
}

impl SessionConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.agents_budget_kb = cfg.agents_budget_kb.clamp(4, 512);
        cfg.skill_budget_lines = cfg.skill_budget_lines.clamp(50, 5000);
        cfg
    }
}
