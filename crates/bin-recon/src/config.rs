//! `bin-recon` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ReconConfig {
    /// 允许整文件哈希 / 熵扫描 / 内嵌签名扫描的最大体积（MiB）。
    pub max_file_mb: u64,
    /// 容器清单最多读取的条目数。
    pub max_entries: usize,
    /// 单个归档条目解出后的最大体积（MiB）。
    pub max_entry_mb: u64,
    /// 字符串提取的最短长度。
    pub strings_min_len: usize,
    /// `recon_extract` 的默认输出目录（相对工作区）。
    pub extract_dir: String,
    /// 是否允许桥接本机已有的反汇编工具（默认关）。
    pub allow_external_tools: bool,
    /// 外部工具单次调用超时（秒）。
    pub external_timeout_secs: u64,
}

impl Default for ReconConfig {
    fn default() -> Self {
        Self {
            max_file_mb: 512,
            max_entries: 20_000,
            max_entry_mb: 64,
            strings_min_len: 6,
            extract_dir: ".zhuye/recon/extract".to_string(),
            allow_external_tools: false,
            external_timeout_secs: 15,
        }
    }
}

impl ReconConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_file_mb = cfg.max_file_mb.clamp(1, 16_384);
        cfg.max_entries = cfg.max_entries.clamp(100, 500_000);
        cfg.max_entry_mb = cfg.max_entry_mb.clamp(1, 1024);
        cfg.strings_min_len = cfg.strings_min_len.clamp(4, 64);
        cfg.external_timeout_secs = cfg.external_timeout_secs.clamp(1, 120);
        cfg
    }
}
