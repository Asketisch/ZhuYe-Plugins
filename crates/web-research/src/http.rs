//! SSRF 防护（字面量拦截 + DNS 全量校验 + `resolve_to_addrs` 钉定 + 手动逐跳重定向）与本地 TTL 磁盘缓存。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use futures_util_noop::read_body_bounded;
use reqwest::header::LOCATION;
use reqwest::redirect::Policy;
use sha2::{Digest, Sha256};
use url::{Host, Url};
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::WebResearchConfig;

const MAX_REDIRECTS: usize = 5;
const BROWSER_UA: &str =
    "ZhuYe-WebResearch/0.1 (compatible; +https://github.com/Asketisch/ZhuYe-Plugins)";

mod futures_util_noop {
    pub async fn read_body_bounded(
        mut resp: reqwest::Response,
        max_bytes: usize,
    ) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取响应流失败: {e}"))?
        {
            if buf.len() + chunk.len() > max_bytes {
                let remain = max_bytes.saturating_sub(buf.len());
                buf.extend_from_slice(&chunk[..remain]);
                break;
            }
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }
}

/// 抓取结果（含状态码、最终 URL、内容类型与是否命中缓存）。
#[derive(Debug, Clone)]
pub struct FetchedBody {
    pub final_url: String,
    pub status: u16,
    pub content_type: String,
    pub body: String,
    pub from_cache: bool,
}

/// 执行带 SSRF 防护、DNS 钉定与可选本地 TTL 缓存的 GET 请求。
pub async fn fetch_text_safe(
    raw_url: &str,
    cfg: &WebResearchConfig,
    no_cache: bool,
    accept: Option<&str>,
) -> Result<FetchedBody, String> {
    if !cfg.allow_network {
        return Err(
            "插件配置已关闭 allow_network，仅可使用离线 PDF 检查与 web_guidance 工具".to_string(),
        );
    }
    let initial = Url::parse(raw_url.trim()).map_err(|e| format!("无效 URL `{raw_url}`: {e}"))?;
    if !matches!(initial.scheme(), "http" | "https") {
        return Err(format!(
            "仅允许 http/https 协议，拒绝 `{}`",
            initial.scheme()
        ));
    }

    let cache_path = cache_file_path(cfg, initial.as_str(), accept);
    if !no_cache
        && cfg.cache_ttl_minutes > 0
        && let Some(cached) =
            read_cache(&cache_path, Duration::from_secs(cfg.cache_ttl_minutes * 60))
    {
        return Ok(cached);
    }

    let mut current = initial;
    for _hop in 0..=MAX_REDIRECTS {
        let client = build_pinned_client(&current, cfg).await?;
        let mut req = client.get(current.clone()).header("User-Agent", BROWSER_UA);
        if let Some(a) = accept {
            req = req.header("Accept", a);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("请求 {} 失败: {e}", current.as_str()))?;
        let status = resp.status();
        if status.is_redirection() {
            let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                return Err(format!("重定向响应 ({status}) 缺少 Location 头"));
            };
            current = current
                .join(loc)
                .map_err(|e| format!("解析重定向地址 `{loc}` 失败: {e}"))?;
            if !matches!(current.scheme(), "http" | "https") {
                return Err(format!(
                    "拒绝重定向至非 http/https 协议: {}",
                    current.scheme()
                ));
            }
            continue;
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = read_body_bounded(resp, cfg.max_response_bytes()).await?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        let fetched = FetchedBody {
            final_url: current.to_string(),
            status: status.as_u16(),
            content_type: ct,
            body,
            from_cache: false,
        };
        if status.is_success() && cfg.cache_ttl_minutes > 0 && !no_cache {
            let _ = write_cache(&cache_path, &fetched);
        }
        return Ok(fetched);
    }
    Err(format!("超出最大重定向次数（{MAX_REDIRECTS}）"))
}

async fn build_pinned_client(
    url: &Url,
    cfg: &WebResearchConfig,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_secs))
        .redirect(Policy::none());

    if !cfg.allow_private_urls {
        let port = url.port_or_known_default().unwrap_or(80);
        match url.host() {
            Some(Host::Domain(domain)) => {
                if is_blocked_hostname(domain) {
                    return Err(format!("SSRF 防护：拒绝访问受限主机 `{domain}`"));
                }
                let addrs: Vec<SocketAddr> = tokio::net::lookup_host((domain, port))
                    .await
                    .map_err(|e| format!("DNS 解析 `{domain}` 失败: {e}"))?
                    .collect();
                if addrs.is_empty() {
                    return Err(format!("SSRF 防护：DNS 未返回 `{domain}` 的任何地址"));
                }
                for sa in &addrs {
                    if is_blocked_ip(sa.ip()) {
                        return Err(format!(
                            "SSRF 防护：域名 `{domain}` 解析到内网/保留地址 {}",
                            sa.ip()
                        ));
                    }
                }
                builder = builder.resolve_to_addrs(domain, &addrs);
            }
            Some(Host::Ipv4(v4)) => {
                if is_blocked_ip(IpAddr::V4(v4)) {
                    return Err(format!("SSRF 防护：拒绝访问内网/保留 IP `{v4}`"));
                }
            }
            Some(Host::Ipv6(v6)) => {
                if is_blocked_ip(IpAddr::V6(v6)) {
                    return Err(format!("SSRF 防护：拒绝访问内网/保留 IP `{v6}`"));
                }
            }
            None => return Err("URL 缺少有效主机名".to_string()),
        }
    }

    builder
        .build()
        .map_err(|e| format!("构建 HTTP 客户端失败: {e}"))
}

/// 拦截 localhost 与常见内部本地域名。
pub fn is_blocked_hostname(host: &str) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h == "metadata.google.internal"
}

/// 拦截回环、私网、链路本地、CGNAT、组播与保留 IP。
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => is_blocked_v6(v6),
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_unspecified()
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        || o[0] >= 240
}

fn is_blocked_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_blocked_v4(v4);
    }
    let seg = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg[0] & 0xfe00) == 0xfc00
        || (seg[0] & 0xffc0) == 0xfe80
}

fn cache_file_path(cfg: &WebResearchConfig, url: &str, accept: Option<&str>) -> PathBuf {
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    h.update(b"|");
    h.update(accept.unwrap_or("").as_bytes());
    let key = hex::encode(h.finalize());
    cfg.resolved_cache_dir().join(format!("{key}.json"))
}

fn read_cache(path: &Path, ttl: Duration) -> Option<FetchedBody> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    if SystemTime::now().duration_since(modified).ok()? > ttl {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some(FetchedBody {
        final_url: v.get("final_url")?.as_str()?.to_string(),
        status: v.get("status")?.as_u64()? as u16,
        content_type: v.get("content_type")?.as_str().unwrap_or("").to_string(),
        body: v.get("body")?.as_str()?.to_string(),
        from_cache: true,
    })
}

fn write_cache(path: &Path, fetched: &FetchedBody) -> Result<(), String> {
    let payload = serde_json::json!({
        "final_url": fetched.final_url,
        "status": fetched.status,
        "content_type": fetched.content_type,
        "body": fetched.body,
    });
    let bytes = serde_json::to_vec(&payload).map_err(|e| format!("序列化缓存失败: {e}"))?;
    atomic_write_bytes(path, &bytes)
}
