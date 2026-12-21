//! `change-sandbox` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

/// 默认不跟踪的目录：体积大、可重建，或本身是版本库元数据。
pub const DEFAULT_EXCLUDE: &str =
    "**/node_modules/**,**/.git/**,**/target/**,**/dist/**,**/build/**,**/.venv/**";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShadowConfig {
    /// 单个文件留影的最大体积（MiB），超过只记事件不存对象。
    pub max_shadow_mb: u64,
    /// 单个变更集对象存储的上限（MiB）。
    pub max_store_mb: u64,
    /// 保留的变更集数量，超出后删除最旧的。
    pub keep_change_sets: usize,
    /// 逗号分隔的排除 glob（相对工作区）。
    pub exclude_globs: String,
    /// 只跟踪工作区内的文件。
    pub workspace_only: bool,
}

impl Default for ShadowConfig {
    fn default() -> Self {
        Self {
            max_shadow_mb: 16,
            max_store_mb: 256,
            keep_change_sets: 5,
            exclude_globs: DEFAULT_EXCLUDE.into(),
            workspace_only: true,
        }
    }
}

impl ShadowConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_shadow_mb = cfg.max_shadow_mb.clamp(1, 1024);
        cfg.max_store_mb = cfg.max_store_mb.clamp(1, 16_384);
        cfg.keep_change_sets = cfg.keep_change_sets.clamp(1, 100);
        cfg
    }
}
