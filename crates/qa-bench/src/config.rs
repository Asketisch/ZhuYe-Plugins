//! `qa-bench` 插件配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct QaConfig {
    /// 是否允许向本机回环或私网地址发起 HTTP 并发压测（防 SSRF）。
    pub allow_private_networks: bool,
    /// 单次压测最大并发数上限。
    pub max_concurrency: usize,
    /// 单次压测总请求数上限。
    pub max_requests: usize,
    /// 单请求超时时间（毫秒）。
    pub timeout_ms: u64,
}

impl Default for QaConfig {
    fn default() -> Self {
        Self {
            allow_private_networks: false,
            max_concurrency: 16,
            max_requests: 200,
            timeout_ms: 15_000,
        }
    }
}

impl QaConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_concurrency = cfg.max_concurrency.clamp(1, 128);
        cfg.max_requests = cfg.max_requests.clamp(1, 5000);
        cfg.timeout_ms = cfg.timeout_ms.clamp(500, 120_000);
        cfg
    }
}
