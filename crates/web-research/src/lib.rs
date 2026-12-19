//! `zhuye_web_research` —— 免 Key 多源网络研究与离线现代 Web 标准指南 MCP 插件。

pub mod config;
pub mod extract;
pub mod guidance;
pub mod http;
pub mod lookup;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, ok_json, opt_bool, opt_str, opt_u64, readonly_tool, req_str, resolve_path,
};

use crate::config::WebResearchConfig;
use crate::extract::{
    extract_youtube_id, html_to_clean_markdown, inspect_pdf_bytes, parse_feed_or_llms,
    parse_timedtext_xml, parse_youtube_caption_tracks,
};
use crate::guidance::{get_guide, search_guides};
use crate::http::fetch_text_safe;
use crate::lookup::lookup_entity;

/// 返回插件暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "research_fetch_clean",
                "抓取网页并剔除 nav/footer/script/aside 噪音后输出整洁 Markdown（含 SSRF 防护、DNS 钉定与本地 TTL 缓存）。",
                json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" },
                        "focus_keyword": { "type": "string", "description": "可选：仅保留包含该关键词的段落" },
                        "no_cache": { "type": "boolean", "default": false }
                    },
                    "required": ["url"]
                })
            ),
            readonly_tool(
                "research_feed",
                "解析 RSS 2.0、Atom、XML Sitemap 或站点 `llms.txt` 为结构化条目列表。",
                json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" },
                        "max_items": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 },
                        "no_cache": { "type": "boolean", "default": false }
                    },
                    "required": ["url"]
                })
            ),
            readonly_tool(
                "research_youtube_transcript",
                "免 yt-dlp 尝试提取 YouTube 视频字幕轨（timedtext XML）与基础元信息。",
                json!({
                    "type": "object",
                    "properties": {
                        "url_or_id": { "type": "string" },
                        "lang": { "type": "string", "default": "en", "description": "首选字幕语言（如 en / zh-Hans / zh）" }
                    },
                    "required": ["url_or_id"]
                })
            ),
            readonly_tool(
                "research_lookup_entity",
                "免 API Key 查询结构化公开知识源：arxiv / wikipedia / crates / npm / pypi / github。",
                json!({
                    "type": "object",
                    "properties": {
                        "source": { "type": "string", "enum": ["arxiv", "wikipedia", "crates", "npm", "pypi", "github"] },
                        "query": { "type": "string" },
                        "lang": { "type": "string", "default": "en" },
                        "no_cache": { "type": "boolean", "default": false }
                    },
                    "required": ["source", "query"]
                })
            ),
            readonly_tool(
                "research_pdf_inspect",
                "纯 Rust 离线检查本地 PDF 元数据、页数估计并按关键词检索 FlateDecode 文本流。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "search": { "type": "string", "description": "可选检索关键词" }
                    },
                    "required": ["path"]
                })
            ),
            readonly_tool(
                "web_guidance_search",
                "离线检索现代 Web 平台最佳实践指南（Container Queries、:has()、Subgrid、Popover、Dialog、View Transitions、INP、CSP 等）。",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "default": "" },
                        "category": { "type": "string", "description": "可选分类：css-layout / css-visual / ui-components / ui-motion / forms / performance / javascript / accessibility / security" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 20, "default": 8 }
                    }
                })
            ),
            readonly_tool(
                "web_guidance_get",
                "按 ID 读取单条现代 Web 平台指南详情、反模式提醒与可直接复用的代码片段。",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" }
                    },
                    "required": ["id"]
                })
            )
        ]
    })
}

/// 分发异步 MCP 工具调用。
pub async fn dispatch_tool(name: &str, args: &Value, cfg: &WebResearchConfig) -> Value {
    match name {
        "research_fetch_clean" => {
            let url = match req_str(args, "url") {
                Ok(u) => u,
                Err(e) => return err_text(e),
            };
            let focus = opt_str(args, "focus_keyword");
            let no_cache = opt_bool(args, "no_cache", false);
            match fetch_text_safe(url, cfg, no_cache, Some("text/html,text/plain;q=0.9")).await {
                Ok(resp) => {
                    let (title, md) = if resp.content_type.contains("html")
                        || resp.body.trim_start().starts_with('<')
                    {
                        html_to_clean_markdown(&resp.body, focus)
                    } else {
                        (String::new(), resp.body)
                    };
                    ok_json(&json!({
                        "url": resp.final_url,
                        "status": resp.status,
                        "from_cache": resp.from_cache,
                        "title": title,
                        "markdown": md,
                    }))
                }
                Err(e) => err_text(e),
            }
        }
        "research_feed" => {
            let url = match req_str(args, "url") {
                Ok(u) => u,
                Err(e) => return err_text(e),
            };
            let max_items = opt_u64(args, "max_items", 20).clamp(1, 100) as usize;
            let no_cache = opt_bool(args, "no_cache", false);
            match fetch_text_safe(url, cfg, no_cache, None).await {
                Ok(resp) => {
                    let mut parsed = parse_feed_or_llms(&resp.body, max_items);
                    if let Some(obj) = parsed.as_object_mut() {
                        obj.insert("url".to_string(), json!(resp.final_url));
                        obj.insert("from_cache".to_string(), json!(resp.from_cache));
                    }
                    ok_json(&parsed)
                }
                Err(e) => err_text(e),
            }
        }
        "research_youtube_transcript" => {
            let raw = match req_str(args, "url_or_id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let pref_lang = opt_str(args, "lang").unwrap_or("en");
            let Some(vid) = extract_youtube_id(raw) else {
                return err_text(format!("无法从 `{raw}` 提取有效的 11 位 YouTube 视频 ID"));
            };
            let watch_url = format!("https://www.youtube.com/watch?v={vid}");
            let html_resp = match fetch_text_safe(&watch_url, cfg, false, Some("text/html")).await {
                Ok(r) => r,
                Err(e) => return err_text(e),
            };
            let (title, _) = html_to_clean_markdown(&html_resp.body, None);
            let tracks = parse_youtube_caption_tracks(&html_resp.body);
            if tracks.is_empty() {
                return ok_json(&json!({
                    "video_id": vid,
                    "title": title,
                    "available": false,
                    "reason": "未在页面中发现公开字幕轨（可能视频关闭字幕或被区域/验证策略限制）",
                }));
            }
            let chosen = tracks
                .iter()
                .find(|t| {
                    t.get("languageCode")
                        .and_then(Value::as_str)
                        .is_some_and(|l| l.starts_with(pref_lang))
                })
                .or_else(|| tracks.first())
                .unwrap();
            let Some(base_url) = chosen.get("baseUrl").and_then(Value::as_str) else {
                return err_text("字幕轨缺少 baseUrl");
            };
            let cap_resp = match fetch_text_safe(base_url, cfg, false, None).await {
                Ok(r) => r,
                Err(e) => return err_text(e),
            };
            let transcript = parse_timedtext_xml(&cap_resp.body);
            ok_json(&json!({
                "video_id": vid,
                "title": title,
                "available": true,
                "language": chosen.get("languageCode"),
                "available_languages": tracks.iter().filter_map(|t| t.get("languageCode")).collect::<Vec<_>>(),
                "transcript": transcript,
            }))
        }
        "research_lookup_entity" => {
            let source = match req_str(args, "source") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let query = match req_str(args, "query") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let lang = opt_str(args, "lang").unwrap_or("en");
            let no_cache = opt_bool(args, "no_cache", false);
            match lookup_entity(source, query, lang, cfg, no_cache).await {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "research_pdf_inspect" => {
            let raw_path = match req_str(args, "path") {
                Ok(p) => p,
                Err(e) => return err_text(e),
            };
            let path = match resolve_path(raw_path, false) {
                Ok(p) => p,
                Err(e) => return err_text(e),
            };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => return err_text(format!("读取 PDF {} 失败: {e}", path.display())),
            };
            match inspect_pdf_bytes(&bytes, opt_str(args, "search")) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "web_guidance_search" => {
            let q = opt_str(args, "query").unwrap_or("");
            let cat = opt_str(args, "category");
            let lim = opt_u64(args, "limit", 8) as usize;
            let matches = search_guides(q, cat, lim);
            ok_json(&json!({ "query": q, "count": matches.len(), "guides": matches }))
        }
        "web_guidance_get" => {
            let id = match req_str(args, "id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match get_guide(id) {
                Some(g) => match serde_json::to_value(g) {
                    Ok(v) => ok_json(&v),
                    Err(e) => err_text(format!("序列化指南失败: {e}")),
                },
                None => err_text(format!("未找到指南 ID `{id}`")),
            }
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn ssrf_blocks_private_and_loopback_ips() {
        assert!(http::is_blocked_ip("127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(http::is_blocked_ip(
            "169.254.169.254".parse::<IpAddr>().unwrap()
        ));
        assert!(http::is_blocked_ip("10.0.0.5".parse::<IpAddr>().unwrap()));
        assert!(http::is_blocked_ip("::1".parse::<IpAddr>().unwrap()));
        assert!(!http::is_blocked_ip(
            "93.184.216.34".parse::<IpAddr>().unwrap()
        ));
        assert!(http::is_blocked_hostname("metadata.google.internal"));
        assert!(http::is_blocked_hostname("localhost"));
    }

    #[test]
    fn html_feed_youtube_pdf_and_guidance_parsers_work() {
        let html = "<html><head><title>Demo &amp; Guide</title></head><body><nav>menu</nav><main><h1>Hello</h1><p>Keep <a href=\"https://example.com\">this link</a></p></main><footer>bye</footer></body></html>";
        let (title, md) = html_to_clean_markdown(html, None);
        assert_eq!(title, "Demo & Guide");
        assert!(md.contains("# Hello"));
        assert!(md.contains("[this link](https://example.com)"));
        assert!(!md.contains("menu"));
        assert!(!md.contains("bye"));

        let rss = "<rss><channel><item><title>Release &amp; Notes</title><link>https://x.dev/r</link><pubDate>2026-12-01</pubDate></item></channel></rss>";
        let feed = parse_feed_or_llms(rss, 10);
        assert_eq!(feed["format"], json!("rss"));
        assert_eq!(feed["items"][0]["title"], json!("Release & Notes"));

        assert_eq!(
            extract_youtube_id("https://youtu.be/dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".to_string())
        );
        let xml =
            r#"<transcript><text start="65.2" dur="2.1">Hello &amp; world</text></transcript>"#;
        assert_eq!(parse_timedtext_xml(xml), "[01:05] Hello & world");

        let pdf = b"%PDF-1.4\n1 0 obj << /Type /Pages /Count 2 >> endobj\n2 0 obj << /Title (My Paper) >> endobj\nstream\nBT (Hello Rust PDF) Tj ET\nendstream\n";
        let info = inspect_pdf_bytes(pdf, Some("Rust")).unwrap();
        assert_eq!(info["estimated_pages"], json!(2));
        assert_eq!(info["metadata"]["title"], json!("My Paper"));
        assert_eq!(info["search_matches"].as_array().unwrap().len(), 1);

        let guides = search_guides("dialog modal backdrop", None, 5);
        assert!(!guides.is_empty());
        assert_eq!(guides[0].id, "ui-dialog-element");
        assert!(get_guide("css-container-queries").is_some());
    }

    #[tokio::test]
    async fn fetch_clean_uses_cache_and_respects_ssrf_guard() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/article"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/html")
                    .set_body_string("<html><title>T</title><body><nav>skip</nav><h1>Main</h1><p>Body</p></body></html>"),
            )
            .mount(&server)
            .await;

        let dir = TempDir::new().unwrap();
        let strict_cfg = WebResearchConfig {
            allow_private_urls: false,
            cache_dir: dir.path().display().to_string(),
            ..WebResearchConfig::default()
        };
        let blocked = fetch_text_safe(
            &format!("{}/article", server.uri()),
            &strict_cfg,
            false,
            None,
        )
        .await;
        assert!(blocked.is_err());

        let test_cfg = WebResearchConfig {
            allow_private_urls: true,
            cache_dir: dir.path().display().to_string(),
            ..WebResearchConfig::default()
        };
        let first = fetch_text_safe(&format!("{}/article", server.uri()), &test_cfg, false, None)
            .await
            .unwrap();
        assert!(!first.from_cache);
        let second = fetch_text_safe(&format!("{}/article", server.uri()), &test_cfg, false, None)
            .await
            .unwrap();
        assert!(second.from_cache);
    }
}
