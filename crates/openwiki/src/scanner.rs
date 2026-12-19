//! 代码库模块扫描、符号提取、依赖关系与环境变量发现。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::config::OpenWikiConfig;

const MAX_SOURCE_FILE_BYTES: u64 = 512 * 1024;

static RS_PUB_SYM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*pub(?:\([^)]*\))?\s+(?:async\s+)?(?:unsafe\s+)?(fn|struct|enum|trait|const|type)\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("rs pub sym regex")
});
static TS_EXPORT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*export\s+(?:default\s+)?(?:async\s+)?(function|class|interface|type|const|enum)\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("ts export regex")
});
static PY_DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(class|def)\s+([A-Za-z][A-Za-z0-9_]*)").expect("py def regex")
});
static GO_DEF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^(func|type)\s+([A-Z][A-Za-z0-9_]*)").expect("go def regex"));

static RS_DEP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*(?:pub\s+)?use\s+([A-Za-z_][A-Za-z0-9_]*)::").expect("rs dep regex")
});
static JS_IMPORT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)(?:from|require\()\s*['"]([^'"]+)['"]"#).expect("js import regex")
});
static PY_IMPORT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(?:from|import)\s+([A-Za-z_][A-Za-z0-9_]*)").expect("py import regex")
});

static ENV_RS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"env::(?:var|var_os)\(\s*"([A-Z][A-Z0-9_]{2,})""#).expect("env rs regex")
});
static ENV_JS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"process\.env\.([A-Z][A-Z0-9_]{2,})").expect("env js regex"));
static ENV_PY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"os\.(?:getenv|environ\.get)\(\s*["']([A-Z][A-Z0-9_]{2,})["']"#)
        .expect("env py regex")
});

/// 单个被扫描源文件摘要。
#[derive(Debug, Clone, Serialize)]
pub struct FileInfo {
    pub rel_path: String,
    pub language: String,
    pub lines: usize,
    pub sha256: String,
    pub symbols: Vec<String>,
    pub raw_imports: Vec<String>,
    pub env_vars: Vec<String>,
    pub is_entrypoint: bool,
}

/// 逻辑模块摘要。
#[derive(Debug, Clone, Serialize)]
pub struct ModuleInfo {
    pub slug: String,
    pub name: String,
    pub root_dir: String,
    pub files: Vec<FileInfo>,
    pub total_lines: usize,
    pub languages: BTreeMap<String, usize>,
    pub symbols: Vec<String>,
    pub source_hash: String,
    pub depends_on: Vec<String>,
    pub depended_by: Vec<String>,
    pub entrypoints: Vec<String>,
}

/// 全仓库结构化快照。
#[derive(Debug, Clone, Serialize)]
pub struct RepoSnapshot {
    pub repo_name: String,
    pub git_head: Option<String>,
    pub total_files: usize,
    pub total_lines: usize,
    pub truncated: bool,
    pub languages: BTreeMap<String, usize>,
    pub modules: Vec<ModuleInfo>,
    pub env_vars: BTreeMap<String, Vec<String>>,
    pub cycles: Vec<Vec<String>>,
}

/// 扫描仓库结构并构建模块依赖图。
pub fn scan_repo(root: &Path, cfg: &OpenWikiConfig) -> Result<RepoSnapshot, String> {
    if !root.is_dir() {
        return Err(format!("仓库目录不存在: {}", root.display()));
    }
    let excludes = build_globset(&cfg.exclude_patterns())?;
    let mut mod_files: BTreeMap<String, Vec<FileInfo>> = BTreeMap::new();
    let mut languages: BTreeMap<String, usize> = BTreeMap::new();
    let mut env_vars: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut total_files = 0usize;
    let mut total_lines = 0usize;
    let mut truncated = false;

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let Ok(rel) = e.path().strip_prefix(root) else {
                return true;
            };
            if rel.as_os_str().is_empty() {
                return true;
            }
            let norm = rel.to_string_lossy().replace('\\', "/");
            if norm == ".git" || norm.starts_with(".git/") {
                return false;
            }
            !excludes.is_match(&norm) && !excludes.is_match(format!("{norm}/"))
        })
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let norm = rel.to_string_lossy().replace('\\', "/");
        if excludes.is_match(&norm) {
            continue;
        }
        let Some(lang) = detect_language(&norm) else {
            continue;
        };
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > MAX_SOURCE_FILE_BYTES {
            continue;
        }
        if total_files >= cfg.max_files {
            truncated = true;
            break;
        }
        let Ok(content) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let fi = analyze_file(&norm, lang, &content);
        total_files += 1;
        total_lines += fi.lines;
        *languages.entry(lang.to_string()).or_default() += fi.lines;
        for ev in &fi.env_vars {
            env_vars.entry(ev.clone()).or_default().insert(norm.clone());
        }
        let mod_key = derive_module_key(&norm);
        mod_files.entry(mod_key).or_default().push(fi);
    }

    let mut modules: Vec<ModuleInfo> = Vec::new();
    for (mod_key, mut files) in mod_files {
        files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        let mut mod_langs: BTreeMap<String, usize> = BTreeMap::new();
        let mut mod_lines = 0usize;
        let mut symbols = Vec::new();
        let mut entrypoints = Vec::new();
        let mut hasher = Sha256::new();
        for f in &files {
            mod_lines += f.lines;
            *mod_langs.entry(f.language.clone()).or_default() += f.lines;
            hasher.update(f.rel_path.as_bytes());
            hasher.update(b":");
            hasher.update(f.sha256.as_bytes());
            hasher.update(b"\n");
            for s in &f.symbols {
                if symbols.len() < 80 {
                    symbols.push(format!("{s} (`{}`)", f.rel_path));
                }
            }
            if f.is_entrypoint {
                entrypoints.push(f.rel_path.clone());
            }
        }
        let source_hash = hex::encode(hasher.finalize());
        modules.push(ModuleInfo {
            slug: slugify(&mod_key),
            name: mod_key.clone(),
            root_dir: mod_key,
            files,
            total_lines: mod_lines,
            languages: mod_langs,
            symbols,
            source_hash,
            depends_on: Vec::new(),
            depended_by: Vec::new(),
            entrypoints,
        });
    }

    resolve_module_deps(&mut modules);
    let cycles = detect_cycles(&modules);
    let repo_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repository".to_string());
    let env_map = env_vars
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();

    Ok(RepoSnapshot {
        repo_name,
        git_head: current_git_head(root),
        total_files,
        total_lines,
        truncated,
        languages,
        modules,
        env_vars: env_map,
        cycles,
    })
}

fn analyze_file(rel_path: &str, lang: &str, content: &str) -> FileInfo {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let sha256 = hex::encode(hasher.finalize());
    let lines = content.lines().count();
    let mut symbols = Vec::new();
    let mut raw_imports = Vec::new();
    let mut env_set = BTreeSet::new();

    match lang {
        "Rust" => {
            for cap in RS_PUB_SYM_RE.captures_iter(content).take(40) {
                symbols.push(format!("{} {}", &cap[1], &cap[2]));
            }
            for cap in RS_DEP_RE.captures_iter(content) {
                raw_imports.push(cap[1].to_string());
            }
            for cap in ENV_RS_RE.captures_iter(content) {
                env_set.insert(cap[1].to_string());
            }
        }
        "TypeScript" | "JavaScript" => {
            for cap in TS_EXPORT_RE.captures_iter(content).take(40) {
                symbols.push(format!("{} {}", &cap[1], &cap[2]));
            }
            for cap in JS_IMPORT_RE.captures_iter(content) {
                raw_imports.push(cap[1].to_string());
            }
            for cap in ENV_JS_RE.captures_iter(content) {
                env_set.insert(cap[1].to_string());
            }
        }
        "Python" => {
            for cap in PY_DEF_RE.captures_iter(content).take(40) {
                symbols.push(format!("{} {}", &cap[1], &cap[2]));
            }
            for cap in PY_IMPORT_RE.captures_iter(content) {
                raw_imports.push(cap[1].to_string());
            }
            for cap in ENV_PY_RE.captures_iter(content) {
                env_set.insert(cap[1].to_string());
            }
        }
        "Go" => {
            for cap in GO_DEF_RE.captures_iter(content).take(40) {
                symbols.push(format!("{} {}", &cap[1], &cap[2]));
            }
        }
        _ => {}
    }

    let base = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let is_entrypoint = matches!(
        base,
        "main.rs" | "lib.rs" | "main.go" | "index.ts" | "index.js" | "app.py" | "__main__.py"
    ) || rel_path.contains("/bin/");

    FileInfo {
        rel_path: rel_path.to_string(),
        language: lang.to_string(),
        lines,
        sha256,
        symbols,
        raw_imports,
        env_vars: env_set.into_iter().collect(),
        is_entrypoint,
    }
}

fn resolve_module_deps(modules: &mut [ModuleInfo]) {
    // 为每个模块构建别名索引（如 crates/api-client -> api_client / api-client / zhuye_api_client）
    let mut alias_to_slug: BTreeMap<String, String> = BTreeMap::new();
    for m in modules.iter() {
        let leaf = m.name.rsplit('/').next().unwrap_or(&m.name);
        let under = leaf.replace('-', "_");
        alias_to_slug.insert(leaf.to_ascii_lowercase(), m.slug.clone());
        alias_to_slug.insert(under.to_ascii_lowercase(), m.slug.clone());
        alias_to_slug.insert(
            format!("zhuye_{under}").to_ascii_lowercase(),
            m.slug.clone(),
        );
    }

    let mut outgoing: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut incoming: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for m in modules.iter() {
        let deps = outgoing.entry(m.slug.clone()).or_default();
        for f in &m.files {
            for raw in &f.raw_imports {
                let candidate = raw
                    .trim_start_matches("./")
                    .trim_start_matches("../")
                    .split('/')
                    .next()
                    .unwrap_or(raw)
                    .to_ascii_lowercase();
                if let Some(target_slug) = alias_to_slug.get(&candidate)
                    && target_slug != &m.slug
                {
                    deps.insert(target_slug.clone());
                    incoming
                        .entry(target_slug.clone())
                        .or_default()
                        .insert(m.slug.clone());
                }
            }
        }
    }

    for m in modules.iter_mut() {
        if let Some(d) = outgoing.get(&m.slug) {
            m.depends_on = d.iter().cloned().collect();
        }
        if let Some(inc) = incoming.get(&m.slug) {
            m.depended_by = inc.iter().cloned().collect();
        }
    }
}

fn detect_cycles(modules: &[ModuleInfo]) -> Vec<Vec<String>> {
    let adj: BTreeMap<&str, &[String]> = modules
        .iter()
        .map(|m| (m.slug.as_str(), m.depends_on.as_slice()))
        .collect();
    let mut state: BTreeMap<&str, u8> = BTreeMap::new(); // 0=unvisited, 1=visiting, 2=done
    let mut stack: Vec<&str> = Vec::new();
    let mut cycles: Vec<Vec<String>> = Vec::new();

    fn dfs<'a>(
        u: &'a str,
        adj: &BTreeMap<&'a str, &'a [String]>,
        state: &mut BTreeMap<&'a str, u8>,
        stack: &mut Vec<&'a str>,
        cycles: &mut Vec<Vec<String>>,
    ) {
        state.insert(u, 1);
        stack.push(u);
        if let Some(neighbors) = adj.get(u) {
            for v in *neighbors {
                let vs = v.as_str();
                match state.get(vs).copied().unwrap_or(0) {
                    0 => dfs(vs, adj, state, stack, cycles),
                    1 => {
                        if let Some(pos) = stack.iter().position(|x| *x == vs) {
                            let mut cyc: Vec<String> =
                                stack[pos..].iter().map(|s| (*s).to_string()).collect();
                            cyc.push(vs.to_string());
                            if cycles.len() < 10 {
                                cycles.push(cyc);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        state.insert(u, 2);
    }

    for m in modules {
        if state.get(m.slug.as_str()).copied().unwrap_or(0) == 0 {
            dfs(m.slug.as_str(), &adj, &mut state, &mut stack, &mut cycles);
        }
    }
    cycles
}

fn derive_module_key(rel_path: &str) -> String {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() == 1 {
        return "root".to_string();
    }
    if matches!(
        parts[0],
        "crates" | "packages" | "apps" | "services" | "plugins"
    ) && parts.len() >= 3
    {
        return format!("{}/{}", parts[0], parts[1]);
    }
    parts[0].to_string()
}

pub fn slugify(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "module".to_string()
    } else {
        trimmed
    }
}

fn detect_language(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "rs" => Some("Rust"),
        "ts" | "tsx" | "mts" | "cts" => Some("TypeScript"),
        "js" | "jsx" | "mjs" | "cjs" => Some("JavaScript"),
        "py" => Some("Python"),
        "go" => Some("Go"),
        "sh" | "bash" => Some("Shell"),
        _ => None,
    }
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for pat in patterns {
        let g = Glob::new(pat).map_err(|e| format!("无效排除 glob `{pat}`: {e}"))?;
        builder.add(g);
    }
    builder
        .build()
        .map_err(|e| format!("构建 GlobSet 失败: {e}"))
}

fn current_git_head(root: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!sha.is_empty()).then_some(sha)
}
