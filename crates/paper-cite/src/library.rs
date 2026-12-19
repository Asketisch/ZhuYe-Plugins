//! Reading Inbox 数据模型、去重、BibTeX 解析校验与多标准引用格式化。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zhuye_plugin_mcp::atomic_write_bytes;

static BIB_ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)@([A-Za-z]+)\s*\{\s*([^,\s]+)\s*,(.*?)\n\s*\}").expect("bib entry regex")
});
static BIB_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\b([A-Za-z_][A-Za-z0-9_-]*)\s*=\s*(?:\{([^{}]*)\}|"([^"]*)"|([0-9A-Za-z_-]+))"#,
    )
    .expect("bib field regex")
});

/// 文献/阅读条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub key: String,
    pub entry_type: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: String,
    pub venue: String,
    pub doi: String,
    pub url: String,
    pub status: String, // unread | reading | done | archived
    pub rating: u8,     // 0..=5
    pub tags: Vec<String>,
    pub notes: String,
    pub added_at: String,
}

pub fn load_library(path: &Path) -> Vec<LibraryEntry> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_library(path: &Path, items: &[LibraryEntry]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(items).map_err(|e| format!("序列化文献库失败: {e}"))?;
    atomic_write_bytes(path, &bytes)
}

/// 根据首作者姓氏 + 年份 + 标题首词生成稳定 BibTeX key。
pub fn generate_cite_key(authors: &[String], year: &str, title: &str) -> String {
    let author_part = authors
        .first()
        .and_then(|a| a.split([',', ' ']).find(|s| !s.trim().is_empty()))
        .unwrap_or("ref")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let yr: String = year
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(4)
        .collect();
    let word: String = title
        .split_whitespace()
        .find(|w| w.len() >= 3 && w.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("item")
        .to_ascii_lowercase();
    format!(
        "{}{}{}",
        if author_part.is_empty() {
            "ref"
        } else {
            &author_part
        },
        if yr.is_empty() { "nd" } else { &yr },
        word
    )
}

/// 检查文献是否与现有库重复（按 DOI、URL 或归一化标题）。
pub fn find_duplicate<'a>(
    items: &'a [LibraryEntry],
    doi: &str,
    url: &str,
    title: &str,
) -> Option<&'a LibraryEntry> {
    let ndoi = doi.trim().to_ascii_lowercase();
    let nurl = url.trim().trim_end_matches('/').to_ascii_lowercase();
    let ntitle = normalize_title(title);
    items.iter().find(|e| {
        (!ndoi.is_empty() && e.doi.trim().to_ascii_lowercase() == ndoi)
            || (!nurl.is_empty() && e.url.trim().trim_end_matches('/').to_ascii_lowercase() == nurl)
            || (!ntitle.is_empty() && normalize_title(&e.title) == ntitle)
    })
}

fn normalize_title(t: &str) -> String {
    t.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// 按指定标准格式化单条引用（`apa` / `ieee` / `mla` / `gbt7714` / `bibtex`）。
pub fn format_citation(e: &LibraryEntry, style: &str) -> String {
    let authors_str = if e.authors.is_empty() {
        "Unknown".to_string()
    } else {
        e.authors.join(", ")
    };
    let year = if e.year.is_empty() {
        "n.d."
    } else {
        e.year.as_str()
    };
    let venue = if e.venue.is_empty() {
        ""
    } else {
        e.venue.as_str()
    };
    let link = if !e.doi.is_empty() {
        format!("https://doi.org/{}", e.doi.trim())
    } else {
        e.url.clone()
    };

    match style.trim().to_ascii_lowercase().as_str() {
        "ieee" => format!(
            "{authors_str}, \"{}\", {}, {}{}.",
            e.title,
            if venue.is_empty() {
                "Unpublished"
            } else {
                venue
            },
            year,
            if link.is_empty() {
                String::new()
            } else {
                format!(", {link}")
            }
        ),
        "mla" => format!(
            "{authors_str}. \"{}\". {}{}{}.",
            e.title,
            if venue.is_empty() {
                String::new()
            } else {
                format!("{venue}, ")
            },
            year,
            if link.is_empty() {
                String::new()
            } else {
                format!(", {link}")
            }
        ),
        "gbt7714" | "gb-t-7714" | "gbt" => {
            let tag = if e.entry_type.eq_ignore_ascii_case("book") {
                "M"
            } else if e.entry_type.eq_ignore_ascii_case("inproceedings") {
                "C"
            } else if venue.is_empty() && !e.url.is_empty() {
                "EB/OL"
            } else {
                "J"
            };
            format!(
                "{authors_str}. {}[{tag}]. {}{}{}.",
                e.title,
                if venue.is_empty() {
                    String::new()
                } else {
                    format!("{venue}, ")
                },
                year,
                if link.is_empty() {
                    String::new()
                } else {
                    format!(". {link}")
                }
            )
        }
        "bibtex" | "bib" => format!(
            "@{}{{{},\n  title = {{{}}},\n  author = {{{}}},\n  year = {{{}}},{}{}{}\n}}",
            e.entry_type,
            e.key,
            e.title,
            e.authors.join(" and "),
            e.year,
            if venue.is_empty() {
                String::new()
            } else {
                format!("\n  journal = {{{venue}}},")
            },
            if e.doi.is_empty() {
                String::new()
            } else {
                format!("\n  doi = {{{}}},", e.doi)
            },
            if e.url.is_empty() {
                String::new()
            } else {
                format!("\n  url = {{{}}},", e.url)
            }
        ),
        _ => format!(
            "{authors_str} ({year}). {}. {}{}",
            e.title,
            if venue.is_empty() {
                String::new()
            } else {
                format!("{venue}. ")
            },
            link
        )
        .trim()
        .to_string(),
    }
}

/// 解析并校验原始 BibTeX 文本（返回条目列表、缺失必填字段告警、重复 key 与括号平衡错误）。
pub fn parse_and_validate_bibtex(raw: &str) -> Value {
    let mut brace_balance: i64 = 0;
    for ch in raw.chars() {
        if ch == '{' {
            brace_balance += 1;
        } else if ch == '}' {
            brace_balance -= 1;
        }
    }

    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut seen_keys = HashSet::new();
    if brace_balance != 0 {
        warnings.push(format!("花括号不平衡（净差值 {brace_balance}）"));
    }

    for cap in BIB_ENTRY_RE.captures_iter(raw) {
        let etype = cap[1].to_ascii_lowercase();
        let key = cap[2].trim().to_string();
        let body = &cap[3];
        if !seen_keys.insert(key.clone()) {
            warnings.push(format!("检测到重复 cite key: `{key}`"));
        }
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        for fcap in BIB_FIELD_RE.captures_iter(body) {
            let fname = fcap[1].to_ascii_lowercase();
            let val = fcap
                .get(2)
                .or_else(|| fcap.get(3))
                .or_else(|| fcap.get(4))
                .map(|m| m.as_str().trim().replace('\n', " "))
                .unwrap_or_default();
            fields.insert(fname, val);
        }
        for req in ["title", "author", "year"] {
            if !fields.get(req).is_some_and(|v| !v.is_empty()) {
                warnings.push(format!("条目 `{key}` 缺少必填字段 `{req}`"));
            }
        }
        let authors: Vec<String> = fields
            .get("author")
            .map(|a| {
                a.split(" and ")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        entries.push(LibraryEntry {
            key,
            entry_type: etype,
            title: fields.get("title").cloned().unwrap_or_default(),
            authors,
            year: fields.get("year").cloned().unwrap_or_default(),
            venue: fields
                .get("journal")
                .or_else(|| fields.get("booktitle"))
                .cloned()
                .unwrap_or_default(),
            doi: fields.get("doi").cloned().unwrap_or_default(),
            url: fields.get("url").cloned().unwrap_or_default(),
            status: "unread".to_string(),
            rating: 0,
            tags: Vec::new(),
            notes: String::new(),
            added_at: Utc::now().to_rfc3339(),
        });
    }

    json!({
        "valid": warnings.is_empty(),
        "brace_balance": brace_balance,
        "entry_count": entries.len(),
        "warnings": warnings,
        "entries": entries,
    })
}

/// 导出紧凑的 Markdown 文献综述对比矩阵。
pub fn export_matrix_markdown(items: &[LibraryEntry]) -> String {
    if items.is_empty() {
        return "_文献库为空。_\n".to_string();
    }
    let esc = |s: &str| s.replace('|', "\\|").replace(['\r', '\n'], " ");
    let mut out = String::from(
        "| Key | 标题 | 年份 | 期刊/会议 | 状态 | 评分 | 标签 | 笔记摘要 |\n|---|---|---|---|---|---|---|---|\n",
    );
    for e in items {
        let note_short: String = e.notes.chars().take(80).collect();
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} | {} | {} |\n",
            esc(&e.key),
            esc(&e.title),
            esc(&e.year),
            esc(&e.venue),
            esc(&e.status),
            if e.rating > 0 {
                format!("{}/5", e.rating)
            } else {
                "-".to_string()
            },
            esc(&e.tags.join(", ")),
            esc(&note_short)
        ));
    }
    out
}
