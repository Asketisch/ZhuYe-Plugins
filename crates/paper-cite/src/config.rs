//! `paper-cite` 配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CiteConfig {
    /// 是否允许调用 CrossRef 公共 API 解析 DOI。
    pub allow_network: bool,
    /// 可选自定义文献库 JSON 路径（默认 `$ZHUYE_HOME/paper-cite/library.json`）。
    pub library_path: String,
    /// 默认引用格式（`apa` / `ieee` / `mla` / `gbt7714` / `bibtex`）。
    pub default_style: String,
}

impl Default for CiteConfig {
    fn default() -> Self {
        Self {
            allow_network: true,
            library_path: String::new(),
            default_style: "apa".to_string(),
        }
    }
}

impl CiteConfig {
    pub fn from_env() -> Self {
        load_plugin_config()
    }

    pub fn resolved_library_path(&self) -> PathBuf {
        if !self.library_path.trim().is_empty() {
            return PathBuf::from(self.library_path.trim());
        }
        zhuye_home_dir().join("paper-cite").join("library.json")
    }
}
