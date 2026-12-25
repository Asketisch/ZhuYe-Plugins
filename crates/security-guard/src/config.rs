//! `security-guard` 配置模型。

use std::net::{IpAddr, SocketAddr};

use reqwest::Url;
use serde::Deserialize;
use zhuye_plugin_mcp::{is_blocked_hostname, is_restricted_ip, load_plugin_config};

pub const DEFAULT_OSV_API_URL: &str = "https://api.osv.dev/v1/querybatch";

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
    /// OSV 查询地址（覆写官方地址需开启 `allow_custom_osv_url = true`）。
    pub osv_api_url: String,
    /// 是否允许使用自定义 OSV 服务端点（防误配或恶意配置将依赖清单 POST 至任意地址）。
    pub allow_custom_osv_url: bool,
    /// 是否允许自定义 OSV 端点访问回环/私网地址或使用明文 HTTP（仅限内网镜像/测试桩）。
    pub allow_private_networks: bool,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            secret_guard_mode: "warn".to_string(),
            enable_online_osv: true,
            entropy_threshold: 4.2,
            ignore_paths_csv: "target,node_modules,.git,dist,build,.venv,__pycache__".to_string(),
            osv_api_url: DEFAULT_OSV_API_URL.to_string(),
            allow_custom_osv_url: false,
            allow_private_networks: false,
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
            cfg.osv_api_url = DEFAULT_OSV_API_URL.to_string();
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

    /// 校验 OSV 端点并返回待钉定的解析地址列表。
    pub async fn validate_osv_url(&self) -> Result<(Url, Vec<SocketAddr>), String> {
        let raw = self.osv_api_url.trim();
        let is_official = raw == DEFAULT_OSV_API_URL;
        if !is_official && !self.allow_custom_osv_url {
            return Err(format!(
                "安全限制：检测到非官方 OSV 地址 `{raw}`，已阻止外发依赖清单；如需自定义端点请在配置中开启 allow_custom_osv_url = true"
            ));
        }
        let parsed = Url::parse(raw).map_err(|e| format!("无效 OSV URL `{raw}`: {e}"))?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("安全限制：禁止在 OSV URL 中内嵌用户名或密码".to_string());
        }
        match parsed.scheme() {
            "https" => {}
            "http" if self.allow_custom_osv_url && self.allow_private_networks => {}
            other => {
                return Err(format!(
                    "安全限制：OSV 查询地址仅允许 https（当前为 `{other}`）"
                ));
            }
        }
        let host = parsed
            .host_str()
            .ok_or_else(|| "OSV URL 缺少主机名".to_string())?;
        if !is_official && self.allow_private_networks {
            return Ok((parsed, Vec::new()));
        }
        let clean_host = host.trim_end_matches('.');
        if is_blocked_hostname(clean_host) {
            return Err(format!("安全策略拦截了内网/本地 OSV 主机 `{host}`"));
        }
        if let Ok(ip) = clean_host.trim_matches(['[', ']']).parse::<IpAddr>() {
            if is_restricted_ip(ip) {
                return Err(format!("安全策略拦截了私有/回环 OSV IP `{ip}`"));
            }
            return Ok((parsed, Vec::new()));
        }
        let port = parsed.port_or_known_default().unwrap_or(443);
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((clean_host, port))
            .await
            .map_err(|e| format!("DNS 解析 `{host}` 失败: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("主机 `{host}` 未解析到任何可用 IP"));
        }
        for addr in &addrs {
            if is_restricted_ip(addr.ip()) {
                return Err(format!(
                    "安全策略拦截了解析到内网/回环 IP `{}` 的 OSV 主机 `{host}`",
                    addr.ip()
                ));
            }
        }
        Ok((parsed, addrs))
    }
}
