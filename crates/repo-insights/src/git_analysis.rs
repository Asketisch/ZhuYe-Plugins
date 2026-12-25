//! Git 变更热点排名、Diff 风险分类与带原子备份的 Dry-Run 批量 Codemod。

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Command;

use chrono::Utc;
use globset::{Glob, GlobSetBuilder};
use regex::Regex;
use serde_json::{Value, json};
use zhuye_plugin_mcp::{atomic_write_bytes, zhuye_home_dir};

use crate::config::RepoConfig;
use crate::metrics::collect_repo_files;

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
        .map_err(|e| format!("无法执行 git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "git {} 失败: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// 统计近期 Git 变更频次与文件规模结合的维护热点排行。
pub fn compute_git_hotspots(root: &Path, days: u64, top_n: usize) -> Result<Value, String> {
    let since_arg = format!("--since={days} days ago");
    let log = run_git(root, &["log", &since_arg, "--name-only", "--format="])?;
    let mut churn: HashMap<String, usize> = HashMap::new();
    for line in log.lines() {
        let f = line.trim();
        if !f.is_empty() {
            *churn.entry(f.to_string()).or_insert(0) += 1;
        }
    }

    let mut ranked: Vec<(usize, usize, String)> = churn
        .into_iter()
        .map(|(file, commits)| {
            let lines = std::fs::read_to_string(root.join(&file))
                .map(|s| s.lines().count())
                .unwrap_or(0);
            let score = commits.saturating_mul(lines.max(1));
            (score, commits, format!("{file}\t{lines}"))
        })
        .collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    ranked.truncate(top_n);

    let items: Vec<Value> = ranked
        .into_iter()
        .map(|(score, commits, meta)| {
            let (file, lines_s) = meta.split_once('\t').unwrap_or((&meta, "0"));
            json!({
                "file": file,
                "commits": commits,
                "currentLines": lines_s.parse::<usize>().unwrap_or(0),
                "hotspotScore": score,
            })
        })
        .collect();

    Ok(json!({
        "root": root.display().to_string(),
        "lookbackDays": days,
        "hotspotCount": items.len(),
        "hotspots": items,
    }))
}

/// 分析当前工作区或指定 ref 区间 `git diff` 的风险面与测试覆盖平衡度。
pub fn analyze_diff_risk(
    root: &Path,
    base_ref: Option<&str>,
    staged: bool,
) -> Result<Value, String> {
    let mut args = vec!["diff", "--numstat"];
    if staged {
        args.push("--cached");
    } else if let Some(b) = base_ref {
        validate_git_ref(b)?;
        // 阻断以 `-` 开头或含空白/控制字符的 ref 被 git 解析为选项或路径。
        args.push("--end-of-options");
        args.push(b);
        args.push("--");
    }
    let numstat = run_git(root, &args)?;

    let mut domain_hits: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let mut src_files = 0usize;
    let mut test_files = 0usize;
    let mut total_add = 0usize;
    let mut total_del = 0usize;
    let mut changed_files = Vec::new();

    for line in numstat.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 {
            continue;
        }
        let add: usize = parts[0].parse().unwrap_or(0);
        let del: usize = parts[1].parse().unwrap_or(0);
        let path = parts[2].to_string();
        total_add += add;
        total_del += del;

        let lower = path.to_ascii_lowercase();
        let is_test = lower.contains("test") || lower.contains("spec");
        if is_test {
            test_files += 1;
        } else if lower.ends_with(".rs")
            || lower.ends_with(".ts")
            || lower.ends_with(".tsx")
            || lower.ends_with(".js")
            || lower.ends_with(".py")
            || lower.ends_with(".go")
        {
            src_files += 1;
        }

        if lower.contains(".github/workflows/") {
            domain_hits
                .entry("ci-workflows")
                .or_default()
                .push(path.clone());
        }
        if lower.contains("auth")
            || lower.contains("secret")
            || lower.contains("sandbox")
            || lower.contains("permission")
        {
            domain_hits
                .entry("security-auth")
                .or_default()
                .push(path.clone());
        }
        if lower.contains("migration") || lower.ends_with(".sql") {
            domain_hits
                .entry("database-migrations")
                .or_default()
                .push(path.clone());
        }
        if lower.ends_with("cargo.toml")
            || lower.ends_with("cargo.lock")
            || lower.ends_with("package.json")
            || lower.ends_with("package-lock.json")
        {
            domain_hits
                .entry("dependencies")
                .or_default()
                .push(path.clone());
        }
        changed_files.push(json!({ "path": path, "additions": add, "deletions": del }));
    }

    let mut warnings = Vec::new();
    if src_files >= 3 && test_files == 0 {
        warnings.push("修改了 >=3 个源码文件但本次 diff 中未见测试文件改动");
    }
    if total_add + total_del > 1200 {
        warnings.push("单次变更体量较大（>1200 行），建议拆分或分步审阅");
    }
    if domain_hits.contains_key("ci-workflows") {
        warnings.push("触及 CI/发布工作流文件，建议关注触发器与权限边界");
    }

    Ok(json!({
        "root": root.display().to_string(),
        "changedFileCount": changed_files.len(),
        "additions": total_add,
        "deletions": total_del,
        "sourceFilesChanged": src_files,
        "testFilesChanged": test_files,
        "riskDomains": domain_hits,
        "warnings": warnings,
        "files": changed_files,
    }))
}

/// 批量正则重构：默认 `dry_run = true` 输出变更预览，启用后带原子备份写入。
pub fn run_codemod(
    root: &Path,
    cfg: &RepoConfig,
    find_regex: &str,
    replace_with: &str,
    include_glob: Option<&str>,
    dry_run: bool,
) -> Result<Value, String> {
    if !dry_run && !cfg.allow_codemod_apply {
        return Err(
            "安全限制：repo_codemod 在 allow_codemod_apply = false 时只允许 dry_run = true 预览。\
             请在 [plugins.config.repo-insights] 开启 allow_codemod_apply = true 后再应用修改。"
                .to_string(),
        );
    }
    let re = Regex::new(find_regex).map_err(|e| format!("无效查找正则 `{find_regex}`: {e}"))?;
    let include_set = if let Some(pat) = include_glob {
        let mut b = GlobSetBuilder::new();
        for sub in pat.split(',') {
            let t = sub.trim();
            if !t.is_empty() {
                let g = Glob::new(t).map_err(|e| format!("无效 glob `{t}`: {e}"))?;
                b.add(g);
            }
        }
        Some(b.build().map_err(|e| e.to_string())?)
    } else {
        None
    };

    let backup_dir = if !dry_run {
        let d = zhuye_home_dir()
            .join("repo-insights")
            .join("backups")
            .join(format!(
                "{}-{}",
                Utc::now().format("%Y%m%dT%H%M%S"),
                &uuid::Uuid::new_v4().to_string()[..8]
            ));
        Some(d)
    } else {
        None
    };

    let mut matched_files = Vec::new();
    let mut total_replacements = 0usize;

    for path in collect_repo_files(root, cfg) {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(gs) = &include_set
            && !gs.is_match(&rel)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let count = re.find_iter(&text).count();
        if count == 0 {
            continue;
        }
        let updated = re.replace_all(&text, replace_with).into_owned();
        total_replacements += count;

        let sample_diff = build_compact_diff(&text, &updated, 8);
        if let Some(bdir) = &backup_dir {
            atomic_write_bytes(&bdir.join(&rel), text.as_bytes())?;
            atomic_write_bytes(&path, updated.as_bytes())?;
        }
        matched_files.push(json!({
            "file": rel,
            "replacements": count,
            "preview": sample_diff,
        }));
    }

    Ok(json!({
        "dryRun": dry_run,
        "backupDir": backup_dir.map(|p| p.display().to_string()),
        "matchedFileCount": matched_files.len(),
        "totalReplacements": total_replacements,
        "files": matched_files,
    }))
}

fn build_compact_diff(before: &str, after: &str, max_hunks: usize) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, (a, b)) in before.lines().zip(after.lines()).enumerate() {
        if a != b {
            out.push(format!("L{}: - {a} | + {b}", idx + 1));
            if out.len() >= max_hunks {
                break;
            }
        }
    }
    out
}
