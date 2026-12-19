//! 免 Key 结构化外部知识源查询（arXiv、Wikipedia、crates.io、npm、PyPI、GitHub）。

use serde_json::{Value, json};

use crate::config::WebResearchConfig;
use crate::extract::parse_feed_or_llms;
use crate::http::fetch_text_safe;

/// 统一结构化实体查询入口。
pub async fn lookup_entity(
    source: &str,
    query: &str,
    lang: &str,
    cfg: &WebResearchConfig,
    no_cache: bool,
) -> Result<Value, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("query 不能为空".to_string());
    }
    let enc = encode_component(q);
    match source.trim().to_ascii_lowercase().as_str() {
        "arxiv" => {
            let url = format!(
                "https://export.arxiv.org/api/query?search_query=all:{enc}&start=0&max_results=8"
            );
            let res = fetch_text_safe(&url, cfg, no_cache, Some("application/atom+xml")).await?;
            let feed = parse_feed_or_llms(&res.body, 8);
            Ok(json!({ "source": "arxiv", "from_cache": res.from_cache, "results": feed }))
        }
        "wikipedia" => {
            let l = if lang.trim().eq_ignore_ascii_case("zh") {
                "zh"
            } else {
                "en"
            };
            let title_path = encode_component(&q.replace(' ', "_"));
            let url = format!("https://{l}.wikipedia.org/api/rest_v1/page/summary/{title_path}");
            let res = fetch_text_safe(&url, cfg, no_cache, Some("application/json")).await?;
            let v: Value = serde_json::from_str(&res.body)
                .map_err(|e| format!("解析 Wikipedia JSON 失败: {e}"))?;
            Ok(json!({
                "source": "wikipedia",
                "lang": l,
                "from_cache": res.from_cache,
                "title": v.get("title"),
                "description": v.get("description"),
                "extract": v.get("extract"),
                "url": v.pointer("/content_urls/desktop/page"),
            }))
        }
        "crates" | "crates.io" => {
            let url = format!("https://crates.io/api/v1/crates/{enc}");
            let res = fetch_text_safe(&url, cfg, no_cache, Some("application/json")).await?;
            let v: Value = serde_json::from_str(&res.body)
                .map_err(|e| format!("解析 crates.io JSON 失败: {e}"))?;
            let c = v.get("crate").unwrap_or(&Value::Null);
            Ok(json!({
                "source": "crates.io",
                "from_cache": res.from_cache,
                "name": c.get("name"),
                "max_version": c.get("max_version"),
                "downloads": c.get("downloads"),
                "recent_downloads": c.get("recent_downloads"),
                "description": c.get("description"),
                "repository": c.get("repository"),
                "documentation": c.get("documentation"),
            }))
        }
        "npm" => {
            let url = format!("https://registry.npmjs.org/{q}");
            let res = fetch_text_safe(&url, cfg, no_cache, Some("application/json")).await?;
            let v: Value =
                serde_json::from_str(&res.body).map_err(|e| format!("解析 npm JSON 失败: {e}"))?;
            let latest = v
                .pointer("/dist-tags/latest")
                .and_then(Value::as_str)
                .unwrap_or("");
            Ok(json!({
                "source": "npm",
                "from_cache": res.from_cache,
                "name": v.get("name"),
                "latest": latest,
                "description": v.get("description"),
                "homepage": v.get("homepage"),
                "license": v.get("license"),
            }))
        }
        "pypi" => {
            let url = format!("https://pypi.org/pypi/{enc}/json");
            let res = fetch_text_safe(&url, cfg, no_cache, Some("application/json")).await?;
            let v: Value =
                serde_json::from_str(&res.body).map_err(|e| format!("解析 PyPI JSON 失败: {e}"))?;
            let info = v.get("info").unwrap_or(&Value::Null);
            Ok(json!({
                "source": "pypi",
                "from_cache": res.from_cache,
                "name": info.get("name"),
                "version": info.get("version"),
                "summary": info.get("summary"),
                "requires_python": info.get("requires_python"),
                "home_page": info.get("home_page"),
                "license": info.get("license"),
            }))
        }
        "github" => {
            let slug = q.trim_matches('/');
            if slug.split('/').count() != 2 {
                return Err("github 查询请传入 `owner/repo` 格式".to_string());
            }
            let url = format!("https://api.github.com/repos/{slug}");
            let res =
                fetch_text_safe(&url, cfg, no_cache, Some("application/vnd.github+json")).await?;
            let v: Value = serde_json::from_str(&res.body)
                .map_err(|e| format!("解析 GitHub JSON 失败: {e}"))?;
            Ok(json!({
                "source": "github",
                "from_cache": res.from_cache,
                "full_name": v.get("full_name"),
                "description": v.get("description"),
                "stars": v.get("stargazers_count"),
                "forks": v.get("forks_count"),
                "open_issues": v.get("open_issues_count"),
                "language": v.get("language"),
                "default_branch": v.get("default_branch"),
                "pushed_at": v.get("pushed_at"),
                "html_url": v.get("html_url"),
            }))
        }
        other => Err(format!(
            "不支持的数据源 `{other}`（可选：arxiv / wikipedia / crates / npm / pypi / github）"
        )),
    }
}

fn encode_component(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}
