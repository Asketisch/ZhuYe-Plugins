//! `config-vault` 插件配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultConfig {
    /// 是否允许 `cfg_snapshot_restore` 写回真实配置（默认 false 安全门）。
    pub allow_restore: bool,
    /// 快照存储目录（默认 `$ZHUYE_HOME/config-vault/snapshots`）。
    pub snapshots_dir: String,
    /// 监控并备份的 `$ZHUYE_HOME` 根目录覆盖（测试用）。
    pub target_home: String,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            allow_restore: false,
            snapshots_dir: String::new(),
            target_home: String::new(),
        }
    }
}

impl VaultConfig {
    pub fn from_env() -> Self {
        load_plugin_config()
    }

    pub fn home_dir(&self) -> PathBuf {
        if !self.target_home.trim().is_empty() {
            return PathBuf::from(self.target_home.trim());
        }
        zhuye_home_dir()
    }

    pub fn resolved_snapshots_dir(&self) -> PathBuf {
        if !self.snapshots_dir.trim().is_empty() {
            return PathBuf::from(self.snapshots_dir.trim());
        }
        self.home_dir().join("config-vault").join("snapshots")
    }
}
