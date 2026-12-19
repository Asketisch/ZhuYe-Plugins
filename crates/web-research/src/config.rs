//! `web-research` 插件配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

/// 插件配置（对应 `plugin.toml` `[user_config]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WebResearchConfig {
    /// 是否允许发起联网抓取请求（关闭后仍可使用离线 PDF 检查与 `web_guidance_*`）。
    pub allow_network: bool,
    /// 本地磁盘缓存 TTL（分钟，0 表示禁用缓存）。
    pub cache_ttl_minutes: u64,
    /// 单次 HTTP 请求超时秒数。
    pub timeout_secs: u64,
    /// 单次响应体字节上限（MiB）。
    pub max_response_mb: usize,
    /// 是否允许访问内网/回环地址（默认 false，强制 SSRF 防护与 DNS 钉定）。
    pub allow_private_urls: bool,
    /// 可选缓存目录覆盖。
    pub cache_dir: String,
}

impl Default for WebResearchConfig {
    fn default() -> Self {
        Self {
            allow_network: true,
            cache_ttl_minutes: 60,
            timeout_secs: 20,
            max_response_mb: 5,
            allow_private_urls: false,
            cache_dir: String::new(),
        }
    }
}

impl WebResearchConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.timeout_secs = cfg.timeout_secs.clamp(3, 60);
        cfg.max_response_mb = cfg.max_response_mb.clamp(1, 20);
        cfg.cache_ttl_minutes = cfg.cache_ttl_minutes.min(24 * 60);
        cfg
    }

    pub fn max_response_bytes(&self) -> usize {
        self.max_response_mb.saturating_mul(1024 * 1024)
    }

    pub fn resolved_cache_dir(&self) -> PathBuf {
        if !self.cache_dir.trim().is_empty() {
            return PathBuf::from(self.cache_dir.trim());
        }
        zhuye_home_dir().join("web-research").join("cache")
    }
}
