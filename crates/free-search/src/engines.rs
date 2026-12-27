//! 多引擎免 Key 搜索解析器（DuckDuckGo HTML、Bing HTML、HackerNews Algolia、StackOverflow、Wikipedia）与 RRF 融合排序。

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

static DDG_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a[^>]+class="[^"]*result__a[^"]*"[^>]+href="([^"]+)"[^>]*>(.*?)</a>"#)
        .expect("ddg link regex")
});
static DDG_SNIP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)class="[^"]*result__snippet[^"]*"[^>]*>(.*?)</(?:a|div)>"#)
        .expect("ddg snip regex")
});
static BING_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<li[^>]+class="[^"]*\bb_algo\b[^"]*"[^>]*>(.*?)</li>"#)
        .expect("bing block regex")
});
static BING_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<h2[^>]*>\s*<a[^>]+href="([^"]+)"[^>]*>(.*?)</a>"#).expect("bing link regex")
});
static BING_SNIP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<p[^>]*>(.*?)</p>"#).expect("bing snip regex"));
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").expect("tag regex"));

/// 单引擎原始命中。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engine: String,
    pub rank: usize,
}

/// 经 RRF（Reciprocal Rank Fusion）去重融合后的统一结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FusedHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engines: Vec<String>,
    pub rrf_score: f64,
}

/// 解析 DuckDuckGo HTML 结果页（自动解包 `//duckduckgo.com/l/?uddg=...` 重定向链接）。
pub fn parse_duckduckgo_html(html: &str, max_results: usize) -> Vec<SearchHit> {
    let snips: Vec<String> = DDG_SNIP_RE
        .captures_iter(html)
        .map(|c| clean_text(&c[1]))
        .collect();
    let mut hits = Vec::new();
    for (idx, cap) in DDG_LINK_RE.captures_iter(html).enumerate() {
        if hits.len() >= max_results {
            break;
        }
        let raw_href = decode_entities(cap[1].trim());
        let url = unwrap_ddg_url(&raw_href);
        if !url.starts_with("http://") && !url.starts_with("https://") {
            continue;
        }
        let title = clean_text(&cap[2]);
        if title.is_empty() {
            continue;
        }
        let snippet = snips.get(idx).cloned().unwrap_or_default();
        hits.push(SearchHit {
            title,
            url,
            snippet,
            engine: "duckduckgo".to_string(),
            rank: hits.len() + 1,
        });
    }
    hits
}

/// 解包 DuckDuckGo 跳转链接中的 `uddg` 目标 URL。
pub fn unwrap_ddg_url(raw: &str) -> String {
    let candidate = if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_string()
    };
    if let Ok(parsed) = Url::parse(&candidate)
        && parsed
            .host_str()
            .is_some_and(|h| h.ends_with("duckduckgo.com"))
    {
        for (k, v) in parsed.query_pairs() {
            if k == "uddg" && (v.starts_with("http://") || v.starts_with("https://")) {
                return v.into_owned();
            }
        }
    }
    candidate
}

/// 解析 Bing HTML 结果页。
pub fn parse_bing_html(html: &str, max_results: usize) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    for block in BING_BLOCK_RE.captures_iter(html) {
        if hits.len() >= max_results {
            break;
        }
        let inner = &block[1];
        let Some(link_cap) = BING_LINK_RE.captures(inner) else {
            continue;
        };
        let url = decode_entities(link_cap[1].trim());
        if !url.starts_with("http://") && !url.starts_with("https://") {
            continue;
        }
        let title = clean_text(&link_cap[2]);
        if title.is_empty() {
            continue;
        }
        let snippet = BING_SNIP_RE
            .captures(inner)
            .map(|c| clean_text(&c[1]))
            .unwrap_or_default();
        hits.push(SearchHit {
            title,
            url,
            snippet,
            engine: "bing".to_string(),
            rank: hits.len() + 1,
        });
    }
    hits
}

/// 解析 HackerNews Algolia JSON 搜索响应。
pub fn parse_hn_json(v: &Value, max_results: usize) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    let Some(arr) = v.get("hits").and_then(Value::as_array) else {
        return hits;
    };
    for item in arr {
        if hits.len() >= max_results {
            break;
        }
        let title = item
            .get("title")
            .or_else(|| item.get("story_title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let object_id = item.get("objectID").and_then(Value::as_str).unwrap_or("");
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || format!("https://news.ycombinator.com/item?id={object_id}"),
                str::to_string,
            );
        if title.is_empty() {
            continue;
        }
        let pts = item.get("points").and_then(Value::as_u64).unwrap_or(0);
        let comments = item
            .get("num_comments")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let created = item.get("created_at").and_then(Value::as_str).unwrap_or("");
        hits.push(SearchHit {
            title: title.to_string(),
            url,
            snippet: format!("HN: {pts} pts · {comments} comments · {created}"),
            engine: "hackernews".to_string(),
            rank: hits.len() + 1,
        });
    }
    hits
}

/// 解析 StackOverflow API 搜索响应。
pub fn parse_stackoverflow_json(v: &Value, max_results: usize) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    let Some(arr) = v.get("items").and_then(Value::as_array) else {
        return hits;
    };
    for item in arr {
        if hits.len() >= max_results {
            break;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(decode_entities)
            .unwrap_or_default();
        let url = item
            .get("link")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if title.is_empty() || url.is_empty() {
            continue;
        }
        let score = item.get("score").and_then(Value::as_i64).unwrap_or(0);
        let answered = item
            .get("is_answered")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        hits.push(SearchHit {
            title,
            url,
            snippet: format!("SO: score={score} · answered={answered}"),
            engine: "stackoverflow".to_string(),
            rank: hits.len() + 1,
        });
    }
    hits
}

/// 解析 Wikipedia OpenSearch 4 元组响应。
pub fn parse_wikipedia_opensearch(v: &Value, max_results: usize) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    let Some(arr) = v.as_array() else {
        return hits;
    };
    if arr.len() < 4 {
        return hits;
    }
    let titles = arr[1].as_array();
    let descs = arr[2].as_array();
    let urls = arr[3].as_array();
    let (Some(titles), Some(urls)) = (titles, urls) else {
        return hits;
    };
    for i in 0..titles.len().min(urls.len()).min(max_results) {
        let title = titles[i].as_str().unwrap_or("").trim();
        let url = urls[i].as_str().unwrap_or("").trim();
        if title.is_empty() || url.is_empty() {
            continue;
        }
        let desc = descs
            .and_then(|d| d.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        hits.push(SearchHit {
            title: title.to_string(),
            url: url.to_string(),
            snippet: desc.to_string(),
            engine: "wikipedia".to_string(),
            rank: hits.len() + 1,
        });
    }
    hits
}

/// 对多引擎结果执行 RRF（k=60）去重融合排序。
pub fn fuse_results_rrf(all_hits: Vec<SearchHit>, limit: usize) -> Vec<FusedHit> {
    let mut map: BTreeMap<String, FusedHit> = BTreeMap::new();
    let k = 60.0f64;
    for h in all_hits {
        let norm_url = normalize_url_key(&h.url);
        let contrib = 1.0 / (k + h.rank as f64);
        map.entry(norm_url)
            .and_modify(|e| {
                e.rrf_score += contrib;
                if !e.engines.contains(&h.engine) {
                    e.engines.push(h.engine.clone());
                }
                if e.snippet.len() < h.snippet.len() {
                    e.snippet = h.snippet.clone();
                }
            })
            .or_insert_with(|| FusedHit {
                title: h.title,
                url: h.url,
                snippet: h.snippet,
                engines: vec![h.engine],
                rrf_score: contrib,
            });
    }
    let mut fused: Vec<FusedHit> = map.into_values().collect();
    fused.sort_by(|a, b| {
        b.rrf_score
            .partial_cmp(&a.rrf_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for f in &mut fused {
        f.rrf_score = (f.rrf_score * 10000.0).round() / 10000.0;
    }
    fused.truncate(limit.clamp(1, 30));
    fused
}

fn normalize_url_key(raw: &str) -> String {
    if let Ok(mut u) = Url::parse(raw.trim()) {
        u.set_fragment(None);
        let s = u.to_string();
        s.trim_end_matches('/').to_ascii_lowercase()
    } else {
        raw.trim().trim_end_matches('/').to_ascii_lowercase()
    }
}

fn clean_text(raw: &str) -> String {
    decode_entities(&TAG_RE.replace_all(raw, ""))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}
