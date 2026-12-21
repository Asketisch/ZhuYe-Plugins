//! `dev-flow` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowConfig {
    /// 是否放行含糊的回答（放行后仍会如实标记 `vague`）。
    pub allow_vague: bool,
    /// 去掉含糊词与标点之后，回答至少要有这么多字符才算具体。
    pub min_answer_chars: u64,
    /// 单个主题最多保留多少条进度记录。
    pub max_notes: u64,
}

impl Default for FlowConfig {
    fn default() -> Self {
        Self {
            allow_vague: false,
            min_answer_chars: 8,
            max_notes: 2000,
        }
    }
}

impl FlowConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.min_answer_chars = cfg.min_answer_chars.clamp(2, 80);
        cfg.max_notes = cfg.max_notes.clamp(10, 20_000);
        cfg
    }
}
