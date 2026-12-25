//! `forge-ops` 插件配置模型。

use std::net::{IpAddr, SocketAddr};

use serde::Deserialize;
use url::Url;
use zhuye_plugin_mcp::{is_blocked_hostname, is_restricted_ip, load_plugin_config};

pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
pub const DEFAULT_GITLAB_API_BASE: &str = "https://gitlab.com/api/v4";

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ForgeConfig {
    /// GitHub PAT；独立运行时留空会回退读取 `GITHUB_TOKEN` / `GH_TOKEN`（ZhuYe 宿主托管 MCP 默认清理环境变量）。
    pub github_token: String,
    /// GitLab Private Token；独立运行时留空会回退读取 `GITLAB_TOKEN`（ZhuYe 宿主托管 MCP 默认清理环境变量）。
    pub gitlab_token: String,
    /// GitHub REST API 基地址（自定义地址需开启 `allow_custom_api_base = true`）。
    pub github_api_base: String,
    /// GitLab REST API v4 基地址（自定义地址需开启 `allow_custom_api_base = true`）。
    pub gitlab_api_base: String,
    /// 是否允许覆写官方 API 基地址（防误配或恶意配置导致 PAT 外送）。
    pub allow_custom_api_base: bool,
    /// 是否允许自定义 API 基地址使用回环/私网地址或明文 HTTP（仅限内网自建/本地测试桩）。
    pub allow_private_networks: bool,
    /// 请求超时（毫秒）。
    pub timeout_ms: u64,
}

impl Default for ForgeConfig {
    fn default() -> Self {
        Self {
            github_token: String::new(),
            gitlab_token: String::new(),
            github_api_base: DEFAULT_GITHUB_API_BASE.to_string(),
            gitlab_api_base: DEFAULT_GITLAB_API_BASE.to_string(),
            allow_custom_api_base: false,
            allow_private_networks: false,
            timeout_ms: 20_000,
        }
    }
}

impl ForgeConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.timeout_ms = cfg.timeout_ms.clamp(1000, 120_000);
        if cfg.github_api_base.trim().is_empty() {
            cfg.github_api_base = DEFAULT_GITHUB_API_BASE.to_string();
        }
        if cfg.gitlab_api_base.trim().is_empty() {
            cfg.gitlab_api_base = DEFAULT_GITLAB_API_BASE.to_string();
        }
        cfg
    }

    pub fn effective_github_token(&self) -> Option<String> {
        let trimmed = self.github_token.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        std::env::var("GITHUB_TOKEN")
            .ok()
            .or_else(|| std::env::var("GH_TOKEN").ok())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn effective_gitlab_token(&self) -> Option<String> {
        let trimmed = self.gitlab_token.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        std::env::var("GITLAB_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty())
    }

    /// 校验并解析 API 基址，返回规范化基址与可选 DNS 钉定地址列表。
    pub async fn validate_api_base(
        &self,
        provider: &str,
    ) -> Result<(String, Vec<SocketAddr>), String> {
        let (raw, official) = if provider == "gitlab" {
            (self.gitlab_api_base.trim(), DEFAULT_GITLAB_API_BASE)
        } else {
            (self.github_api_base.trim(), DEFAULT_GITHUB_API_BASE)
        };
        let normalized = raw.trim_end_matches('/');
        if normalized == official {
            let parsed = Url::parse(official).map_err(|e| format!("无效默认 API 基址: {e}"))?;
            return resolve_public_addrs(&parsed, false)
                .await
                .map(|addrs| (official.to_string(), addrs));
        }
        if !self.allow_custom_api_base {
            return Err(format!(
                "安全限制：检测到非官方 {provider} API 基址 `{normalized}`，已阻止发送凭据；如需自建实例请在 [plugins.config.forge-ops] 显式开启 allow_custom_api_base = true"
            ));
        }
        let parsed = Url::parse(normalized)
            .map_err(|e| format!("无效 {provider} API 基址 `{normalized}`: {e}"))?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("安全限制：禁止在 API 基址 URL 中内嵌用户名或密码".to_string());
        }
        match parsed.scheme() {
            "https" => {}
            "http" if self.allow_private_networks => {}
            other => {
                return Err(format!(
                    "安全限制：自定义 {provider} API 基址仅允许 https（当前为 `{other}`），以防止访问令牌明文传输"
                ));
            }
        }
        let addrs = resolve_public_addrs(&parsed, self.allow_private_networks).await?;
        Ok((normalized.to_string(), addrs))
    }
}

async fn resolve_public_addrs(url: &Url, allow_private: bool) -> Result<Vec<SocketAddr>, String> {
    let host = url
        .host_str()
        .ok_or_else(|| "API 基址缺少主机名".to_string())?;
    if allow_private {
        return Ok(Vec::new());
    }
    let clean_host = host.trim_end_matches('.');
    if is_blocked_hostname(clean_host) {
        return Err(format!("安全策略拦截了内网/本地 API 基址 `{host}`"));
    }
    if let Ok(ip) = clean_host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_restricted_ip(ip) {
            return Err(format!("安全策略拦截了私有/回环 API 基址 IP `{ip}`"));
        }
        return Ok(Vec::new());
    }
    let port = url.port_or_known_default().unwrap_or(443);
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
                "安全策略拦截了解析到内网/回环 IP `{}` 的 API 基址 `{host}`",
                addr.ip()
            ));
        }
    }
    Ok(addrs)
}
