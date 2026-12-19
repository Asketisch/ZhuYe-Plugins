//! `api-client` 插件配置与 SSRF 安全边界。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use serde::Deserialize;
use url::Url;
use zhuye_plugin_mcp::{load_plugin_config, zhuye_home_dir};

/// 运行期合并后的 `api-client` 配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ApiConfig {
    /// 是否允许请求回环/私网地址（本地调试 localhost 需开启）。
    pub allow_private_networks: bool,
    /// 单次 HTTP 请求超时（秒）。
    pub timeout_secs: u64,
    /// 响应体最大读取 KiB 数。
    pub max_body_kb: usize,
    /// 是否在回显与环境变量展示中自动脱敏授权头与敏感键值。
    pub redact_auth_headers: bool,
    /// 默认 User-Agent 请求头。
    pub default_user_agent: String,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            allow_private_networks: false,
            timeout_secs: 30,
            max_body_kb: 256,
            redact_auth_headers: true,
            default_user_agent: "ZhuYe-ApiClient/0.1".to_string(),
        }
    }
}

impl ApiConfig {
    /// 从 `ZHUYE_PLUGIN_CONFIG_JSON` 加载并钳制边界值。
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.timeout_secs = cfg.timeout_secs.clamp(1, 300);
        cfg.max_body_kb = cfg.max_body_kb.clamp(8, 4096);
        if cfg.default_user_agent.trim().is_empty() {
            cfg.default_user_agent = "ZhuYe-ApiClient/0.1".to_string();
        }
        cfg
    }

    /// 返回环境档案保存文件路径。
    pub fn env_store_path() -> PathBuf {
        zhuye_home_dir().join("api-client").join("envs.json")
    }
}

/// 校验请求 URL 协议并按 `allow_private_networks` 阻断回环/私网/元数据 SSRF。
pub async fn validate_target_url(raw: &str, allow_private_networks: bool) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("无效 URL `{raw}`: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "不支持的 URL 协议 `{other}`（仅允许 http / https）"
            ));
        }
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("安全限制：禁止在 URL 中直接内嵌明文账号密码；请改用 auth 参数".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL 缺少主机名".to_string())?;
    if allow_private_networks {
        return Ok(parsed);
    }
    if host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return Err(format!(
            "安全策略拦截了内网/本地地址 `{host}`；如需调试本地接口请在 [plugins.config.api-client] 开启 allow_private_networks = true"
        ));
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_restricted_ip(ip) {
            return Err(format!(
                "安全策略拦截了私有/回环 IP `{ip}`；如需调试请在插件配置开启 allow_private_networks = true"
            ));
        }
        return Ok(parsed);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("DNS 解析 `{host}` 失败: {e}"))?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if is_restricted_ip(addr.ip()) {
            return Err(format!(
                "安全策略拦截了解析到私有/回环 IP `{}` 的域名 `{host}`",
                addr.ip()
            ));
        }
    }
    if !saw_any {
        return Err(format!("主机 `{host}` 未解析到任何可用 IP"));
    }
    Ok(parsed)
}

fn is_restricted_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_restricted_v4(v4),
        IpAddr::V6(v6) => is_restricted_v6(v6),
    }
}

fn is_restricted_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

fn is_restricted_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_restricted_v4(v4);
    }
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg0 & 0xfe00) == 0xfc00
        || (seg0 & 0xffc0) == 0xfe80
}
