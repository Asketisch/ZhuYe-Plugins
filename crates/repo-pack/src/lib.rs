//! `zhuye_repo_pack` —— 对标 Repomix / mcp-git-ingest 的仓库上下文打包插件。

pub mod config;

use std::path::Path;
use std::sync::LazyLock;

use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use walkdir::WalkDir;
use zhuye_plugin_mcp::{
    atomic_write_bytes, err_text, ok_json, ok_text, opt_bool, opt_str, opt_str_vec, opt_u64,
    readonly_tool, req_str, resolve_path,
};

use crate::config::RepoPackConfig;

static SECRET_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^(\s*(?:export\s+)?["']?[A-Za-z0-9_.-]*(?:api_key|apikey|token|secret|password|passwd|private_key)["']?\s*[:=]\s*)(?:(["'])([^"'\r\n]+)(["'])|([^\s#'"]+))"#)
        .expect("secret kv regex")
});
static KEY_TOK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{22,}|glpat-[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}|AKIA[0-9A-Z]{16})\b")
        .expect("token regex")
});
static PEM_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
        .expect("pem regex")
});
static BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(authorization\s*[:=]\s*bearer\s+)([^\s"',;]+)"#).expect("bearer regex")
});

#[derive(Debug, Clone, Serialize)]
struct PackedFile {
    path: String,
    bytes: usize,
    est_tokens: usize,
    #[serde(skip_serializing)]
    content: String,
}

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "pack_estimate_tokens",
                "快速扫描仓库（或指定 glob）并按 Token 消耗排序，找出最占上下文的大文件，不输出源码正文。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "include_globs": { "type": "array", "items": { "type": "string" } },
                        "top_n": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                    },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "pack_tree",
                "输出过滤构建产物与二进制后的紧凑仓库目录树。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "include_globs": { "type": "array", "items": { "type": "string" } },
                        "max_files": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 250 }
                    },
                    "required": ["repo_path"]
                })
            ),
            {
                "name": "pack_repository",
                "description": "将仓库（或指定 glob 子集）打包为紧凑、自动脱敏的 LLM 上下文文档（markdown / xml / json），支持压缩空白/注释与 Token 分片预算。",
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "include_globs": { "type": "array", "items": { "type": "string" } },
                        "format": { "type": "string", "enum": ["markdown", "xml", "json"], "default": "xml" },
                        "compress": { "type": "boolean", "default": false, "description": "是否移除多余空行与纯注释行以节省 Token" },
                        "max_tokens": { "type": "integer", "minimum": 500, "maximum": 100000, "default": 24000 },
                        "page": { "type": "integer", "minimum": 1, "default": 1 },
                        "output_path": { "type": "string", "description": "可选：将完整打包输出写入磁盘文件" }
                    },
                    "required": ["repo_path"]
                }
            }
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &RepoPackConfig) -> Value {
    let raw_repo = match req_str(args, "repo_path") {
        Ok(v) => v,
        Err(e) => return err_text(e),
    };
    let repo = match resolve_path(raw_repo, false) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    let includes = opt_str_vec(args, "include_globs");
    let compress = opt_bool(args, "compress", false);

    match name {
        "pack_estimate_tokens" => {
            let top_n = opt_u64(args, "top_n", 20).clamp(1, 100) as usize;
            let mut files = match collect_files(&repo, &includes, cfg, false) {
                Ok(f) => f,
                Err(e) => return err_text(e),
            };
            let total_files = files.len();
            let total_tokens: usize = files.iter().map(|f| f.est_tokens).sum();
            let total_bytes: usize = files.iter().map(|f| f.bytes).sum();
            files.sort_by_key(|a| std::cmp::Reverse(a.est_tokens));
            files.truncate(top_n);
            ok_json(&json!({
                "total_files": total_files,
                "total_bytes": total_bytes,
                "total_est_tokens": total_tokens,
                "top_files": files,
            }))
        }
        "pack_tree" => {
            let max_f = opt_u64(args, "max_files", 250).clamp(1, 1000) as usize;
            let files = match collect_files(&repo, &includes, cfg, false) {
                Ok(f) => f,
                Err(e) => return err_text(e),
            };
            let mut lines: Vec<String> = files
                .iter()
                .take(max_f)
                .map(|f| format!("- `{}` (~{} tok)", f.path, f.est_tokens))
                .collect();
            if files.len() > max_f {
                lines.push(format!("\n_... 其余 {} 个文件已省略_", files.len() - max_f));
            }
            ok_text(lines.join("\n"))
        }
        "pack_repository" => {
            let fmt = opt_str(args, "format")
                .unwrap_or("xml")
                .to_ascii_lowercase();
            let max_tokens = opt_u64(args, "max_tokens", 24_000).clamp(500, 100_000) as usize;
            let page = opt_u64(args, "page", 1).max(1) as usize;
            let files = match collect_files(&repo, &includes, cfg, compress) {
                Ok(f) => f,
                Err(e) => return err_text(e),
            };
            let chunks = paginate_by_tokens(&files, max_tokens);
            let total_pages = chunks.len().max(1);
            let out_path = opt_str(args, "output_path");

            if let Some(op) = out_path {
                if !cfg.allow_write {
                    return err_text("插件配置已关闭 allow_write");
                }
                let full_rendered = render_bundle(&repo, &files, &fmt);
                let target = match resolve_path(op, false) {
                    Ok(p) => p,
                    Err(e) => return err_text(e),
                };
                if let Err(e) = atomic_write_bytes(&target, full_rendered.as_bytes()) {
                    return err_text(e);
                }
                return ok_json(&json!({
                    "output_path": target.display().to_string(),
                    "format": fmt,
                    "files": files.len(),
                    "bytes": full_rendered.len(),
                    "est_tokens": files.iter().map(|f| f.est_tokens).sum::<usize>(),
                }));
            }

            let selected = chunks.get(page - 1).map(Vec::as_slice).unwrap_or(&[]);
            let body = render_bundle(&repo, selected, &fmt);
            let header = format!(
                "<!-- repo-pack: format={fmt} page={page}/{total_pages} files_in_page={}/{} -->\n",
                selected.len(),
                files.len()
            );
            ok_text(format!("{header}{body}"))
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

fn collect_files(
    repo: &Path,
    includes: &[String],
    cfg: &RepoPackConfig,
    compress: bool,
) -> Result<Vec<PackedFile>, String> {
    if !repo.is_dir() {
        return Err(format!("仓库目录不存在: {}", repo.display()));
    }
    let excludes = build_globset(&cfg.exclude_patterns())?;
    let inc_set = if includes.is_empty() {
        None
    } else {
        Some(build_globset(includes)?)
    };
    let max_bytes = cfg.max_file_kb * 1024;
    let mut out = Vec::new();

    for entry in WalkDir::new(repo)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let Ok(rel) = e.path().strip_prefix(repo) else {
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
        let Ok(rel) = entry.path().strip_prefix(repo) else {
            continue;
        };
        let norm = rel.to_string_lossy().replace('\\', "/");
        if excludes.is_match(&norm) {
            continue;
        }
        if let Some(ref inc) = inc_set
            && !inc.is_match(&norm)
        {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > max_bytes || meta.len() == 0 {
            continue;
        }
        let Ok(raw_bytes) = std::fs::read(entry.path()) else {
            continue;
        };
        // 跳过含 NUL 字节的二进制文件
        if raw_bytes.iter().take(4096).any(|&b| b == 0) {
            continue;
        }
        let Ok(mut text) = String::from_utf8(raw_bytes) else {
            continue;
        };
        if cfg.mask_secrets {
            text = mask_secrets(&text);
        }
        if compress {
            text = compress_source(&text);
        }
        let bytes = text.len();
        let est_tokens = (bytes as f64 / 3.8).ceil() as usize;
        out.push(PackedFile {
            path: norm,
            bytes,
            est_tokens,
            content: text,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn render_bundle(repo: &Path, files: &[PackedFile], fmt: &str) -> String {
    match fmt {
        "json" => {
            let items: Vec<Value> = files
                .iter()
                .map(
                    |f| json!({ "path": f.path, "est_tokens": f.est_tokens, "content": f.content }),
                )
                .collect();
            serde_json::to_string_pretty(
                &json!({ "repo": repo.display().to_string(), "files": items }),
            )
            .unwrap_or_default()
        }
        "markdown" | "md" => {
            let mut s = String::new();
            for f in files {
                let ext = f.path.rsplit('.').next().unwrap_or("");
                s.push_str(&format!(
                    "## `{}` (~{} tok)\n\n```{ext}\n{}\n```\n\n",
                    f.path, f.est_tokens, f.content
                ));
            }
            s
        }
        _ => {
            let mut s = String::from("<repository>\n");
            for f in files {
                s.push_str(&format!(
                    "<file path=\"{}\" est_tokens=\"{}\">\n{}\n</file>\n",
                    f.path.replace('"', "&quot;"),
                    f.est_tokens,
                    f.content
                ));
            }
            s.push_str("</repository>\n");
            s
        }
    }
}

fn paginate_by_tokens(files: &[PackedFile], max_tokens: usize) -> Vec<Vec<PackedFile>> {
    let mut pages = Vec::new();
    let mut cur = Vec::new();
    let mut used = 0usize;
    for f in files {
        if !cur.is_empty() && used + f.est_tokens > max_tokens {
            pages.push(std::mem::take(&mut cur));
            used = 0;
        }
        used += f.est_tokens;
        cur.push(f.clone());
    }
    if !cur.is_empty() {
        pages.push(cur);
    }
    pages
}

fn compress_source(raw: &str) -> String {
    let mut out = Vec::new();
    let mut prev_blank = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("//") && !t.starts_with("///") && !t.starts_with("//!") {
            continue;
        }
        if t.is_empty() {
            if !prev_blank {
                out.push("");
                prev_blank = true;
            }
        } else {
            prev_blank = false;
            out.push(line.trim_end());
        }
    }
    out.join("\n")
}

fn mask_secrets(raw: &str) -> String {
    let s0 = PEM_BLOCK_RE.replace_all(raw, "***REDACTED_PRIVATE_KEY***");
    let s1 = BEARER_RE.replace_all(&s0, "${1}***REDACTED***");
    let s2 = SECRET_KV_RE.replace_all(&s1, |caps: &regex::Captures<'_>| {
        let prefix = &caps[1];
        if let (Some(q1), Some(q2)) = (caps.get(2), caps.get(4)) {
            format!("{prefix}{}***REDACTED***{}", q1.as_str(), q2.as_str())
        } else {
            format!("{prefix}***REDACTED***")
        }
    });
    KEY_TOK_RE.replace_all(&s2, "***REDACTED***").into_owned()
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, String> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        let g = Glob::new(p).map_err(|e| format!("无效 glob `{p}`: {e}"))?;
        b.add(g);
    }
    b.build().map_err(|e| format!("构建 GlobSet 失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn packs_repo_masks_secrets_skips_binary_and_paginates() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("app.rs"),
            "// noisy comment\npub fn main() {}\n\n\nconst K: &str = \"sk-1234567890abcdef1234567890\";\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("blob.bin"), [0u8, 1, 2, 3]).unwrap();

        let cfg = RepoPackConfig::default();
        let files = collect_files(dir.path(), &[], &cfg, true).unwrap();
        assert_eq!(files.len(), 1);
        assert!(!files[0].content.contains("noisy comment"));
        assert!(!files[0].content.contains("sk-1234567890"));
        assert!(files[0].content.contains("***REDACTED***"));

        let xml = render_bundle(dir.path(), &files, "xml");
        assert!(xml.contains("<file path=\"app.rs\""));
    }

    #[test]
    fn masks_pem_unquoted_kv_bearer_and_excludes_secret_files() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(".env"), "API_KEY=plain_env_secret\n").unwrap();
        std::fs::write(dir.path().join(".env.prod"), "SECRET=prod_val\n").unwrap();
        std::fs::write(dir.path().join("priv.pem"), "pemdata").unwrap();
        std::fs::write(dir.path().join("tls.key"), "keydata").unwrap();
        std::fs::write(
            dir.path().join("notes.txt"),
            concat!(
                "API_KEY=unquoted_secret_123\n",
                "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig\n",
                "glpat-1234567890abcdefghijkl\n",
                "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAK\n-----END RSA PRIVATE KEY-----\n"
            ),
        )
        .unwrap();

        let cfg = RepoPackConfig::default();
        let files = collect_files(dir.path(), &[], &cfg, false).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "notes.txt");
        let content = &files[0].content;
        assert!(!content.contains("unquoted_secret_123"), "{content}");
        assert!(!content.contains("eyJhbGciOiJIUzI1NiJ9"), "{content}");
        assert!(!content.contains("glpat-1234567890"), "{content}");
        assert!(!content.contains("MIIEowIBAAK"), "{content}");
        assert!(content.contains("***REDACTED_PRIVATE_KEY***"), "{content}");
    }
}
