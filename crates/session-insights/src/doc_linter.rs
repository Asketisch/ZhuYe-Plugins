//! 上下文工程规范检查：`AGENTS.md` / `CLAUDE.md` / `SKILL.md` / `commands/*.md` / `plugin.toml` 链接、体积预算、Frontmatter 与版本一致性审计。

use std::path::Path;

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::config::SessionConfig;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextDocFinding {
    pub severity: String,
    pub file: String,
    pub rule: String,
    pub message: String,
}

pub fn lint_workspace_context_docs(root: &Path, cfg: &SessionConfig) -> Result<Value, String> {
    if !root.exists() || !root.is_dir() {
        return Err(format!("工作区目录不存在: {}", root.display()));
    }
    let link_re =
        Regex::new(r"\[[^\]]+\]\(([^)\s]+)\)").map_err(|e| format!("编译链接正则失败: {e}"))?;

    let mut checked_files = 0_usize;
    let mut findings: Vec<ContextDocFinding> = Vec::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                "target" | "node_modules" | ".git" | "dist" | "build" | ".venv"
            )
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string();

        if file_name == "AGENTS.md" || file_name == "CLAUDE.md" {
            checked_files += 1;
            check_markdown_links_and_budget(
                root,
                path,
                &rel,
                cfg.agents_budget_kb * 1024,
                &link_re,
                &mut findings,
            );
        } else if file_name == "SKILL.md" {
            checked_files += 1;
            check_skill_frontmatter_and_lines(
                root,
                path,
                &rel,
                cfg.skill_budget_lines,
                &link_re,
                &mut findings,
            );
        } else if file_name == "plugin.toml" {
            checked_files += 1;
            check_plugin_manifest(root, path, &rel, &mut findings);
        }
    }

    let error_count = findings.iter().filter(|f| f.severity == "error").count();
    let warn_count = findings.iter().filter(|f| f.severity == "warning").count();

    Ok(json!({
        "root": root.display().to_string(),
        "checkedFiles": checked_files,
        "errorCount": error_count,
        "warningCount": warn_count,
        "findings": findings,
    }))
}

fn check_markdown_links_and_budget(
    _root: &Path,
    path: &Path,
    rel: &str,
    max_bytes: usize,
    link_re: &Regex,
    findings: &mut Vec<ContextDocFinding>,
) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    if content.len() > max_bytes {
        findings.push(ContextDocFinding {
            severity: "warning".to_string(),
            file: rel.to_string(),
            rule: "doc-byte-budget".to_string(),
            message: format!(
                "文档体积 {} 字节超出建议上限 {} 字节，建议拆分为按需披露子文档",
                content.len(),
                max_bytes
            ),
        });
    }
    check_relative_links(path, rel, &content, link_re, findings);
}

fn check_skill_frontmatter_and_lines(
    _root: &Path,
    path: &Path,
    rel: &str,
    max_lines: usize,
    link_re: &Regex,
    findings: &mut Vec<ContextDocFinding>,
) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    let line_count = content.lines().count();
    if line_count > max_lines {
        findings.push(ContextDocFinding {
            severity: "warning".to_string(),
            file: rel.to_string(),
            rule: "skill-line-budget".to_string(),
            message: format!(
                "SKILL.md 共 {line_count} 行，超出 {max_lines} 行预算，建议精简示例到 references/",
            ),
        });
    }
    if !content.starts_with("---") {
        findings.push(ContextDocFinding {
            severity: "error".to_string(),
            file: rel.to_string(),
            rule: "skill-frontmatter-missing".to_string(),
            message: "SKILL.md 缺少 YAML frontmatter 头部（---）".to_string(),
        });
    } else if let Some(end_idx) = content[3..].find("\n---") {
        let fm = &content[3..3 + end_idx];
        if !fm.contains("name:") {
            findings.push(ContextDocFinding {
                severity: "error".to_string(),
                file: rel.to_string(),
                rule: "skill-frontmatter-name".to_string(),
                message: "SKILL.md frontmatter 缺少 `name:` 字段".to_string(),
            });
        }
        if !fm.contains("description:") {
            findings.push(ContextDocFinding {
                severity: "error".to_string(),
                file: rel.to_string(),
                rule: "skill-frontmatter-description".to_string(),
                message: "SKILL.md frontmatter 缺少 `description:` 字段".to_string(),
            });
        }
    }
    check_relative_links(path, rel, &content, link_re, findings);
}

fn check_relative_links(
    doc_path: &Path,
    rel: &str,
    content: &str,
    link_re: &Regex,
    findings: &mut Vec<ContextDocFinding>,
) {
    let Some(parent) = doc_path.parent() else {
        return;
    };
    for cap in link_re.captures_iter(content) {
        let raw_target = &cap[1];
        if raw_target.starts_with("http://")
            || raw_target.starts_with("https://")
            || raw_target.starts_with("mailto:")
            || raw_target.starts_with('#')
            || raw_target.starts_with("file://")
            || raw_target.contains('<')
        {
            continue;
        }
        let clean = raw_target.split('#').next().unwrap_or(raw_target);
        if clean.is_empty() {
            continue;
        }
        let resolved = parent.join(clean);
        if !resolved.exists() {
            findings.push(ContextDocFinding {
                severity: "error".to_string(),
                file: rel.to_string(),
                rule: "broken-relative-link".to_string(),
                message: format!("引用路径不存在: `{raw_target}`"),
            });
        }
    }
}

fn check_plugin_manifest(
    root: &Path,
    path: &Path,
    rel: &str,
    findings: &mut Vec<ContextDocFinding>,
) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return;
    };
    let val: toml::Value = match raw.parse() {
        Ok(v) => v,
        Err(e) => {
            findings.push(ContextDocFinding {
                severity: "error".to_string(),
                file: rel.to_string(),
                rule: "plugin-toml-parse".to_string(),
                message: format!("plugin.toml 解析失败: {e}"),
            });
            return;
        }
    };
    let name = val.get("name").and_then(toml::Value::as_str).unwrap_or("");
    let version = val
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    if name.is_empty() || version.is_empty() {
        findings.push(ContextDocFinding {
            severity: "error".to_string(),
            file: rel.to_string(),
            rule: "plugin-required-fields".to_string(),
            message: "plugin.toml 缺少 `name` 或 `version`".to_string(),
        });
        return;
    }

    let sibling_cargo = root.join("crates").join(name).join("Cargo.toml");
    if sibling_cargo.is_file()
        && let Ok(cargo_raw) = std::fs::read_to_string(&sibling_cargo)
        && let Ok(cargo_val) = cargo_raw.parse::<toml::Value>()
        && let Some(cargo_ver) = cargo_val
            .get("package")
            .and_then(|p| p.get("version"))
            .and_then(toml::Value::as_str)
        && cargo_ver != version
    {
        findings.push(ContextDocFinding {
            severity: "error".to_string(),
            file: rel.to_string(),
            rule: "plugin-version-drift".to_string(),
            message: format!(
                "版本不一致：plugin.toml 为 `{version}`，crates/{name}/Cargo.toml 为 `{cargo_ver}`"
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_broken_links_and_missing_frontmatter() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("AGENTS.md"),
            "详见 [缺失文档](docs/missing.md)\n",
        )
        .expect("agents");
        std::fs::create_dir_all(dir.path().join("skills/demo")).expect("mkdir");
        std::fs::write(
            dir.path().join("skills/demo/SKILL.md"),
            "# Forgot frontmatter\n",
        )
        .expect("skill");

        let report =
            lint_workspace_context_docs(dir.path(), &SessionConfig::default()).expect("lint");
        assert_eq!(report["checkedFiles"].as_u64(), Some(2));
        assert_eq!(report["errorCount"].as_u64(), Some(2));
    }
}
