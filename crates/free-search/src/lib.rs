//! `zhuye_free_search` —— 免 Key 多引擎聚合网页搜索 MCP 插件。

pub mod config;
pub mod engines;

use std::path::Path;
use std::time::{Duration, SystemTime};

use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zhuye_plugin_mcp::{
    DEFAULT_MAX_HTTP_BODY_BYTES, append_body_chunk_bounded, atomic_write_bytes, err_text, ok_json,
    opt_bool, opt_str, opt_str_vec, opt_u64, readonly_tool, req_str,
};

use crate::config::FreeSearchConfig;
use crate::engines::{
    SearchHit, fuse_results_rrf, parse_bing_html, parse_duckduckgo_html, parse_hn_json,
    parse_stackoverflow_json, parse_wikipedia_opensearch,
};

const BROWSER_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "free_search",
                "免 API Key 聚合搜索（DuckDuckGo / Bing / HackerNews / StackOverflow / Wikipedia），自动去重并经 RRF 融合排序，支持本地缓存与故障回退。",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "搜索关键词" },
                        "engines": { "type": "array", "items": { "type": "string" }, "description": "可选指定子引擎列表" },
                        "lang": { "type": "string", "default": "en", "description": "en / zh" },
                        "max_results": { "type": "integer", "minimum": 1, "maximum": 30, "default": 10 },
                        "no_cache": { "type": "boolean", "default": false }
                    },
                    "required": ["query"]
                })
            ),
            readonly_tool(
                "free_search_news",
                "免 Key 检索近期技术讨论与新闻动态（HackerNews Algolia 按时间排序）。",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "max_results": { "type": "integer", "minimum": 1, "maximum": 20, "default": 10 }
                    },
                    "required": ["query"]
                })
            ),
            readonly_tool(
                "free_search_engines",
                "查看当前启用的免 Key 搜索引擎列表、缓存 TTL 与配置状态。",
                json!({ "type": "object", "properties": {} })
            )
        ]
    })
}

/// 分发异步 MCP 工具调用。
pub async fn dispatch_tool(name: &str, args: &Value, cfg: &FreeSearchConfig) -> Value {
    match name {
        "free_search" => {
            if !cfg.allow_network {
                return err_text("插件配置已关闭 allow_network");
            }
            let query = match req_str(args, "query") {
                Ok(q) => q,
                Err(e) => return err_text(e),
            };
            let req_engines = opt_str_vec(args, "engines");
            let active: Vec<String> = if req_engines.is_empty() {
                cfg.enabled_engines()
            } else {
                req_engines
                    .into_iter()
                    .map(|s| s.to_ascii_lowercase())
                    .collect()
            };
            let lang = opt_str(args, "lang").unwrap_or(&cfg.default_lang);
            let max_res = opt_u64(args, "max_results", 10).clamp(1, 30) as usize;
            let no_cache = opt_bool(args, "no_cache", false);

            let cache_path = cache_file(cfg, query, &active, lang);
            if !no_cache
                && cfg.cache_ttl_minutes > 0
                && let Some(cached) =
                    read_cache(&cache_path, Duration::from_secs(cfg.cache_ttl_minutes * 60))
            {
                return ok_json(&cached);
            }

            let res = run_meta_search(query, &active, lang, max_res, cfg).await;
            if res["result_count"].as_u64().unwrap_or(0) > 0
                && cfg.cache_ttl_minutes > 0
                && !no_cache
            {
                let _ = write_cache(&cache_path, &res);
            }
            ok_json(&res)
        }
        "free_search_news" => {
            if !cfg.allow_network {
                return err_text("插件配置已关闭 allow_network");
            }
            let query = match req_str(args, "query") {
                Ok(q) => q,
                Err(e) => return err_text(e),
            };
            let max_res = opt_u64(args, "max_results", 10).clamp(1, 20) as usize;
            let enc = encode_q(query);
            let url = format!(
                "https://hn.algolia.com/api/v1/search_by_date?tags=story&query={enc}&hitsPerPage={max_res}"
            );
            let client = build_client(cfg);
            match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => {
                    match read_body_bounded(r, DEFAULT_MAX_HTTP_BODY_BYTES, true).await {
                        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                            Ok(v) => {
                                let hits = parse_hn_json(&v, max_res);
                                ok_json(
                                    &json!({ "query": query, "count": hits.len(), "items": hits }),
                                )
                            }
                            Err(e) => err_text(format!("解析 HN 响应失败: {e}")),
                        },
                        Err(e) => err_text(format!("读取 HN 响应失败: {e}")),
                    }
                }
                Ok(r) => err_text(format!("HN 返回 HTTP {}", r.status())),
                Err(e) => err_text(format!("请求 HN 失败: {e}")),
            }
        }
        "free_search_engines" => ok_json(&json!({
            "allow_network": cfg.allow_network,
            "enabled_engines": cfg.enabled_engines(),
            "supported_engines": ["duckduckgo", "bing", "hackernews", "stackoverflow", "wikipedia"],
            "default_lang": cfg.default_lang,
            "cache_ttl_minutes": cfg.cache_ttl_minutes,
            "cache_dir": cfg.resolved_cache_dir().display().to_string(),
        })),
        other => err_text(format!("未知工具: {other}")),
    }
}

async fn run_meta_search(
    query: &str,
    engines: &[String],
    lang: &str,
    max_results: usize,
    cfg: &FreeSearchConfig,
) -> Value {
    let client = build_client(cfg);
    let enc = encode_q(query);
    let wiki_lang = if lang.eq_ignore_ascii_case("zh") {
        "zh"
    } else {
        "en"
    };

    let mut all_hits: Vec<SearchHit> = Vec::new();
    let mut engine_status = Vec::new();

    for eng in engines {
        let res = match eng.as_str() {
            "duckduckgo" | "ddg" => {
                let u = format!("https://html.duckduckgo.com/html/?q={enc}");
                fetch_and_parse_text(&client, &u, |body| parse_duckduckgo_html(body, max_results))
                    .await
            }
            "bing" => {
                let u = format!("https://www.bing.com/search?q={enc}&count={max_results}");
                fetch_and_parse_text(&client, &u, |body| parse_bing_html(body, max_results)).await
            }
            "hackernews" | "hn" => {
                let u = format!(
                    "https://hn.algolia.com/api/v1/search?tags=story&query={enc}&hitsPerPage={max_results}"
                );
                fetch_and_parse_json(&client, &u, |v| parse_hn_json(v, max_results)).await
            }
            "stackoverflow" | "so" => {
                let u = format!(
                    "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&site=stackoverflow&pagesize={max_results}&q={enc}"
                );
                fetch_and_parse_json(&client, &u, |v| parse_stackoverflow_json(v, max_results))
                    .await
            }
            "wikipedia" | "wiki" => {
                let u = format!(
                    "https://{wiki_lang}.wikipedia.org/w/api.php?action=opensearch&limit={max_results}&namespace=0&format=json&search={enc}"
                );
                fetch_and_parse_json(&client, &u, |v| parse_wikipedia_opensearch(v, max_results))
                    .await
            }
            other => Err(format!("未知引擎: {other}")),
        };
        match res {
            Ok(hits) => {
                engine_status.push(json!({ "engine": eng, "ok": true, "hits": hits.len() }));
                all_hits.extend(hits);
            }
            Err(e) => {
                engine_status.push(json!({ "engine": eng, "ok": false, "error": e }));
            }
        }
    }

    let fused = fuse_results_rrf(all_hits, max_results);
    json!({
        "query": query,
        "from_cache": false,
        "engines": engine_status,
        "result_count": fused.len(),
        "results": fused,
    })
}

const ALLOWED_SEARCH_HOSTS: &[&str] = &[
    "hn.algolia.com",
    "html.duckduckgo.com",
    "www.bing.com",
    "api.stackexchange.com",
    "en.wikipedia.org",
    "zh.wikipedia.org",
];

fn build_client(cfg: &FreeSearchConfig) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .timeout(Duration::from_secs(cfg.timeout_secs))
        .redirect(Policy::none())
        .build()
        .unwrap_or_default()
}

fn is_allowed_redirect_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|h| {
            let clean = h.trim_end_matches('.');
            ALLOWED_SEARCH_HOSTS
                .iter()
                .any(|allowed| clean.eq_ignore_ascii_case(allowed))
        })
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

async fn fetch_and_parse_text<F>(
    client: &reqwest::Client,
    url: &str,
    parse: F,
) -> Result<Vec<SearchHit>, String>
where
    F: FnOnce(&str) -> Vec<SearchHit>,
{
    let mut current = reqwest::Url::parse(url).map_err(|e| format!("无效搜索 URL: {e}"))?;
    let resp = {
        let mut hops = 0usize;
        loop {
            if !is_allowed_redirect_url(&current) {
                return Err(format!("安全限制：拒绝访问非白名单搜索地址 `{current}`"));
            }
            let r = client
                .get(current.clone())
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if r.status().is_redirection()
                && let Some(loc_raw) = r.headers().get(reqwest::header::LOCATION)
            {
                if hops >= 3 {
                    return Err("重定向次数超过上限（3）".to_string());
                }
                let loc = loc_raw
                    .to_str()
                    .map_err(|_| "重定向 Location 非法 UTF-8".to_string())?;
                current = current
                    .join(loc)
                    .map_err(|e| format!("无效重定向 Location `{loc}`: {e}"))?;
                hops += 1;
                continue;
            }
            break r;
        }
    };
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = read_body_bounded(resp, DEFAULT_MAX_HTTP_BODY_BYTES, false).await?;
    let body = String::from_utf8_lossy(&bytes);
    Ok(parse(&body))
}

async fn fetch_and_parse_json<F>(
    client: &reqwest::Client,
    url: &str,
    parse: F,
) -> Result<Vec<SearchHit>, String>
where
    F: FnOnce(&Value) -> Vec<SearchHit>,
{
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = read_body_bounded(resp, DEFAULT_MAX_HTTP_BODY_BYTES, true).await?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(parse(&v))
}

fn encode_q(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}

fn cache_file(
    cfg: &FreeSearchConfig,
    query: &str,
    engines: &[String],
    lang: &str,
) -> std::path::PathBuf {
    let mut h = Sha256::new();
    h.update(query.to_ascii_lowercase().as_bytes());
    h.update(b"|");
    h.update(engines.join(",").as_bytes());
    h.update(b"|");
    h.update(lang.as_bytes());
    cfg.resolved_cache_dir()
        .join(format!("{}.json", hex::encode(h.finalize())))
}

fn read_cache(path: &Path, ttl: Duration) -> Option<Value> {
    let mod_time = std::fs::metadata(path).ok()?.modified().ok()?;
    if SystemTime::now().duration_since(mod_time).ok()? > ttl {
        return None;
    }
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    if let Some(o) = v.as_object_mut() {
        o.insert("from_cache".into(), json!(true));
    }
    Some(v)
}

fn write_cache(path: &Path, payload: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    atomic_write_bytes(path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ddg_bing_hn_so_wiki_and_fuses_with_rrf() {
        let ddg = r#"<div class="result"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F">Rust Lang</a><a class="result__snippet">Fast &amp; reliable</a></div>"#;
        let d_hits = parse_duckduckgo_html(ddg, 5);
        assert_eq!(d_hits.len(), 1);
        assert_eq!(d_hits[0].url, "https://rust-lang.org/");
        assert_eq!(d_hits[0].snippet, "Fast & reliable");

        let bing = r#"<li class="b_algo"><h2><a href="https://rust-lang.org">The Rust Language</a></h2><p>Systems programming</p></li>"#;
        let b_hits = parse_bing_html(bing, 5);
        assert_eq!(b_hits.len(), 1);

        let hn = json!({ "hits": [{ "objectID": "123", "title": "Rust 1.100", "url": "https://example.com/r", "points": 99, "num_comments": 12 }] });
        assert_eq!(parse_hn_json(&hn, 5).len(), 1);

        let so = json!({ "items": [{ "title": "Borrow &amp; lifetime", "link": "https://stackoverflow.com/q/1", "score": 50, "is_answered": true }] });
        assert_eq!(
            parse_stackoverflow_json(&so, 5)[0].title,
            "Borrow & lifetime"
        );

        let wiki = json!([
            "rust",
            ["Rust (programming language)"],
            ["Systems lang"],
            ["https://en.wikipedia.org/wiki/Rust"]
        ]);
        assert_eq!(parse_wikipedia_opensearch(&wiki, 5).len(), 1);

        let mut all = d_hits;
        all.extend(b_hits);
        let fused = fuse_results_rrf(all, 5);
        assert_eq!(fused.len(), 1);
        assert_eq!(fused[0].engines.len(), 2);
    }

    #[test]
    fn redirect_allowlist_rejects_non_https_and_foreign_hosts() {
        assert!(is_allowed_redirect_url(
            &reqwest::Url::parse("https://html.duckduckgo.com/html/").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("http://html.duckduckgo.com/html/").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("http://127.0.0.1:8080/").unwrap()
        ));
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("https://evil.example/").unwrap()
        ));
    }
}
