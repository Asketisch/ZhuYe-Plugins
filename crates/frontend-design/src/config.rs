//! `frontend-design` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignConfig {
    /// 审计与令牌统计时忽略的路径（逗号分隔 Glob）。
    pub exclude_globs: String,
    /// 单次调用最多读取的文件数。
    pub max_files: u64,
}

impl Default for DesignConfig {
    fn default() -> Self {
        Self {
            exclude_globs:
                "node_modules/**,dist/**,build/**,.next/**,coverage/**,target/**,.git/**,*.min.*"
                    .to_string(),
            max_files: 2000,
        }
    }
}

impl DesignConfig {
    /// 排除 Glob 列表（去掉空项）。
    pub fn exclude_patterns(&self) -> Vec<String> {
        self.exclude_globs
            .split(',')
            .map(str::trim)
            .filter(|pattern| !pattern.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_files = cfg.max_files.clamp(1, 20_000);
        cfg
    }
}
