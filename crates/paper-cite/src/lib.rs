//! `zhuye_paper_cite` —— Reading Inbox、BibTeX 校验与多格式引用管理 MCP 插件。

pub mod config;
pub mod library;

use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    append_body_chunk_bounded, err_text, mutating_tool, ok_json, ok_text, opt_bool, opt_str,
    opt_str_vec, opt_u64, readonly_tool, req_str,
};

use crate::config::CiteConfig;
use crate::library::{
    LibraryEntry, export_matrix_markdown, find_duplicate, format_citation, generate_cite_key,
    load_library, parse_and_validate_bibtex, save_library,
};

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "cite_add",
                "将论文/文章/URL/DOI 添加到 Reading Inbox 文献库（自动去重并生成 cite key）。",
                json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "authors": { "type": "array", "items": { "type": "string" } },
                        "year": { "type": "string", "default": "" },
                        "venue": { "type": "string", "default": "" },
                        "doi": { "type": "string", "default": "" },
                        "url": { "type": "string", "default": "" },
                        "entry_type": { "type": "string", "default": "article" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "notes": { "type": "string", "default": "" }
                    },
                    "required": ["title"]
                }),
                false
            ),
            readonly_tool(
                "cite_list",
                "按状态/标签/关键词过滤 Reading Inbox 文献列表。",
                json!({
                    "type": "object",
                    "properties": {
                        "status": { "type": "string", "description": "unread / reading / done / archived" },
                        "tag": { "type": "string" },
                        "query": { "type": "string" }
                    }
                })
            ),
            mutating_tool(
                "cite_update",
                "更新文献阅读状态、评分（1-5）、标签或追加阅读笔记。",
                json!({
                    "type": "object",
                    "properties": {
                        "key": { "type": "string" },
                        "status": { "type": "string", "enum": ["unread", "reading", "done", "archived"] },
                        "rating": { "type": "integer", "minimum": 0, "maximum": 5 },
                        "add_tags": { "type": "array", "items": { "type": "string" } },
                        "append_note": { "type": "string" }
                    },
                    "required": ["key"]
                }),
                false
            ),
            readonly_tool(
                "cite_format",
                "将单条或全部文献格式化为 APA / IEEE / MLA / GB/T 7714 / BibTeX 引用文本。",
                json!({
                    "type": "object",
                    "properties": {
                        "key": { "type": "string", "description": "可选：留空则格式化整库" },
                        "style": { "type": "string", "enum": ["apa", "ieee", "mla", "gbt7714", "bibtex"] }
                    }
                })
            ),
            mutating_tool(
                "cite_parse_bibtex",
                "解析并校验 BibTeX 内容（检测括弧平衡、重复 key、缺失 title/author/year），可选一键导入 Reading Inbox。",
                json!({
                    "type": "object",
                    "properties": {
                        "bibtex": { "type": "string" },
                        "import": { "type": "boolean", "default": false }
                    },
                    "required": ["bibtex"]
                }),
                false
            ),
            readonly_tool(
                "cite_lookup_doi",
                "免 Key 通过 CrossRef 公共 API 解析 DOI 元数据并生成标准 cite 条目预览。",
                json!({
                    "type": "object",
                    "properties": {
                        "doi": { "type": "string" }
                    },
                    "required": ["doi"]
                })
            ),
            readonly_tool(
                "cite_export_matrix",
                "将文献库导出为紧凑 Markdown 文献综述对比矩阵。",
                json!({
                    "type": "object",
                    "properties": {
                        "tag": { "type": "string" }
                    }
                })
            )
        ]
    })
}

/// 分发异步 MCP 工具调用。
pub async fn dispatch_tool(name: &str, args: &Value, cfg: &CiteConfig) -> Value {
    let lib_path = cfg.resolved_library_path();
    match name {
        "cite_add" => {
            let title = match req_str(args, "title") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let authors = opt_str_vec(args, "authors");
            let year = opt_str(args, "year").unwrap_or("").to_string();
            let venue = opt_str(args, "venue").unwrap_or("").to_string();
            let doi = opt_str(args, "doi").unwrap_or("").to_string();
            let url = opt_str(args, "url").unwrap_or("").to_string();
            let entry_type = opt_str(args, "entry_type").unwrap_or("article").to_string();
            let tags = opt_str_vec(args, "tags");
            let notes = opt_str(args, "notes").unwrap_or("").to_string();

            let mut items = load_library(&lib_path);
            if let Some(dup) = find_duplicate(&items, &doi, &url, title) {
                return ok_json(
                    &json!({ "duplicate": true, "existing_key": dup.key, "title": dup.title }),
                );
            }
            let base_key = generate_cite_key(&authors, &year, title);
            let mut key = base_key.clone();
            let mut suffix = 2usize;
            while items.iter().any(|e| e.key == key) {
                key = format!("{base_key}{suffix}");
                suffix += 1;
            }
            let entry = LibraryEntry {
                key: key.clone(),
                entry_type,
                title: title.to_string(),
                authors,
                year,
                venue,
                doi,
                url,
                status: "unread".to_string(),
                rating: 0,
                tags,
                notes,
                added_at: Utc::now().to_rfc3339(),
            };
            items.push(entry.clone());
            if let Err(e) = save_library(&lib_path, &items) {
                return err_text(e);
            }
            ok_json(&json!({ "added": true, "key": key, "entry": entry }))
        }
        "cite_list" => {
            let status_f = opt_str(args, "status").map(|s| s.to_ascii_lowercase());
            let tag_f = opt_str(args, "tag").map(|s| s.to_ascii_lowercase());
            let q_f = opt_str(args, "query").map(|s| s.to_ascii_lowercase());
            let items: Vec<_> = load_library(&lib_path)
                .into_iter()
                .filter(|e| {
                    status_f
                        .as_deref()
                        .is_none_or(|s| e.status.eq_ignore_ascii_case(s))
                })
                .filter(|e| {
                    tag_f
                        .as_deref()
                        .is_none_or(|t| e.tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
                })
                .filter(|e| {
                    q_f.as_deref().is_none_or(|q| {
                        e.title.to_ascii_lowercase().contains(q)
                            || e.notes.to_ascii_lowercase().contains(q)
                            || e.key.to_ascii_lowercase().contains(q)
                    })
                })
                .collect();
            ok_json(&json!({ "count": items.len(), "items": items }))
        }
        "cite_update" => {
            let key = match req_str(args, "key") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let mut items = load_library(&lib_path);
            let Some(item) = items.iter_mut().find(|e| e.key == key) else {
                return err_text(format!("未找到文献 key `{key}`"));
            };
            if let Some(st) = opt_str(args, "status") {
                item.status = st.to_ascii_lowercase();
            }
            if args.get("rating").is_some() {
                item.rating = opt_u64(args, "rating", item.rating as u64).min(5) as u8;
            }
            for tag in opt_str_vec(args, "add_tags") {
                if !item.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
                    item.tags.push(tag);
                }
            }
            if let Some(note) = opt_str(args, "append_note") {
                if !item.notes.is_empty() {
                    item.notes.push('\n');
                }
                item.notes.push_str(note);
            }
            let updated_clone = item.clone();
            if let Err(e) = save_library(&lib_path, &items) {
                return err_text(e);
            }
            match serde_json::to_value(updated_clone) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(format!("序列化失败: {e}")),
            }
        }
        "cite_format" => {
            let style = opt_str(args, "style").unwrap_or(&cfg.default_style);
            let key = opt_str(args, "key");
            let items = load_library(&lib_path);
            let selected: Vec<&LibraryEntry> = items
                .iter()
                .filter(|e| key.is_none_or(|k| e.key == k))
                .collect();
            if selected.is_empty() {
                return err_text("未找到匹配的文献条目");
            }
            let rendered: Vec<String> = selected
                .into_iter()
                .map(|e| format_citation(e, style))
                .collect();
            ok_text(rendered.join("\n\n"))
        }
        "cite_parse_bibtex" => {
            let raw = match req_str(args, "bibtex") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let parsed = parse_and_validate_bibtex(raw);
            let should_import = opt_bool(args, "import", false);
            if should_import
                && let Ok(new_entries) =
                    serde_json::from_value::<Vec<LibraryEntry>>(parsed["entries"].clone())
            {
                let mut items = load_library(&lib_path);
                let mut imported = 0usize;
                for e in new_entries {
                    if find_duplicate(&items, &e.doi, &e.url, &e.title).is_none()
                        && !items.iter().any(|x| x.key == e.key)
                    {
                        items.push(e);
                        imported += 1;
                    }
                }
                if let Err(e) = save_library(&lib_path, &items) {
                    return err_text(e);
                }
                let mut out = parsed;
                out["imported_count"] = json!(imported);
                return ok_json(&out);
            }
            ok_json(&parsed)
        }
        "cite_lookup_doi" => {
            if !cfg.allow_network {
                return err_text("插件配置已关闭 allow_network");
            }
            let doi = match req_str(args, "doi") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let clean_doi = doi
                .trim()
                .trim_start_matches("https://doi.org/")
                .trim_start_matches("http://doi.org/");
            let enc: String = url::form_urlencoded::byte_serialize(clean_doi.as_bytes()).collect();
            let api_url = format!("https://api.crossref.org/works/{enc}");
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .user_agent("ZhuYe-PaperCite/0.1")
                .build()
                .unwrap_or_default();
            let resp = match client.get(&api_url).send().await {
                Ok(r) => r,
                Err(e) => return err_text(format!("请求 CrossRef 失败: {e}")),
            };
            if !resp.status().is_success() {
                return err_text(format!("CrossRef 返回 HTTP {}", resp.status()));
            }
            let v: Value = match read_body_bounded(resp, 2 * 1024 * 1024, true).await {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(j) => j,
                    Err(e) => return err_text(format!("解析 CrossRef JSON 失败: {e}")),
                },
                Err(e) => return err_text(format!("读取 CrossRef 响应失败: {e}")),
            };
            let m = v.get("message").unwrap_or(&Value::Null);
            let title = m.pointer("/title/0").and_then(Value::as_str).unwrap_or("");
            let year = m
                .pointer("/published/date-parts/0/0")
                .and_then(Value::as_u64)
                .map(|y| y.to_string())
                .unwrap_or_default();
            let venue = m
                .pointer("/container-title/0")
                .and_then(Value::as_str)
                .unwrap_or("");
            let authors: Vec<String> = m
                .get("author")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .map(|a| {
                            let g = a.get("given").and_then(Value::as_str).unwrap_or("");
                            let f = a.get("family").and_then(Value::as_str).unwrap_or("");
                            format!("{g} {f}").trim().to_string()
                        })
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            ok_json(&json!({
                "doi": clean_doi,
                "title": title,
                "authors": authors,
                "year": year,
                "venue": venue,
                "url": m.get("URL"),
            }))
        }
        "cite_export_matrix" => {
            let tag_f = opt_str(args, "tag").map(|s| s.to_ascii_lowercase());
            let items: Vec<_> = load_library(&lib_path)
                .into_iter()
                .filter(|e| {
                    tag_f
                        .as_deref()
                        .is_none_or(|t| e.tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
                })
                .collect();
            ok_text(export_matrix_markdown(&items))
        }
        other => err_text(format!("未知工具: {other}")),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn bibtex_parse_format_and_library_dedup_work() {
        let bib = r#"
@article{vaswani2017attention,
  title = {Attention Is All You Need},
  author = {Vaswani, Ashish and Shazeer, Noam},
  year = {2017},
  journal = {NeurIPS},
  doi = {10.48550/arXiv.1706.03762}
}
@article{vaswani2017attention,
  title = {Missing Fields Entry}
}
"#;
        let parsed = parse_and_validate_bibtex(bib);
        assert_eq!(parsed["valid"], json!(false));
        assert_eq!(parsed["entry_count"], json!(2));
        let warnings = parsed["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.as_str().unwrap().contains("重复 cite key"))
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.as_str().unwrap().contains("author"))
        );

        let entry: LibraryEntry = serde_json::from_value(parsed["entries"][0].clone()).unwrap();
        assert!(format_citation(&entry, "gbt7714").contains("[J]"));
        assert!(format_citation(&entry, "ieee").contains("\"Attention Is All You Need\""));
        assert!(format_citation(&entry, "bibtex").contains("@article{vaswani2017attention"));
        assert!(
            export_matrix_markdown(std::slice::from_ref(&entry))
                .contains("Attention Is All You Need")
        );

        let dir = TempDir::new().unwrap();
        let lib = dir.path().join("library.json");
        save_library(&lib, &[entry]).unwrap();
        let loaded = load_library(&lib);
        assert!(find_duplicate(&loaded, "10.48550/ARXIV.1706.03762", "", "").is_some());
    }
}
