//! 本地 Git 远端解析（GitHub/GitLab 识别）与离线 Conventional Commits Changelog 生成。

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DetectedRepo {
    pub provider: String,
    pub host: String,
    pub repo_slug: String,
    pub remote_url: String,
    pub current_branch: String,
}

pub fn parse_remote_slug(url: &str) -> Option<(String, String, String)> {
    let trimmed = url.trim().trim_end_matches(".git");
    if let Some(rest) = trimmed.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        let provider = infer_provider(host);
        return Some((
            provider,
            host.to_string(),
            path.trim_start_matches('/').to_string(),
        ));
    }
    if let Some(after_scheme) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://git@"))
    {
        let (host, path) = after_scheme.split_once('/')?;
        let clean_host = host.split('@').next_back().unwrap_or(host);
        let provider = infer_provider(clean_host);
        return Some((
            provider,
            clean_host.to_string(),
            path.trim_start_matches('/').to_string(),
        ));
    }
    None
}

fn infer_provider(host: &str) -> String {
    let lower = host.to_ascii_lowercase();
    if lower.contains("gitlab") {
        "gitlab".to_string()
    } else {
        "github".to_string()
    }
}

pub fn detect_forge_repo(root: &Path) -> Result<DetectedRepo, String> {
    let branch = run_git(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "HEAD".to_string());
    let remotes_raw = run_git(root, &["remote", "-v"])?;
    for preferred in ["origin", "upstream", ""] {
        for line in remotes_raw.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 2 {
                continue;
            }
            if !preferred.is_empty() && parts[0] != preferred {
                continue;
            }
            if let Some((provider, host, slug)) = parse_remote_slug(parts[1]) {
                return Ok(DetectedRepo {
                    provider,
                    host,
                    repo_slug: slug,
                    remote_url: parts[1].to_string(),
                    current_branch: branch,
                });
            }
        }
    }
    Err(format!(
        "未在 `{}` 中检测到有效的 GitHub/GitLab remote",
        root.display()
    ))
}

pub fn generate_release_notes(
    root: &Path,
    from_ref: Option<&str>,
    to_ref: &str,
) -> Result<Value, String> {
    let resolved_from = match from_ref.filter(|s| !s.trim().is_empty()) {
        Some(r) => {
            validate_git_ref(r)?;
            Some(r.to_string())
        }
        None => run_git(root, &["describe", "--tags", "--abbrev=0"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    };
    validate_git_ref(to_ref)?;

    let range = match &resolved_from {
        Some(from) => format!("{from}..{to_ref}"),
        None => to_ref.to_string(),
    };

    let log_out = run_git(
        root,
        &[
            "log",
            "--no-merges",
            "--pretty=format:%h%x1f%an%x1f%aI%x1f%s",
            "--end-of-options",
            &range,
            "--",
        ],
    )?;

    let cc_re = Regex::new(r"^([a-zA-Z]+)(?:\(([^)]+)\))?(!)?:\s*(.+)$")
        .map_err(|e| format!("编译提交正则失败: {e}"))?;
    let mut grouped: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut breaking: Vec<String> = Vec::new();
    let mut total_commits = 0_usize;

    for line in log_out.lines() {
        let fields: Vec<&str> = line.split('\u{1f}').collect();
        if fields.len() < 4 {
            continue;
        }
        total_commits += 1;
        let hash = fields[0];
        let author = fields[1];
        let subject = fields[3].trim();

        if let Some(cap) = cc_re.captures(subject) {
            let kind = cap[1].to_ascii_lowercase();
            let scope = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            let is_breaking = cap.get(3).is_some();
            let desc = &cap[4];
            let entry = if scope.is_empty() {
                format!("- {desc} (`{hash}`, @{author})")
            } else {
                format!("- **{scope}**: {desc} (`{hash}`, @{author})")
            };
            if is_breaking {
                breaking.push(entry.clone());
            }
            let section = match kind.as_str() {
                "feat" => "Features",
                "fix" => "Bug Fixes",
                "perf" => "Performance",
                "refactor" => "Refactoring",
                "docs" => "Documentation",
                "test" | "tests" => "Tests",
                "ci" | "build" | "chore" => "Build & CI",
                _ => "Other Changes",
            };
            grouped.entry(section).or_default().push(entry);
        } else {
            grouped
                .entry("Other Changes")
                .or_default()
                .push(format!("- {subject} (`{hash}`, @{author})"));
        }
    }

    let mut md = format!("# Release Notes ({range})\n\n共收录 {total_commits} 条非合并提交。\n");
    if !breaking.is_empty() {
        md.push_str("\n## Breaking Changes\n");
        for item in &breaking {
            md.push_str(item);
            md.push('\n');
        }
    }
    for section in [
        "Features",
        "Bug Fixes",
        "Performance",
        "Refactoring",
        "Documentation",
        "Tests",
        "Build & CI",
        "Other Changes",
    ] {
        if let Some(items) = grouped.get(section) {
            md.push_str(&format!("\n## {section}\n"));
            for item in items {
                md.push_str(item);
                md.push('\n');
            }
        }
    }

    Ok(json!({
        "range": range,
        "fromRef": resolved_from,
        "toRef": to_ref,
        "totalCommits": total_commits,
        "breakingCount": breaking.len(),
        "markdown": md,
    }))
}

fn validate_git_ref(r: &str) -> Result<(), String> {
    if r.is_empty() || r.starts_with('-') || r.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("无效的 Git ref：`{r}`"));
    }
    Ok(())
}

fn run_git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("执行 git 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_and_https_remotes() {
        assert_eq!(
            parse_remote_slug("git@github.com:Asketisch/ZhuYe-Plugins.git"),
            Some((
                "github".to_string(),
                "github.com".to_string(),
                "Asketisch/ZhuYe-Plugins".to_string()
            ))
        );
        assert_eq!(
            parse_remote_slug("https://gitlab.example.com/team/sub/repo.git"),
            Some((
                "gitlab".to_string(),
                "gitlab.example.com".to_string(),
                "team/sub/repo".to_string()
            ))
        );
    }

    #[test]
    fn generates_conventional_changelog_from_temp_repo() {
        let dir = tempfile::tempdir().expect("tempdir");
        run_git(dir.path(), &["init"]).expect("init");
        run_git(dir.path(), &["config", "user.email", "ci@example.com"]).expect("email");
        run_git(dir.path(), &["config", "user.name", "CI"]).expect("name");
        std::fs::write(dir.path().join("a.txt"), "1").expect("w1");
        run_git(dir.path(), &["add", "."]).expect("add");
        run_git(dir.path(), &["commit", "-m", "feat(core): initial feature"]).expect("c1");
        run_git(dir.path(), &["tag", "v0.1.0"]).expect("tag");

        std::fs::write(dir.path().join("a.txt"), "2").expect("w2");
        run_git(dir.path(), &["add", "."]).expect("add2");
        run_git(dir.path(), &["commit", "-m", "fix!: drop legacy flag"]).expect("c2");

        let notes = generate_release_notes(dir.path(), Some("v0.1.0"), "HEAD").expect("notes");
        assert_eq!(notes["totalCommits"].as_u64(), Some(1));
        assert_eq!(notes["breakingCount"].as_u64(), Some(1));
        let md = notes["markdown"].as_str().expect("md");
        assert!(md.contains("drop legacy flag"));
    }
}
