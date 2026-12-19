//! `security-guard` 配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SecurityConfig {
    /// PreToolUse 写入防护模式：`off` | `warn` | `block`。
    pub secret_guard_mode: String,
    /// 是否允许联网查询 OSV.dev 公开漏洞库（`https://api.osv.dev/v1/querybatch`）。
    pub enable_online_osv: bool,
    /// 高熵密钥启发式检测的最小香农熵阈值（bits/char）。
    pub entropy_threshold: f64,
    /// 扫描跳过的目录/路径段（逗号分隔）。
    pub ignore_paths_csv: String,
    /// OSV 查询地址（测试桩可覆写）。
    pub osv_api_url: String,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            secret_guard_mode: "warn".to_string(),
            enable_online_osv: true,
            entropy_threshold: 4.2,
            ignore_paths_csv: "target,node_modules,.git,dist,build,.venv,__pycache__".to_string(),
            osv_api_url: "https://api.osv.dev/v1/querybatch".to_string(),
        }
    }
}

impl SecurityConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        let mode = cfg.secret_guard_mode.trim().to_ascii_lowercase();
        cfg.secret_guard_mode = match mode.as_str() {
            "off" | "warn" | "block" => mode,
            _ => "warn".to_string(),
        };
        cfg.entropy_threshold = cfg.entropy_threshold.clamp(3.0, 6.0);
        if cfg.osv_api_url.trim().is_empty() {
            cfg.osv_api_url = "https://api.osv.dev/v1/querybatch".to_string();
        }
        cfg
    }

    pub fn ignore_dirs(&self) -> Vec<String> {
        self.ignore_paths_csv
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}
