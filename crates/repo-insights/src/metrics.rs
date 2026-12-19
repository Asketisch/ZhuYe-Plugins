//! 零配置仓库语言统计、多语言结构化符号大纲与技术债/行数预算扫描。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::config::RepoConfig;

fn language_for_path(path: &Path) -> Option<&'static str> {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if fname == "dockerfile" || fname.starts_with("dockerfile.") {
        return Some("Dockerfile");
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => Some("Rust"),
        "ts" | "tsx" => Some("TypeScript"),
        "js" | "jsx" | "mjs" | "cjs" => Some("JavaScript"),
        "py" => Some("Python"),
        "go" => Some("Go"),
        "java" => Some("Java"),
        "kt" | "kts" => Some("Kotlin"),
        "c" | "h" => Some("C"),
        "cpp" | "cc" | "cxx" | "hpp" => Some("C++"),
        "md" => Some("Markdown"),
        "toml" => Some("TOML"),
        "json" => Some("JSON"),
        "yml" | "yaml" => Some("YAML"),
        "sh" | "bash" | "zsh" => Some("Shell"),
        "sql" => Some("SQL"),
        _ => None,
    }
}

pub fn collect_repo_files(root: &Path, cfg: &RepoConfig) -> Vec<PathBuf> {
    let excludes = cfg.build_exclude_set();
    let mut files = Vec::new();
    for entry in WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            if name == ".git" || name == "target" || name == "node_modules" {
                return false;
            }
            if let Ok(rel) = e.path().strip_prefix(root) {
                let rel_s = rel.to_string_lossy().replace('\\', "/");
                if !rel_s.is_empty() && excludes.is_match(&rel_s) {
                    return false;
                }
            }
            true
        })
        .flatten()
    {
        if entry.file_type().is_file() {
            files.push(entry.into_path());
        }
    }
    files
}

/// 统计仓库文件语言分布、代码行/空行/注释行与最大源文件排行。
pub fn compute_repo_overview(root: &Path, cfg: &RepoConfig, top_n: usize) -> Result<Value, String> {
    if !root.is_dir() {
        return Err(format!("目录不存在: {}", root.display()));
    }
    #[derive(Default)]
    struct LangStat {
        files: usize,
        lines: usize,
        code: usize,
        blank: usize,
        comments: usize,
    }
    let mut by_lang: BTreeMap<String, LangStat> = BTreeMap::new();
    let mut largest: Vec<(usize, String, String)> = Vec::new();
    let mut manifests = Vec::new();
    let mut total_files = 0usize;

    for path in collect_repo_files(root, cfg) {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if matches!(
            path.file_name().and_then(|n| n.to_str()),
            Some("Cargo.toml" | "package.json" | "pyproject.toml" | "go.mod" | "Dockerfile")
        ) {
            manifests.push(rel.clone());
        }
        let Some(lang) = language_for_path(&path) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        total_files += 1;
        let st = by_lang.entry(lang.to_string()).or_default();
        st.files += 1;

        let mut file_lines = 0usize;
        for raw in text.lines() {
            file_lines += 1;
            let t = raw.trim();
            if t.is_empty() {
                st.blank += 1;
            } else if t.starts_with("//")
                || t.starts_with('#')
                || t.starts_with("/*")
                || t.starts_with('*')
            {
                st.comments += 1;
            } else {
                st.code += 1;
            }
        }
        st.lines += file_lines;
        largest.push((file_lines, rel, lang.to_string()));
    }

    largest.sort_by_key(|a| std::cmp::Reverse(a.0));
    largest.truncate(top_n);

    let mut langs: Vec<Value> = by_lang
        .into_iter()
        .map(|(lang, st)| {
            json!({
                "language": lang,
                "files": st.files,
                "totalLines": st.lines,
                "codeLines": st.code,
                "commentLines": st.comments,
                "blankLines": st.blank,
            })
        })
        .collect();
    langs.sort_by(|a, b| {
        b["codeLines"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["codeLines"].as_u64().unwrap_or(0))
    });

    Ok(json!({
        "root": root.display().to_string(),
        "totalSourceFiles": total_files,
        "manifests": manifests,
        "languages": langs,
        "largestFiles": largest.into_iter().map(|(l, p, lang)| json!({
            "path": p,
            "language": lang,
            "lines": l,
        })).collect::<Vec<_>>(),
    }))
}

/// 零 LSP 结构化符号大纲提取（Rust / TS / JS / Python / Go / Markdown / TOML）。
pub fn extract_file_outline(path: &Path) -> Result<Value, String> {
    if !path.is_file() {
        return Err(format!("文件不存在: {}", path.display()));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取文件 {} 失败: {e}", path.display()))?;
    let lang = language_for_path(path).unwrap_or("Text");
    let mut symbols: Vec<Value> = Vec::new();

    let rs_re = Regex::new(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(fn|struct|enum|trait|impl|mod|type|const)\s+([A-Za-z0-9_<>,:\s]+)",
    )
    .ok();
    let ts_re = Regex::new(
        r"^\s*(?:export\s+(?:default\s+)?)?(?:async\s+)?(function|class|interface|type|enum|const)\s+([A-Za-z0-9_$]+)",
    )
    .ok();
    let py_re = Regex::new(r"^(\s*)(?:async\s+)?(def|class)\s+([A-Za-z0-9_]+)").ok();
    let go_re = Regex::new(r"^(func|type)\s+(.+)$").ok();
    let md_re = Regex::new(r"^(#{1,6})\s+(.+)$").ok();
    let toml_re = Regex::new(r"^\[+([^\]]+)\]+").ok();

    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match lang {
            "Rust" => {
                if let Some(re) = &rs_re
                    && let Some(c) = re.captures(line)
                {
                    let kind = &c[1];
                    let name = c[2].split(['(', '{', ';', '=']).next().unwrap_or("").trim();
                    symbols.push(json!({
                        "line": line_no,
                        "kind": kind,
                        "name": name,
                        "signature": trimmed.chars().take(120).collect::<String>(),
                    }));
                }
            }
            "TypeScript" | "JavaScript" => {
                if let Some(re) = &ts_re
                    && let Some(c) = re.captures(line)
                {
                    symbols.push(json!({
                        "line": line_no,
                        "kind": &c[1],
                        "name": &c[2],
                        "signature": trimmed.chars().take(120).collect::<String>(),
                    }));
                }
            }
            "Python" => {
                if let Some(re) = &py_re
                    && let Some(c) = re.captures(line)
                {
                    symbols.push(json!({
                        "line": line_no,
                        "kind": &c[2],
                        "name": &c[3],
                        "indent": c[1].len(),
                        "signature": trimmed.chars().take(120).collect::<String>(),
                    }));
                }
            }
            "Go" => {
                if let Some(re) = &go_re
                    && let Some(c) = re.captures(trimmed)
                {
                    symbols.push(json!({
                        "line": line_no,
                        "kind": &c[1],
                        "signature": trimmed.chars().take(120).collect::<String>(),
                    }));
                }
            }
            "Markdown" => {
                if let Some(re) = &md_re
                    && let Some(c) = re.captures(trimmed)
                {
                    symbols.push(json!({
                        "line": line_no,
                        "kind": format!("h{}", c[1].len()),
                        "name": c[2].trim(),
                    }));
                }
            }
            "TOML" => {
                if let Some(re) = &toml_re
                    && let Some(c) = re.captures(trimmed)
                {
                    symbols.push(json!({
                        "line": line_no,
                        "kind": "section",
                        "name": c[1].trim(),
                    }));
                }
            }
            _ => {}
        }
    }

    Ok(json!({
        "path": path.display().to_string(),
        "language": lang,
        "totalLines": text.lines().count(),
        "symbolCount": symbols.len(),
        "symbols": symbols,
    }))
}

/// 扫描 TODO/FIXME/HACK/SAFETY 债务标记与超出 `max_file_lines_budget` 的超大源码文件。
pub fn scan_tech_debt(root: &Path, cfg: &RepoConfig, limit: usize) -> Result<Value, String> {
    if !root.is_dir() {
        return Err(format!("目录不存在: {}", root.display()));
    }
    let marker_re = Regex::new(r"\b(TODO|FIXME|HACK|XXX|SAFETY)\b(?::|\s)(.*)").ok();
    let mut markers = Vec::new();
    let mut oversized = Vec::new();

    for path in collect_repo_files(root, cfg) {
        let Some(lang) = language_for_path(&path) else {
            continue;
        };
        if matches!(lang, "JSON" | "Markdown" | "TOML" | "YAML") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let lines_cnt = text.lines().count();
        if lines_cnt > cfg.max_file_lines_budget {
            oversized.push((lines_cnt, rel.clone(), lang));
        }
        if markers.len() < limit
            && let Some(re) = &marker_re
        {
            for (idx, line) in text.lines().enumerate() {
                if markers.len() >= limit {
                    break;
                }
                if let Some(c) = re.captures(line) {
                    markers.push(json!({
                        "kind": &c[1],
                        "file": rel,
                        "line": idx + 1,
                        "text": c[2].trim().chars().take(120).collect::<String>(),
                    }));
                }
            }
        }
    }

    oversized.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(json!({
        "root": root.display().to_string(),
        "lineBudget": cfg.max_file_lines_budget,
        "oversizedFileCount": oversized.len(),
        "oversizedFiles": oversized.into_iter().take(50).map(|(lines, file, lang)| json!({
            "file": file,
            "language": lang,
            "lines": lines,
            "overBy": lines.saturating_sub(cfg.max_file_lines_budget),
        })).collect::<Vec<_>>(),
        "markerCount": markers.len(),
        "markers": markers,
    }))
}
