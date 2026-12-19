//! `docs-lookup` 插件配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DocsLookupConfig {
    /// 是否允许联网获取最新文档。
    pub allow_network: bool,
    /// 可选 Context7 API Key（留空则走免 Key 公共源：MDN / crates.io / npm / PyPI / GitHub llms.txt）。
    pub context7_api_key: String,
    /// 本地文档缓存 TTL（分钟）。
    pub cache_ttl_minutes: u64,
    /// HTTP 超时秒数。
    pub timeout_secs: u64,
    /// 可选缓存目录。
    pub cache_dir: String,
}

impl Default for DocsLookupConfig {
    fn default() -> Self {
        Self {
            allow_network: true,
            context7_api_key: String::new(),
            cache_ttl_minutes: 120,
            timeout_secs: 15,
            cache_dir: String::new(),
        }
    }
}

impl DocsLookupConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.timeout_secs = cfg.timeout_secs.clamp(3, 45);
        cfg.cache_ttl_minutes = cfg.cache_ttl_minutes.min(7 * 24 * 60);
        cfg
    }

    pub fn resolved_cache_dir(&self) -> PathBuf {
        if !self.cache_dir.trim().is_empty() {
            return PathBuf::from(self.cache_dir.trim());
        }
        zhuye_home_dir().join("docs-lookup").join("cache")
    }
}
