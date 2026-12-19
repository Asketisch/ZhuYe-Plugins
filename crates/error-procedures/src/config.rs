//! `error-procedures` 插件配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

/// Hook 运行模式。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProceduresConfig {
    /// 是否启用 Hook 自动匹配注入（true = active, false = off）。
    pub enabled: bool,
    /// 是否加载内置 20 张常见开发排障经验卡。
    pub include_builtins: bool,
    /// 单次报错最多注入几张经验卡（1..=5，避免噪声）。
    pub max_hints_per_error: usize,
    /// 可选自定义全局经验卡目录（默认 `$ZHUYE_HOME/procedures`）。
    pub global_dir: String,
    /// 是否允许 MCP 工具新增/更新/删除经验卡。
    pub allow_writes: bool,
}

impl Default for ProceduresConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            include_builtins: true,
            max_hints_per_error: 2,
            global_dir: String::new(),
            allow_writes: true,
        }
    }
}

impl ProceduresConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_hints_per_error = cfg.max_hints_per_error.clamp(1, 5);
        cfg
    }

    pub fn resolved_global_dir(&self) -> PathBuf {
        if !self.global_dir.trim().is_empty() {
            return PathBuf::from(self.global_dir.trim());
        }
        zhuye_home_dir().join("procedures")
    }
}
