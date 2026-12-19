//! `task-board` 配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardConfig {
    /// 看板目录（相对仓库根，默认 `.zhuye/board`）。
    pub board_dir: String,
    /// `in_progress` 列 WIP 并发上限提醒阈值。
    pub wip_limit: usize,
    /// 是否允许写入看板文件。
    pub allow_writes: bool,
}

impl Default for BoardConfig {
    fn default() -> Self {
        Self {
            board_dir: ".zhuye/board".to_string(),
            wip_limit: 5,
            allow_writes: true,
        }
    }
}

impl BoardConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        if cfg.board_dir.trim().is_empty() {
            cfg.board_dir = ".zhuye/board".to_string();
        }
        cfg.wip_limit = cfg.wip_limit.clamp(1, 50);
        cfg
    }
}
