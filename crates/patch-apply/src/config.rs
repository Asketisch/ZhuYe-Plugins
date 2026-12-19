//! `patch-apply` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PatchConfig {
    /// 是否允许 `patch_apply` 真正落盘写入文件（默认 true；`patch_preview` 永远只读）。
    pub allow_write: bool,
    /// 是否允许补丁删除文件（`+++ /dev/null`）。
    pub allow_delete: bool,
    /// 写入前是否创建 `.bak` 备份文件。
    pub create_backup: bool,
    /// 上下文模糊偏移搜索半径（行数）。
    pub fuzz_lines: usize,
}

impl Default for PatchConfig {
    fn default() -> Self {
        Self {
            allow_write: true,
            allow_delete: false,
            create_backup: true,
            fuzz_lines: 50,
        }
    }
}

impl PatchConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.fuzz_lines = cfg.fuzz_lines.min(500);
        cfg
    }
}
