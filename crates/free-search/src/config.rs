//! `free-search` 配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FreeSearchConfig {
    /// 是否允许联网查询。
    pub allow_network: bool,
    /// 默认启用的搜索引擎列表（逗号分隔）：`duckduckgo,bing,hackernews,stackoverflow,wikipedia`。
    pub engines: String,
    /// 默认语言（`en` 或 `zh`）。
    pub default_lang: String,
    /// 本地搜索结果缓存 TTL（分钟，0 禁用）。
    pub cache_ttl_minutes: u64,
    /// 单引擎超时秒数。
    pub timeout_secs: u64,
    /// 可选自定义缓存目录。
    pub cache_dir: String,
}

impl Default for FreeSearchConfig {
    fn default() -> Self {
        Self {
            allow_network: true,
            engines: "duckduckgo,bing,hackernews,stackoverflow,wikipedia".to_string(),
            default_lang: "en".to_string(),
            cache_ttl_minutes: 30,
            timeout_secs: 12,
            cache_dir: String::new(),
        }
    }
}

impl FreeSearchConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.timeout_secs = cfg.timeout_secs.clamp(3, 30);
        cfg.cache_ttl_minutes = cfg.cache_ttl_minutes.min(24 * 60);
        cfg
    }

    pub fn enabled_engines(&self) -> Vec<String> {
        self.engines
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn resolved_cache_dir(&self) -> PathBuf {
        if !self.cache_dir.trim().is_empty() {
            return PathBuf::from(self.cache_dir.trim());
        }
        zhuye_home_dir().join("free-search").join("cache")
    }
}
