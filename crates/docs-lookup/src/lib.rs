//! `zhuye_docs_lookup` —— 对标 Context7 的实时库/框架文档与代码样例拉取插件。

pub mod config;

use std::path::Path;
use std::time::{Duration, SystemTime};

use regex::Regex;
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::{Host, Url};
use zhuye_plugin_mcp::{
    DEFAULT_MAX_HTTP_BODY_BYTES, append_body_chunk_bounded, atomic_write_bytes, err_text,
    is_blocked_hostname, is_restricted_ip, ok_json, opt_str, opt_u64, readonly_tool, req_str,
};

use crate::config::DocsLookupConfig;

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "docs_resolve_library",
                "定位库或框架的权威文档来源（MDN、crates.io/docs.rs、npm、PyPI、GitHub/llms.txt 与可选 Context7 ID）。",
                json!({
                    "type": "object",
                    "properties": {
                        "library": { "type": "string", "description": "库名或包名（如 tokio / react / fastapi / grid）" },
                        "ecosystem": { "type": "string", "enum": ["auto", "rust", "npm", "python", "web", "github"], "default": "auto" }
                    },
                    "required": ["library"]
                })
            ),
            readonly_tool(
                "docs_fetch_library",
                "拉取指定库的最新 README / 文档摘要，并按 `topic` 关键词提取最相关的章节与代码块（避免过期 API 幻觉）。",
                json!({
                    "type": "object",
                    "properties": {
                        "library": { "type": "string", "description": "包名或 GitHub owner/repo" },
                        "ecosystem": { "type": "string", "enum": ["rust", "npm", "python", "github"], "default": "npm" },
                        "topic": { "type": "string", "default": "", "description": "可选聚焦关键词（如 routing / hooks / async）" },
                        "max_chars": { "type": "integer", "minimum": 500, "maximum": 30000, "default": 8000 }
                    },
                    "required": ["library"]
                })
            ),
            readonly_tool(
                "docs_search_mdn",
                "直接检索 MDN Web Docs 权威 Web API / HTML / CSS / JavaScript 文档。",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "locale": { "type": "string", "default": "en-US", "description": "en-US / zh-CN" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 15, "default": 6 }
                    },
                    "required": ["query"]
                })
            ),
            readonly_tool(
                "docs_fetch_llms_txt",
                "抓取任意文档站点的 `/llms.txt` 或 `/llms-full.txt` 并按 `topic` 抽取相关段落。",
                json!({
                    "type": "object",
                    "properties": {
                        "base_url": { "type": "string", "description": "文档站点根地址（如 https://docs.rs 或 https://tokio.rs）" },
                        "topic": { "type": "string", "default": "" },
                        "max_chars": { "type": "integer", "minimum": 500, "maximum": 30000, "default": 8000 }
                    },
                    "required": ["base_url"]
                })
            )
        ]
    })
}

/// 分发异步 MCP 工具调用。
pub async fn dispatch_tool(name: &str, args: &Value, cfg: &DocsLookupConfig) -> Value {
    if !cfg.allow_network {
        return err_text("插件配置已关闭 allow_network");
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_secs))
        .user_agent("ZhuYe-DocsLookup/0.1")
        .build()
        .unwrap_or_default();

    match name {
        "docs_resolve_library" => {
            let lib = match req_str(args, "library") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let eco = opt_str(args, "ecosystem")
                .unwrap_or("auto")
                .to_ascii_lowercase();
            let res = resolve_library(&client, lib, &eco, cfg).await;
            ok_json(&res)
        }
        "docs_fetch_library" => {
            let lib = match req_str(args, "library") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let eco = opt_str(args, "ecosystem")
                .unwrap_or("npm")
                .to_ascii_lowercase();
            let topic = opt_str(args, "topic").unwrap_or("");
            let max_chars = opt_u64(args, "max_chars", 8000).clamp(500, 30_000) as usize;
            match fetch_library_docs(&client, lib, &eco, topic, max_chars, cfg).await {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "docs_search_mdn" => {
            let q = match req_str(args, "query") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let locale = opt_str(args, "locale").unwrap_or("en-US");
            let lim = opt_u64(args, "limit", 6).clamp(1, 15) as usize;
            match search_mdn(&client, q, locale, lim, cfg).await {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "docs_fetch_llms_txt" => {
            let base = match req_str(args, "base_url") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let topic = opt_str(args, "topic").unwrap_or("");
            let max_chars = opt_u64(args, "max_chars", 8000).clamp(500, 30_000) as usize;
            let trimmed = base.trim_end_matches('/');
            if let Err(e) = validate_public_url(trimmed) {
                return err_text(e);
            }
            for suffix in ["/llms.txt", "/llms-full.txt"] {
                let url = format!("{trimmed}{suffix}");
                match cached_get_public_text(&url, cfg).await {
                    Ok(body) if body.len() >= 40 && !body.trim_start().starts_with("<!DOCTYPE") => {
                        let focused = focus_markdown_sections(&body, topic, max_chars);
                        return ok_json(&json!({
                            "url": url,
                            "topic": topic,
                            "content": focused,
                        }));
                    }
                    Err(e) if e.starts_with("SSRF 防护") || e.starts_with("仅允许") => {
                        return err_text(e);
                    }
                    _ => {}
                }
            }
            err_text(format!(
                "未在 `{trimmed}` 找到可用的 llms.txt / llms-full.txt"
            ))
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

async fn resolve_library(
    client: &reqwest::Client,
    lib: &str,
    eco: &str,
    cfg: &DocsLookupConfig,
) -> Value {
    let enc = encode_q(lib);
    let mut candidates = Vec::new();
    if !cfg.context7_api_key.trim().is_empty() {
        let u = format!("https://context7.com/api/v1/search?query={enc}");
        if let Ok(r) = client
            .get(&u)
            .bearer_auth(cfg.context7_api_key.trim())
            .send()
            .await
            && r.status().is_success()
            && let Ok(bytes) = read_body_bounded(r, DEFAULT_MAX_HTTP_BODY_BYTES, true).await
            && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
        {
            candidates.push(json!({ "source": "context7", "data": v }));
        }
    }
    if matches!(eco, "auto" | "rust") {
        let u = format!("https://crates.io/api/v1/crates/{enc}");
        if let Ok(txt) = cached_get_text(client, &u, cfg).await
            && let Ok(v) = serde_json::from_str::<Value>(&txt)
        {
            let c = &v["crate"];
            candidates.push(json!({
                "source": "crates.io",
                "name": c["name"],
                "version": c["max_version"],
                "docs_url": c["documentation"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("https://docs.rs/{lib}")),
                "repository": c["repository"],
            }));
        }
    }
    if matches!(eco, "auto" | "npm") {
        let u = format!("https://registry.npmjs.org/{lib}");
        if let Ok(txt) = cached_get_text(client, &u, cfg).await
            && let Ok(v) = serde_json::from_str::<Value>(&txt)
        {
            candidates.push(json!({
                "source": "npm",
                "name": v["name"],
                "version": v.pointer("/dist-tags/latest"),
                "homepage": v["homepage"],
            }));
        }
    }
    if matches!(eco, "auto" | "python") {
        let u = format!("https://pypi.org/pypi/{enc}/json");
        if let Ok(txt) = cached_get_text(client, &u, cfg).await
            && let Ok(v) = serde_json::from_str::<Value>(&txt)
        {
            candidates.push(json!({
                "source": "pypi",
                "name": v.pointer("/info/name"),
                "version": v.pointer("/info/version"),
                "docs_url": v.pointer("/info/home_page"),
            }));
        }
    }
    if matches!(eco, "auto" | "web")
        && let Ok(mdn) = search_mdn(client, lib, "en-US", 3, cfg).await
    {
        candidates.push(json!({ "source": "mdn", "hits": mdn["results"] }));
    }
    json!({ "library": lib, "ecosystem": eco, "count": candidates.len(), "candidates": candidates })
}

async fn fetch_library_docs(
    client: &reqwest::Client,
    lib: &str,
    eco: &str,
    topic: &str,
    max_chars: usize,
    cfg: &DocsLookupConfig,
) -> Result<Value, String> {
    let enc = encode_q(lib);
    match eco {
        "rust" | "crates" => {
            let meta_url = format!("https://crates.io/api/v1/crates/{enc}");
            let meta: Value = serde_json::from_str(&cached_get_text(client, &meta_url, cfg).await?)
                .map_err(|e| format!("解析 crates.io JSON 失败: {e}"))?;
            let version = meta
                .pointer("/crate/max_version")
                .and_then(Value::as_str)
                .unwrap_or("latest");
            let readme_url = format!("https://crates.io/api/v1/crates/{enc}/{version}/readme");
            let raw = cached_get_text(client, &readme_url, cfg)
                .await
                .unwrap_or_default();
            let text = strip_html_quick(&raw);
            Ok(json!({
                "ecosystem": "rust",
                "library": lib,
                "version": version,
                "docs_rs": format!("https://docs.rs/{lib}/{version}"),
                "topic": topic,
                "content": focus_markdown_sections(&text, topic, max_chars),
            }))
        }
        "npm" => {
            let url = format!("https://registry.npmjs.org/{lib}");
            let v: Value = serde_json::from_str(&cached_get_text(client, &url, cfg).await?)
                .map_err(|e| format!("解析 npm JSON 失败: {e}"))?;
            let version = v
                .pointer("/dist-tags/latest")
                .and_then(Value::as_str)
                .unwrap_or("");
            let readme = v.get("readme").and_then(Value::as_str).unwrap_or("");
            Ok(json!({
                "ecosystem": "npm",
                "library": lib,
                "version": version,
                "homepage": v.get("homepage"),
                "topic": topic,
                "content": focus_markdown_sections(readme, topic, max_chars),
            }))
        }
        "python" | "pypi" => {
            let url = format!("https://pypi.org/pypi/{enc}/json");
            let v: Value = serde_json::from_str(&cached_get_text(client, &url, cfg).await?)
                .map_err(|e| format!("解析 PyPI JSON 失败: {e}"))?;
            let desc = v
                .pointer("/info/description")
                .and_then(Value::as_str)
                .unwrap_or("");
            Ok(json!({
                "ecosystem": "python",
                "library": lib,
                "version": v.pointer("/info/version"),
                "topic": topic,
                "content": focus_markdown_sections(desc, topic, max_chars),
            }))
        }
        "github" => {
            let slug = lib.trim_matches('/');
            for branch in ["main", "master"] {
                let raw_url =
                    format!("https://raw.githubusercontent.com/{slug}/{branch}/README.md");
                if let Ok(md) = cached_get_text(client, &raw_url, cfg).await
                    && !md.is_empty()
                {
                    return Ok(json!({
                        "ecosystem": "github",
                        "library": slug,
                        "source_url": raw_url,
                        "topic": topic,
                        "content": focus_markdown_sections(&md, topic, max_chars),
                    }));
                }
            }
            Err(format!("未能从 GitHub 仓库 `{slug}` 拉取 README.md"))
        }
        other => Err(format!("不支持的生态 `{other}`")),
    }
}

async fn search_mdn(
    client: &reqwest::Client,
    query: &str,
    locale: &str,
    limit: usize,
    cfg: &DocsLookupConfig,
) -> Result<Value, String> {
    let enc = encode_q(query);
    let url =
        format!("https://developer.mozilla.org/api/v1/search?q={enc}&locale={locale}&size={limit}");
    let txt = cached_get_text(client, &url, cfg).await?;
    let v: Value = serde_json::from_str(&txt).map_err(|e| format!("解析 MDN 响应失败: {e}"))?;
    let results: Vec<Value> = v
        .get("documents")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(limit)
                .map(|d| {
                    let path = d.get("mdn_url").and_then(Value::as_str).unwrap_or("");
                    json!({
                        "title": d.get("title"),
                        "summary": d.get("summary"),
                        "url": format!("https://developer.mozilla.org{path}"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({ "query": query, "locale": locale, "count": results.len(), "results": results }))
}

/// 按 `topic` 关键词抽取最相关的 Markdown 章节并限制总字符数。
pub fn focus_markdown_sections(md: &str, topic: &str, max_chars: usize) -> String {
    let t = topic.trim().to_ascii_lowercase();
    if t.is_empty() {
        return md.chars().take(max_chars).collect();
    }
    let sections: Vec<&str> = md.split("\n## ").collect();
    let mut matched: Vec<String> = Vec::new();
    for (i, sec) in sections.iter().enumerate() {
        if sec.to_ascii_lowercase().contains(&t) {
            if i > 0 {
                matched.push(format!("## {sec}"));
            } else {
                matched.push((*sec).to_string());
            }
        }
    }
    let combined = if matched.is_empty() {
        md.to_string()
    } else {
        matched.join("\n\n")
    };
    combined.chars().take(max_chars).collect()
}

fn strip_html_quick(raw: &str) -> String {
    if !raw.contains('<') {
        return raw.to_string();
    }
    let re = Regex::new(r"(?s)<[^>]+>").expect("tag regex");
    re.replace_all(raw, " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
}

/// 校验用户输入的文档站点 URL，阻止非 http/https 协议与内网/回环/元数据地址。
pub fn validate_public_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("无效 URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!(
            "仅允许 http/https 文档地址，拒绝 `{}`",
            parsed.scheme()
        ));
    }
    match parsed.host() {
        Some(Host::Domain(d)) => {
            // 剥离 FQDN 尾点，防止 `localhost.` 绕过黑名单检查。
            if is_blocked_hostname(d.trim_end_matches('.')) {
                return Err(format!("SSRF 防护：拒绝访问受限主机 `{d}`"));
            }
        }
        Some(Host::Ipv4(v4)) if is_restricted_ip(std::net::IpAddr::V4(v4)) => {
            return Err(format!("SSRF 防护：拒绝内网/回环 IP `{v4}`"));
        }
        Some(Host::Ipv6(v6)) if is_restricted_ip(std::net::IpAddr::V6(v6)) => {
            return Err(format!("SSRF 防护：拒绝内网/回环 IP `{v6}`"));
        }
        None => return Err("URL 缺少主机名".to_string()),
        _ => {}
    }
    Ok(parsed)
}

async fn read_body_bounded(
    mut resp: reqwest::Response,
    max_bytes: usize,
    reject_overflow: bool,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取响应流失败: {e}"))?
    {
        if append_body_chunk_bounded(&mut buf, &chunk, max_bytes, reject_overflow)? {
            break;
        }
    }
    Ok(buf)
}

async fn cached_get_public_text(url_str: &str, cfg: &DocsLookupConfig) -> Result<String, String> {
    let cpath = cache_path(cfg, url_str);
    if cfg.cache_ttl_minutes > 0
        && let Some(hit) = read_cache(&cpath, Duration::from_secs(cfg.cache_ttl_minutes * 60))
    {
        return Ok(hit);
    }
    let mut current = validate_public_url(url_str)?;
    for _hop in 0..=3 {
        let mut builder = reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.timeout_secs))
            .user_agent("ZhuYe-DocsLookup/0.1")
            .redirect(Policy::none());
        let domain_opt = match current.host() {
            Some(Host::Domain(d)) => Some(d.to_string()),
            _ => None,
        };
        if let Some(domain) = domain_opt.as_deref() {
            let clean_domain = domain.trim_end_matches('.');
            let port = current.port_or_known_default().unwrap_or(443);
            let addrs: Vec<_> = tokio::net::lookup_host((clean_domain, port))
                .await
                .map_err(|e| format!("DNS 解析失败: {e}"))?
                .collect();
            if addrs.is_empty() {
                return Err(format!("SSRF 防护：DNS 未返回 `{domain}` 的任何地址"));
            }
            for sa in &addrs {
                if is_restricted_ip(sa.ip()) {
                    return Err(format!("SSRF 防护：域名解析至私网/保留地址 {}", sa.ip()));
                }
            }
            builder = builder.resolve_to_addrs(domain, &addrs);
        }
        let client = builder.build().map_err(|e| e.to_string())?;
        let resp = client
            .get(current.clone())
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_redirection() {
            let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                return Err(format!("重定向响应缺少 Location: {current}"));
            };
            let next = current
                .join(loc)
                .map_err(|e| format!("无效重定向地址: {e}"))?;
            current = validate_public_url(next.as_str())?;
            continue;
        }
        if !resp.status().is_success() {
            return Err(format!("HTTP {} for {current}", resp.status()));
        }
        let bytes = read_body_bounded(resp, DEFAULT_MAX_HTTP_BODY_BYTES, false).await?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if cfg.cache_ttl_minutes > 0 {
            let _ = atomic_write_bytes(&cpath, text.as_bytes());
        }
        return Ok(text);
    }
    Err(format!("超过最大重定向次数 (3): {url_str}"))
}

async fn cached_get_text(
    client: &reqwest::Client,
    url: &str,
    cfg: &DocsLookupConfig,
) -> Result<String, String> {
    let cpath = cache_path(cfg, url);
    if cfg.cache_ttl_minutes > 0
        && let Some(hit) = read_cache(&cpath, Duration::from_secs(cfg.cache_ttl_minutes * 60))
    {
        return Ok(hit);
    }
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} for {url}", resp.status()));
    }
    let bytes = read_body_bounded(resp, DEFAULT_MAX_HTTP_BODY_BYTES, false).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if cfg.cache_ttl_minutes > 0 {
        let _ = atomic_write_bytes(&cpath, text.as_bytes());
    }
    Ok(text)
}

fn cache_path(cfg: &DocsLookupConfig, url: &str) -> std::path::PathBuf {
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    cfg.resolved_cache_dir()
        .join(format!("{}.txt", hex::encode(h.finalize())))
}

fn read_cache(path: &Path, ttl: Duration) -> Option<String> {
    let mt = std::fs::metadata(path).ok()?.modified().ok()?;
    if SystemTime::now().duration_since(mt).ok()? > ttl {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn encode_q(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_markdown_sections_extracts_matching_heading_blocks() {
        let md = "# Intro\nOverview\n## Install\ncargo add foo\n## Async Routing\nUse router.get()\n## FAQ\nNone";
        let out = focus_markdown_sections(md, "routing", 1000);
        assert!(out.contains("Async Routing"));
        assert!(out.contains("router.get()"));
        assert!(!out.contains("cargo add foo"));
    }

    #[test]
    fn validate_public_url_blocks_ssrf_targets() {
        assert!(validate_public_url("https://docs.rs").is_ok());
        assert!(validate_public_url("http://127.0.0.1:8080").is_err());
        assert!(validate_public_url("http://localhost/llms.txt").is_err());
        assert!(validate_public_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_public_url("file:///etc/passwd").is_err());
        assert!(validate_public_url("http://[::1]/").is_err());
    }
}
