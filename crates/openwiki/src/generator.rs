//! Wiki 页面增量生成、自定义 NOTES 保留、健康校验、BM25 检索与 `AGENTS.md` 导航导出。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use walkdir::WalkDir;
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::OpenWikiConfig;
use crate::scanner::{ModuleInfo, RepoSnapshot, scan_repo, slugify};

const MANIFEST_NAME: &str = ".manifest.json";
const NOTES_BEGIN: &str = "<!-- BEGIN:NOTES -->";
const NOTES_END: &str = "<!-- END:NOTES -->";

static MD_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]+\]\(([^)#]+)(?:#[^)]*)?\)").expect("md link regex"));

/// 增量同步清单。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WikiManifest {
    pub repo_name: String,
    pub git_head: Option<String>,
    pub generated_at: String,
    pub pages: BTreeMap<String, PageManifest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageManifest {
    pub source_hash: String,
    pub module_name: String,
}

/// 校验并定位 `wiki_dir`（禁止逃逸到仓库外部）。
pub fn resolve_wiki_dir(repo_root: &Path, cfg: &OpenWikiConfig) -> Result<PathBuf, String> {
    let rel = cfg.wiki_dir.trim();
    if rel.starts_with('/') || rel.contains("..") {
        return Err(format!(
            "安全限制：wiki_dir 必须是仓库内的安全相对路径: `{rel}`"
        ));
    }
    Ok(repo_root.join(rel))
}

/// 执行增量 Wiki 生成或更新，保留每页 `<!-- BEGIN:NOTES --> ... <!-- END:NOTES -->` 人工/Agent 笔记。
pub fn sync_wiki(repo_root: &Path, cfg: &OpenWikiConfig, force: bool) -> Result<Value, String> {
    if !cfg.allow_write {
        return Err("插件配置已关闭 allow_write，拒绝写入 wiki 目录".to_string());
    }
    let snap = scan_repo(repo_root, cfg)?;
    let wiki_dir = resolve_wiki_dir(repo_root, cfg)?;
    let modules_dir = wiki_dir.join("modules");
    std::fs::create_dir_all(&modules_dir)
        .map_err(|e| format!("创建 {} 失败: {e}", modules_dir.display()))?;

    let prev = load_manifest(&wiki_dir);
    let mut updated = Vec::new();
    let mut skipped = Vec::new();
    let mut new_pages: BTreeMap<String, PageManifest> = BTreeMap::new();

    for m in &snap.modules {
        let rel_page = format!("modules/{}.md", m.slug);
        let page_path = wiki_dir.join(&rel_page);
        let unchanged = !force
            && page_path.is_file()
            && prev
                .pages
                .get(&rel_page)
                .is_some_and(|p| p.source_hash == m.source_hash);
        new_pages.insert(
            rel_page.clone(),
            PageManifest {
                source_hash: m.source_hash.clone(),
                module_name: m.name.clone(),
            },
        );
        if unchanged {
            skipped.push(rel_page);
            continue;
        }
        let notes = extract_notes(&page_path);
        let md = render_module_page(m, &notes);
        atomic_write_bytes(&page_path, md.as_bytes())?;
        updated.push(rel_page);
    }

    // 始终刷新全局索引页（轻量且反映模块增删）
    let idx_path = wiki_dir.join("index.md");
    let idx_notes = extract_notes(&idx_path);
    atomic_write_bytes(
        &idx_path,
        render_index_page(&snap, cfg.include_mermaid, &idx_notes).as_bytes(),
    )?;
    updated.push("index.md".to_string());

    let arch_path = wiki_dir.join("architecture.md");
    let arch_notes = extract_notes(&arch_path);
    atomic_write_bytes(
        &arch_path,
        render_architecture_page(&snap, cfg.include_mermaid, &arch_notes).as_bytes(),
    )?;
    updated.push("architecture.md".to_string());

    let env_path = wiki_dir.join("env-vars.md");
    let env_notes = extract_notes(&env_path);
    atomic_write_bytes(&env_path, render_env_page(&snap, &env_notes).as_bytes())?;
    updated.push("env-vars.md".to_string());

    let manifest = WikiManifest {
        repo_name: snap.repo_name.clone(),
        git_head: snap.git_head.clone(),
        generated_at: Utc::now().to_rfc3339(),
        pages: new_pages,
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("序列化 manifest 失败: {e}"))?;
    atomic_write_bytes(&wiki_dir.join(MANIFEST_NAME), &manifest_bytes)?;

    Ok(json!({
        "wiki_dir": wiki_dir.display().to_string(),
        "git_head": snap.git_head,
        "modules": snap.modules.len(),
        "total_files": snap.total_files,
        "total_lines": snap.total_lines,
        "updated_pages": updated,
        "skipped_unchanged": skipped,
        "cycles": snap.cycles,
        "truncated": snap.truncated,
    }))
}

/// 对比当前仓库源码哈希与 Wiki manifest，汇报 fresh / stale / missing / orphan。
pub fn wiki_status(repo_root: &Path, cfg: &OpenWikiConfig) -> Result<Value, String> {
    let wiki_dir = resolve_wiki_dir(repo_root, cfg)?;
    let snap = scan_repo(repo_root, cfg)?;
    let manifest = load_manifest(&wiki_dir);

    let mut fresh = Vec::new();
    let mut stale = Vec::new();
    let mut missing = Vec::new();
    let mut expected_pages = BTreeSet::new();

    for m in &snap.modules {
        let rel = format!("modules/{}.md", m.slug);
        expected_pages.insert(rel.clone());
        let page_path = wiki_dir.join(&rel);
        if !page_path.is_file() {
            missing.push(rel);
        } else if manifest
            .pages
            .get(&rel)
            .is_some_and(|p| p.source_hash == m.source_hash)
        {
            fresh.push(rel);
        } else {
            stale.push(rel);
        }
    }

    let orphan: Vec<String> = manifest
        .pages
        .keys()
        .filter(|k| !expected_pages.contains(*k))
        .cloned()
        .collect();

    Ok(json!({
        "wiki_dir": wiki_dir.display().to_string(),
        "manifest_exists": wiki_dir.join(MANIFEST_NAME).is_file(),
        "manifest_git_head": manifest.git_head,
        "current_git_head": snap.git_head,
        "fresh_count": fresh.len(),
        "stale_pages": stale,
        "missing_pages": missing,
        "orphan_pages": orphan,
        "needs_sync": !stale.is_empty() || !missing.is_empty() || !orphan.is_empty(),
    }))
}

/// 校验 Wiki 死链、孤儿页与 Mermaid 标签引号卫生。
pub fn verify_wiki(repo_root: &Path, cfg: &OpenWikiConfig) -> Result<Value, String> {
    let wiki_dir = resolve_wiki_dir(repo_root, cfg)?;
    if !wiki_dir.is_dir() {
        return Err(format!(
            "Wiki 目录尚未生成: {}（请先运行 openwiki_sync）",
            wiki_dir.display()
        ));
    }
    let mut dead_links = Vec::new();
    let mut mermaid_warnings = Vec::new();
    let mut all_pages = BTreeSet::new();
    let mut referenced = BTreeSet::new();

    for entry in WalkDir::new(&wiki_dir).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file()
            || entry.path().extension().and_then(|s| s.to_str()) != Some("md")
        {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(&wiki_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        all_pages.insert(rel.clone());
        let Ok(content) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let parent = entry.path().parent().unwrap_or(&wiki_dir);
        for cap in MD_LINK_RE.captures_iter(&content) {
            let target = cap[1].trim();
            if target.starts_with("http://")
                || target.starts_with("https://")
                || target.starts_with("mailto:")
            {
                continue;
            }
            let resolved = parent.join(target);
            if !resolved.exists() {
                dead_links.push(json!({ "page": rel, "target": target }));
            } else if let Ok(r) = resolved.canonicalize()
                && let Ok(base) = wiki_dir.canonicalize()
                && let Ok(rp) = r.strip_prefix(&base)
            {
                referenced.insert(rp.to_string_lossy().replace('\\', "/"));
            }
        }
        // 检查 Mermaid 节点标签括号未加引号风险
        let mut in_mermaid = false;
        for (idx, line) in content.lines().enumerate() {
            let t = line.trim();
            if t.starts_with("```mermaid") {
                in_mermaid = true;
                continue;
            }
            if in_mermaid && t.starts_with("```") {
                in_mermaid = false;
                continue;
            }
            if in_mermaid && t.contains('[') && t.contains('(') && !t.contains("[\"") {
                mermaid_warnings.push(json!({ "page": rel, "line": idx + 1, "text": t }));
            }
        }
    }

    let orphans: Vec<String> = all_pages
        .into_iter()
        .filter(|p| p != "index.md" && !referenced.contains(p))
        .collect();

    Ok(json!({
        "ok": dead_links.is_empty() && orphans.is_empty() && mermaid_warnings.is_empty(),
        "dead_links": dead_links,
        "orphan_pages": orphans,
        "mermaid_warnings": mermaid_warnings,
    }))
}

/// 在 Wiki 所有页面上运行轻量 Okapi BM25 检索（支持中英文混合切词）。
pub fn query_wiki(
    repo_root: &Path,
    cfg: &OpenWikiConfig,
    query: &str,
    limit: usize,
) -> Result<Value, String> {
    let wiki_dir = resolve_wiki_dir(repo_root, cfg)?;
    if !wiki_dir.is_dir() {
        return Err(format!("Wiki 目录尚未生成: {}", wiki_dir.display()));
    }
    let q_tokens = tokenize_mixed(query);
    if q_tokens.is_empty() {
        return Err("查询关键词不能为空".to_string());
    }

    struct Doc {
        rel: String,
        content: String,
        tf: HashMap<String, usize>,
        len: usize,
    }

    let mut docs = Vec::new();
    let mut df: HashMap<String, usize> = HashMap::new();
    for entry in WalkDir::new(&wiki_dir).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file()
            || entry.path().extension().and_then(|s| s.to_str()) != Some("md")
        {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let rel = entry
            .path()
            .strip_prefix(&wiki_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let toks = tokenize_mixed(&content);
        let mut tf: HashMap<String, usize> = HashMap::new();
        for tok in &toks {
            *tf.entry(tok.clone()).or_default() += 1;
        }
        for key in tf.keys() {
            *df.entry(key.clone()).or_default() += 1;
        }
        docs.push(Doc {
            rel,
            content,
            tf,
            len: toks.len().max(1),
        });
    }

    let n = docs.len() as f64;
    let avgdl = if docs.is_empty() {
        1.0
    } else {
        docs.iter().map(|d| d.len as f64).sum::<f64>() / n
    };
    let k1 = 1.5;
    let b = 0.75;
    let mut scored: Vec<(f64, &Doc)> = Vec::new();
    for doc in &docs {
        let mut score = 0.0;
        for qt in &q_tokens {
            let tf = *doc.tf.get(qt).unwrap_or(&0) as f64;
            if tf == 0.0 {
                continue;
            }
            let doc_freq = *df.get(qt).unwrap_or(&0) as f64;
            let idf = ((n - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln();
            let denom = tf + k1 * (1.0 - b + b * (doc.len as f64 / avgdl));
            score += idf * (tf * (k1 + 1.0)) / denom;
        }
        if score > 0.0 {
            scored.push((score, doc));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let hits: Vec<Value> = scored
        .into_iter()
        .take(limit.clamp(1, 30))
        .map(|(score, doc)| {
            let snippet = doc
                .content
                .lines()
                .find(|l| {
                    let low = l.to_ascii_lowercase();
                    q_tokens.iter().any(|t| low.contains(t.as_str()))
                })
                .unwrap_or("")
                .chars()
                .take(220)
                .collect::<String>();
            json!({
                "page": doc.rel,
                "score": (score * 1000.0).round() / 1000.0,
                "snippet": snippet,
            })
        })
        .collect();

    Ok(json!({ "query": query, "count": hits.len(), "hits": hits }))
}

/// 更新某个 Wiki 页面中的 `<!-- BEGIN:NOTES --> ... <!-- END:NOTES -->` 叙述区块。
pub fn update_page_notes(
    repo_root: &Path,
    cfg: &OpenWikiConfig,
    page: &str,
    notes: &str,
) -> Result<Value, String> {
    if !cfg.allow_write {
        return Err("插件配置已关闭 allow_write".to_string());
    }
    let clean_page = page.trim().replace('\\', "/");
    if clean_page.starts_with('/') || clean_page.contains("..") || !clean_page.ends_with(".md") {
        return Err(format!("非法 Wiki 页面路径: `{page}`"));
    }
    let wiki_dir = resolve_wiki_dir(repo_root, cfg)?;
    let target = wiki_dir.join(&clean_page);
    if !target.is_file() {
        return Err(format!(
            "页面不存在: `{clean_page}`（请先执行 openwiki_sync）"
        ));
    }
    let content = std::fs::read_to_string(&target)
        .map_err(|e| format!("读取 {} 失败: {e}", target.display()))?;
    let replacement = format!("{NOTES_BEGIN}\n{}\n{NOTES_END}", notes.trim());
    let updated = if let (Some(bi), Some(ei)) = (content.find(NOTES_BEGIN), content.find(NOTES_END))
    {
        if ei >= bi {
            let end_pos = ei + NOTES_END.len();
            format!("{}{}{}", &content[..bi], replacement, &content[end_pos..])
        } else {
            format!("{content}\n\n{replacement}\n")
        }
    } else {
        format!("{content}\n\n{replacement}\n")
    };
    atomic_write_bytes(&target, updated.as_bytes())?;
    Ok(json!({ "page": clean_page, "updated": true }))
}

/// 生成可直接粘贴进仓库 `AGENTS.md` 的 Wiki 渐进导航段落（只读）。
pub fn export_agents_block(repo_root: &Path, cfg: &OpenWikiConfig) -> Result<String, String> {
    let snap = scan_repo(repo_root, cfg)?;
    let wdir = cfg.wiki_dir.trim().trim_end_matches('/');
    let mut lines = vec![
        "## OpenWiki 代码库导航".to_string(),
        String::new(),
        format!(
            "结构化代码库文档位于 `{wdir}/`（由 `openwiki_sync` 增量维护，涵盖 {} 个模块 / {} 个文件）：",
            snap.modules.len(),
            snap.total_files
        ),
        String::new(),
        format!("- [总览与模块依赖图]({wdir}/index.md)"),
        format!("- [架构拓扑与入口清单]({wdir}/architecture.md)"),
        format!("- [环境变量索引]({wdir}/env-vars.md)"),
    ];
    for m in snap.modules.iter().take(12) {
        lines.push(format!(
            "- [{}]({wdir}/modules/{}.md)（{} 文件 / {} 行）",
            m.name,
            m.slug,
            m.files.len(),
            m.total_lines
        ));
    }
    Ok(lines.join("\n"))
}

fn render_index_page(snap: &RepoSnapshot, include_mermaid: bool, notes: &str) -> String {
    let mut out = format!("# {} 代码库 Wiki 总览\n\n", snap.repo_name);
    out.push_str(&format!(
        "> 自动生成时间：`{}` · Git HEAD：`{}` · {} 模块 / {} 文件 / {} 行{}\n\n",
        Utc::now().to_rfc3339(),
        snap.git_head.as_deref().unwrap_or("unknown"),
        snap.modules.len(),
        snap.total_files,
        snap.total_lines,
        if snap.truncated {
            "（已按 max_files 截断）"
        } else {
            ""
        }
    ));
    out.push_str("## 导航\n\n- [架构与入口](architecture.md)\n- [环境变量索引](env-vars.md)\n\n");
    out.push_str("## 语言分布\n\n| 语言 | 代码行数 |\n|---|---|\n");
    for (lang, lines) in &snap.languages {
        out.push_str(&format!("| {lang} | {lines} |\n"));
    }
    out.push_str(
        "\n## 模块清单\n\n| 模块 | 文件数 | 行数 | 依赖 | 被依赖 |\n|---|---|---|---|---|\n",
    );
    for m in &snap.modules {
        out.push_str(&format!(
            "| [{}](modules/{}.md) | {} | {} | {} | {} |\n",
            m.name,
            m.slug,
            m.files.len(),
            m.total_lines,
            m.depends_on.len(),
            m.depended_by.len()
        ));
    }
    if include_mermaid && !snap.modules.is_empty() {
        out.push_str("\n## 模块依赖图\n\n");
        out.push_str(&render_mermaid_graph(&snap.modules));
    }
    out.push_str(&format!(
        "\n## 架构备注（人工/Agent 维护区）\n\n{NOTES_BEGIN}\n{notes}\n{NOTES_END}\n"
    ));
    out
}

fn render_architecture_page(snap: &RepoSnapshot, include_mermaid: bool, notes: &str) -> String {
    let mut out = format!(
        "# {} 架构拓扑与入口\n\n返回 [总览](index.md)。\n\n",
        snap.repo_name
    );
    if !snap.cycles.is_empty() {
        out.push_str("## 循环依赖告警\n\n");
        for cyc in &snap.cycles {
            out.push_str(&format!("- `{}`\n", cyc.join(" -> ")));
        }
        out.push('\n');
    } else {
        out.push_str("## 循环依赖检查\n\n未检测到模块级循环依赖。\n\n");
    }
    out.push_str("## 关键入口文件\n\n");
    let mut has_entry = false;
    for m in &snap.modules {
        for ep in &m.entrypoints {
            has_entry = true;
            out.push_str(&format!(
                "- `{ep}`（所属模块：[{}](modules/{}.md)）\n",
                m.name, m.slug
            ));
        }
    }
    if !has_entry {
        out.push_str("_未识别到标准入口文件。_\n");
    }
    if include_mermaid && !snap.modules.is_empty() {
        out.push_str("\n## 依赖拓扑\n\n");
        out.push_str(&render_mermaid_graph(&snap.modules));
    }
    out.push_str(&format!(
        "\n## 设计说明\n\n{NOTES_BEGIN}\n{notes}\n{NOTES_END}\n"
    ));
    out
}

fn render_env_page(snap: &RepoSnapshot, notes: &str) -> String {
    let mut out = format!(
        "# {} 环境变量索引\n\n返回 [总览](index.md)。\n\n",
        snap.repo_name
    );
    if snap.env_vars.is_empty() {
        out.push_str("_未扫描到 `env::var` / `process.env` / `os.getenv` 引用。_\n");
    } else {
        out.push_str("| 变量名 | 引用位置 |\n|---|---|\n");
        for (name, files) in &snap.env_vars {
            let refs = files
                .iter()
                .take(5)
                .map(|f| format!("`{f}`"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("| `{name}` | {refs} |\n"));
        }
    }
    out.push_str(&format!(
        "\n## 补充说明\n\n{NOTES_BEGIN}\n{notes}\n{NOTES_END}\n"
    ));
    out
}

fn render_module_page(m: &ModuleInfo, notes: &str) -> String {
    let mut out = format!("# 模块：`{}`\n\n返回 [总览](../index.md)。\n\n", m.name);
    out.push_str(&format!(
        "- 文件数：{}\n- 总行数：{}\n- 源码摘要哈希：`{}`\n\n",
        m.files.len(),
        m.total_lines,
        &m.source_hash[..12]
    ));
    if !m.depends_on.is_empty() {
        let links = m
            .depends_on
            .iter()
            .map(|d| format!("[`{d}`]({d}.md)"))
            .collect::<Vec<_>>()
            .join("、");
        out.push_str(&format!("**依赖模块**：{links}\n\n"));
    }
    if !m.depended_by.is_empty() {
        let links = m
            .depended_by
            .iter()
            .map(|d| format!("[`{d}`]({d}.md)"))
            .collect::<Vec<_>>()
            .join("、");
        out.push_str(&format!("**被以下模块依赖**：{links}\n\n"));
    }
    out.push_str("## 源文件清单\n\n| 路径 | 语言 | 行数 |\n|---|---|---|\n");
    for f in m.files.iter().take(120) {
        out.push_str(&format!(
            "| `{}` | {} | {} |\n",
            f.rel_path, f.language, f.lines
        ));
    }
    if !m.symbols.is_empty() {
        out.push_str("\n## 关键公开符号\n\n");
        for s in m.symbols.iter().take(60) {
            out.push_str(&format!("- {s}\n"));
        }
    }
    out.push_str(&format!(
        "\n## 职责与契约笔记\n\n{NOTES_BEGIN}\n{notes}\n{NOTES_END}\n"
    ));
    out
}

fn render_mermaid_graph(modules: &[ModuleInfo]) -> String {
    let mut out = String::from("```mermaid\nflowchart LR\n");
    for m in modules.iter().take(40) {
        let nid = format!("m_{}", slugify(&m.slug).replace('-', "_"));
        let safe_label = m.name.replace('"', "'");
        out.push_str(&format!("  {nid}[\"{safe_label}\"]\n"));
    }
    let mut edges = 0usize;
    for m in modules.iter().take(40) {
        let from = format!("m_{}", slugify(&m.slug).replace('-', "_"));
        for dep in &m.depends_on {
            if edges >= 80 {
                break;
            }
            let to = format!("m_{}", slugify(dep).replace('-', "_"));
            out.push_str(&format!("  {from} --> {to}\n"));
            edges += 1;
        }
    }
    out.push_str("```\n");
    out
}

fn extract_notes(path: &Path) -> String {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return "（可在此补充模块设计背景、不变量与常见排障经验；重新同步 Wiki 时本区块会自动保留。）".to_string();
    };
    if let (Some(bi), Some(ei)) = (raw.find(NOTES_BEGIN), raw.find(NOTES_END)) {
        let start = bi + NOTES_BEGIN.len();
        if ei >= start {
            return raw[start..ei].trim().to_string();
        }
    }
    "（可在此补充模块设计背景、不变量与常见排障经验；重新同步 Wiki 时本区块会自动保留。）"
        .to_string()
}

fn load_manifest(wiki_dir: &Path) -> WikiManifest {
    let path = wiki_dir.join(MANIFEST_NAME);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return WikiManifest::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn tokenize_mixed(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut ascii_buf = String::new();
    let flush = |buf: &mut String, out: &mut Vec<String>| {
        if buf.len() >= 2 {
            out.push(std::mem::take(buf).to_ascii_lowercase());
        } else {
            buf.clear();
        }
    };
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_ascii_alphanumeric() || ch == '_' {
            ascii_buf.push(ch);
        } else {
            flush(&mut ascii_buf, &mut out);
            if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
                out.push(ch.to_string());
                if i + 1 < chars.len() && ('\u{4e00}'..='\u{9fff}').contains(&chars[i + 1]) {
                    let mut bg = String::new();
                    bg.push(ch);
                    bg.push(chars[i + 1]);
                    out.push(bg);
                }
            }
        }
        i += 1;
    }
    flush(&mut ascii_buf, &mut out);
    out
}
