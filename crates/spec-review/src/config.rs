//! `spec-review` 配置解析。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

/// 插件配置（对应 `plugin.toml` `[user_config]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecReviewConfig {
    /// 规格目录（相对仓库根，默认 `.zhuye/specs`）。
    pub specs_dir: String,
    /// HTML/Markdown 审查报告导出目录（相对仓库根，默认 `.zhuye/reviews`）。
    pub export_dir: String,
    /// 是否允许写入规格与报告目录（绝不改动业务源代码）。
    pub allow_writes: bool,
    /// `review_simplify_audit` 函数行数告警阈值。
    pub max_function_lines: usize,
}

impl Default for SpecReviewConfig {
    fn default() -> Self {
        Self {
            specs_dir: ".zhuye/specs".to_string(),
            export_dir: ".zhuye/reviews".to_string(),
            allow_writes: true,
            max_function_lines: 80,
        }
    }
}

impl SpecReviewConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        if cfg.specs_dir.trim().is_empty() {
            cfg.specs_dir = ".zhuye/specs".to_string();
        }
        if cfg.export_dir.trim().is_empty() {
            cfg.export_dir = ".zhuye/reviews".to_string();
        }
        cfg.max_function_lines = cfg.max_function_lines.clamp(20, 500);
        cfg
    }
}
