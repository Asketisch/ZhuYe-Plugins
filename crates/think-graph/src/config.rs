//! `think-graph` 配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{expand_user_path, load_plugin_config};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThinkGraphConfig {
    /// 推理会话持久化目录（默认 `$ZHUYE_HOME/think-graph`）。
    pub storage_dir: String,
    /// 单个会话最多保留的推理节点数。
    pub max_thoughts: usize,
    /// 是否允许写入或清空会话文件。
    pub allow_writes: bool,
}

impl Default for ThinkGraphConfig {
    fn default() -> Self {
        Self {
            storage_dir: "$ZHUYE_HOME/think-graph".to_string(),
            max_thoughts: 200,
            allow_writes: true,
        }
    }
}

impl ThinkGraphConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        if cfg.storage_dir.trim().is_empty() {
            cfg.storage_dir = "$ZHUYE_HOME/think-graph".to_string();
        }
        cfg.max_thoughts = cfg.max_thoughts.clamp(10, 2000);
        cfg
    }

    pub fn resolved_storage_dir(&self) -> PathBuf {
        expand_user_path(&self.storage_dir)
    }
}
