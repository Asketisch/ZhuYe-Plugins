//! `code-graph` 插件配置。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeGraphConfig {
    /// 排除目录 Glob（逗号分隔）。
    pub exclude_globs: String,
    /// 单次索引最大源文件数。
    pub max_files: usize,
    /// 可选自定义索引根目录（默认 `$ZHUYE_HOME/code-graph`）。
    pub db_dir: String,
}

impl Default for CodeGraphConfig {
    fn default() -> Self {
        Self {
            exclude_globs:
                "target/**,node_modules/**,.git/**,dist/**,build/**,.venv/**,__pycache__/**"
                    .to_string(),
            max_files: 3000,
            db_dir: String::new(),
        }
    }
}

impl CodeGraphConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_files = cfg.max_files.clamp(50, 20_000);
        cfg
    }

    pub fn exclude_patterns(&self) -> Vec<String> {
        self.exclude_globs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// 为每个仓库生成隔离且稳定的 SQLite 图库路径。
    pub fn db_path_for_repo(&self, repo: &Path) -> PathBuf {
        let canon = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
        let mut h = Sha256::new();
        h.update(canon.to_string_lossy().as_bytes());
        let short = &hex::encode(h.finalize())[..12];
        let base = if !self.db_dir.trim().is_empty() {
            PathBuf::from(self.db_dir.trim())
        } else {
            zhuye_home_dir().join("code-graph")
        };
        base.join(format!("{short}.db"))
    }
}
