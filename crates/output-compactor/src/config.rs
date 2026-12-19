//! `output-compactor` 插件配置解析。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{expand_user_path, load_plugin_config, zhuye_home_dir};

/// Hook 运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactMode {
    /// 默认：压缩高冗余工具输出并经 `rewrite_tool_output` 回写给模型，原始输出入库 FTS5。
    Compact,
    /// 仅观察统计与归档，不改写工具输出。
    Observe,
    /// 关闭 Hook。
    Off,
}

impl CompactMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "observe" | "dry_run" | "dry-run" => Self::Observe,
            "off" | "disabled" => Self::Off,
            _ => Self::Compact,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Observe => "observe",
            Self::Off => "off",
        }
    }
}

/// 插件配置（对应 `plugin.toml` `[user_config]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CompactorConfig {
    /// 模式：`compact` / `observe` / `off`。
    pub mode: String,
    /// 触发压缩的最小原始字节数。
    pub min_compress_bytes: usize,
    /// 压缩后目标最大行数预算。
    pub max_output_lines: usize,
    /// 是否将压缩前的原始完整输出归档进 SQLite FTS5 沙箱。
    pub archive_raw_to_fts: bool,
    /// 归档保留天数。
    pub retention_days: u64,
    /// 通用截断时是否优先保留 error/warn/panic/failed 锚点行。
    pub preserve_errors: bool,
    /// 可选自定义 SQLite FTS5 索引库路径。
    pub db_path: String,
}

impl Default for CompactorConfig {
    fn default() -> Self {
        Self {
            mode: "compact".to_string(),
            min_compress_bytes: 1200,
            max_output_lines: 120,
            archive_raw_to_fts: true,
            retention_days: 14,
            preserve_errors: true,
            db_path: String::new(),
        }
    }
}

impl CompactorConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.min_compress_bytes = cfg.min_compress_bytes.clamp(128, 1024 * 1024);
        cfg.max_output_lines = cfg.max_output_lines.clamp(20, 2000);
        cfg.retention_days = cfg.retention_days.clamp(1, 365);
        cfg
    }

    pub fn compact_mode(&self) -> CompactMode {
        CompactMode::parse(&self.mode)
    }

    /// 解析有效 SQLite FTS5 索引数据库路径。
    pub fn resolved_db_path(&self) -> PathBuf {
        if !self.db_path.trim().is_empty() {
            return expand_user_path(&self.db_path);
        }
        zhuye_home_dir().join("output-compactor").join("index.db")
    }
}
