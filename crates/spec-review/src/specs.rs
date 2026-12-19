//! SDD（规格驱动开发）文档包生命周期、需求↔任务可追溯性检查与 ADR 管理。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use serde_json::{Value, json};
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::SpecReviewConfig;

static REQ_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(REQ-\d+)\b").expect("req regex"));
static TASK_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-\s*\[([ xX~!])\]\s*(T-\d+)(.*)$").expect("task line regex"));

/// 校验并返回仓库内安全子目录。
pub fn resolve_safe_subdir(repo_root: &Path, rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains("..") {
        return Err(format!("安全限制：目录必须为仓库内安全相对路径: `{rel}`"));
    }
    Ok(repo_root.join(trimmed))
}

/// 校验并规范化 slug（避免路径穿越）。
pub fn validate_slug(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "无效 slug `{raw}`：仅允许小写字母、数字、`-` 与 `_`"
        ));
    }
    Ok(s)
}

/// 创建一套新的 SDD 规格包（`spec.md`、`design.md`、`tasks.md`、`decisions.md`、`annotations.json`）。
#[allow(clippy::too_many_arguments)]
pub fn create_spec(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug_raw: &str,
    title: &str,
    summary: &str,
    requirements: &[String],
    non_goals: &[String],
    acceptance: &[String],
) -> Result<Value, String> {
    if !cfg.allow_writes {
        return Err("插件配置已关闭 allow_writes".to_string());
    }
    let slug = validate_slug(slug_raw)?;
    let spec_dir = resolve_safe_subdir(repo_root, &cfg.specs_dir)?.join(&slug);
    if spec_dir.exists() {
        return Err(format!("规格 `{slug}` 已存在: {}", spec_dir.display()));
    }
    std::fs::create_dir_all(&spec_dir)
        .map_err(|e| format!("创建规格目录 {} 失败: {e}", spec_dir.display()))?;

    let reqs = if requirements.is_empty() {
        vec!["明确核心功能需求".to_string()]
    } else {
        requirements.to_vec()
    };

    let mut spec_md = format!(
        "# 规格：{title}\n\n> Slug：`{slug}` · 创建时间：`{}`\n\n## 背景与目标\n\n{summary}\n\n## 需求清单\n\n",
        Utc::now().to_rfc3339()
    );
    let mut tasks_md = format!(
        "# 任务清单：{title}\n\n> 状态标记：`[ ]` 待办 · `[~]` 进行中 · `[x]` 完成 · `[!]` 阻塞\n\n"
    );
    for (i, req) in reqs.iter().enumerate() {
        let rid = format!("REQ-{}", i + 1);
        let tid = format!("T-{}", i + 1);
        spec_md.push_str(&format!("- **{rid}**：{req}\n"));
        tasks_md.push_str(&format!("- [ ] {tid} [{rid}]: 实现 {req}\n"));
    }
    spec_md.push_str("\n## 非目标（Non-Goals）\n\n");
    if non_goals.is_empty() {
        spec_md.push_str("- _暂未指定_\n");
    } else {
        for ng in non_goals {
            spec_md.push_str(&format!("- {ng}\n"));
        }
    }
    spec_md.push_str("\n## 验收标准\n\n");
    if acceptance.is_empty() {
        spec_md.push_str("- [ ] 所有 `REQ-*` 均被至少一个已完成 `T-*` 任务覆盖并附测试证据\n");
    } else {
        for ac in acceptance {
            spec_md.push_str(&format!("- [ ] {ac}\n"));
        }
    }

    let design_md = format!(
        "# 设计方案：{title}\n\n## 架构与模块边界\n\n_在此描述最小改动方案、数据结构与接口契约。_\n\n## 风险与回滚\n\n_描述潜在回归面与验证方式。_\n"
    );
    let decisions_md =
        format!("# 架构决策记录（ADR）：{title}\n\n_使用 `spec_add_adr` 追加决策条目。_\n");

    atomic_write_bytes(&spec_dir.join("spec.md"), spec_md.as_bytes())?;
    atomic_write_bytes(&spec_dir.join("design.md"), design_md.as_bytes())?;
    atomic_write_bytes(&spec_dir.join("tasks.md"), tasks_md.as_bytes())?;
    atomic_write_bytes(&spec_dir.join("decisions.md"), decisions_md.as_bytes())?;
    atomic_write_bytes(&spec_dir.join("annotations.json"), b"[]\n")?;

    Ok(json!({
        "slug": slug,
        "spec_dir": spec_dir.display().to_string(),
        "requirements_count": reqs.len(),
        "files": ["spec.md", "design.md", "tasks.md", "decisions.md", "annotations.json"],
    }))
}

/// 列出仓库内全部 SDD 规格及其完成进度。
pub fn list_specs(repo_root: &Path, cfg: &SpecReviewConfig) -> Result<Value, String> {
    let base = resolve_safe_subdir(repo_root, &cfg.specs_dir)?;
    if !base.is_dir() {
        return Ok(json!({ "specs_dir": base.display().to_string(), "count": 0, "specs": [] }));
    }
    let mut specs = Vec::new();
    let rd = std::fs::read_dir(&base).map_err(|e| format!("读取 {} 失败: {e}", base.display()))?;
    for entry in rd.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let slug = entry.file_name().to_string_lossy().into_owned();
        if let Ok(st) = spec_status(repo_root, cfg, &slug) {
            specs.push(st);
        }
    }
    specs.sort_by(|a, b| a["slug"].as_str().cmp(&b["slug"].as_str()));
    Ok(json!({ "specs_dir": base.display().to_string(), "count": specs.len(), "specs": specs }))
}

/// 计算某个规格的需求↔任务可追溯性与完成状态。
pub fn spec_status(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug_raw: &str,
) -> Result<Value, String> {
    let slug = validate_slug(slug_raw)?;
    let spec_dir = resolve_safe_subdir(repo_root, &cfg.specs_dir)?.join(&slug);
    if !spec_dir.is_dir() {
        return Err(format!("未找到规格 `{slug}`"));
    }
    let spec_txt = std::fs::read_to_string(spec_dir.join("spec.md")).unwrap_or_default();
    let tasks_txt = std::fs::read_to_string(spec_dir.join("tasks.md")).unwrap_or_default();
    let ann_txt =
        std::fs::read_to_string(spec_dir.join("annotations.json")).unwrap_or_else(|_| "[]".into());
    let anns: Vec<Value> = serde_json::from_str(&ann_txt).unwrap_or_default();
    let open_anns = anns
        .iter()
        .filter(|a| a.get("status").and_then(Value::as_str) != Some("resolved"))
        .count();

    let mut reqs: BTreeSet<String> = BTreeSet::new();
    for cap in REQ_RE.captures_iter(&spec_txt) {
        reqs.insert(cap[1].to_string());
    }

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut covered_reqs: BTreeSet<String> = BTreeSet::new();
    let mut tasks = Vec::new();
    for line in tasks_txt.lines() {
        let Some(cap) = TASK_LINE_RE.captures(line.trim()) else {
            continue;
        };
        let status = match &cap[1] {
            "x" | "X" => "done",
            "~" => "in_progress",
            "!" => "blocked",
            _ => "todo",
        };
        let tid = cap[2].to_string();
        let rest = cap[3].trim().to_string();
        for rc in REQ_RE.captures_iter(&rest) {
            covered_reqs.insert(rc[1].to_string());
        }
        *counts.entry(status).or_default() += 1;
        tasks.push(json!({ "id": tid, "status": status, "text": rest }));
    }

    let uncovered_reqs: Vec<String> = reqs.difference(&covered_reqs).cloned().collect();
    let total_tasks = tasks.len();
    let done_tasks = *counts.get("done").unwrap_or(&0);
    let progress_pct = if total_tasks > 0 {
        ((done_tasks as f64 / total_tasks as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    Ok(json!({
        "slug": slug,
        "spec_dir": spec_dir.display().to_string(),
        "requirements": reqs.into_iter().collect::<Vec<_>>(),
        "uncovered_requirements": uncovered_reqs,
        "total_tasks": total_tasks,
        "done_tasks": done_tasks,
        "task_counts": counts,
        "progress_pct": progress_pct,
        "open_annotations": open_anns,
        "tasks": tasks,
    }))
}

/// 更新 `tasks.md` 中指定任务（如 `T-1`）的状态。
pub fn update_task_status(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug_raw: &str,
    task_id: &str,
    new_status: &str,
) -> Result<Value, String> {
    if !cfg.allow_writes {
        return Err("插件配置已关闭 allow_writes".to_string());
    }
    let slug = validate_slug(slug_raw)?;
    let path = resolve_safe_subdir(repo_root, &cfg.specs_dir)?
        .join(&slug)
        .join("tasks.md");
    let content =
        std::fs::read_to_string(&path).map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
    let marker = match new_status.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" => 'x',
        "in_progress" | "doing" => '~',
        "blocked" => '!',
        "todo" | "pending" => ' ',
        other => {
            return Err(format!(
                "无效任务状态 `{other}`（可选：todo/in_progress/done/blocked）"
            ));
        }
    };
    let needle = task_id.trim();
    let mut found = false;
    let updated_lines: Vec<String> = content
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if let Some(cap) = TASK_LINE_RE.captures(trimmed)
                && &cap[2] == needle
            {
                found = true;
                format!("- [{marker}] {}{}", &cap[2], &cap[3])
            } else {
                line.to_string()
            }
        })
        .collect();
    if !found {
        return Err(format!("未在 `{slug}/tasks.md` 找到任务 `{needle}`"));
    }
    let mut out = updated_lines.join("\n");
    out.push('\n');
    atomic_write_bytes(&path, out.as_bytes())?;
    Ok(json!({ "slug": slug, "task_id": needle, "status": new_status }))
}

/// 向 `decisions.md` 追加一条 ADR 架构决策记录。
#[allow(clippy::too_many_arguments)]
pub fn add_adr(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug_raw: &str,
    title: &str,
    status: &str,
    context: &str,
    decision: &str,
    consequences: &str,
) -> Result<Value, String> {
    if !cfg.allow_writes {
        return Err("插件配置已关闭 allow_writes".to_string());
    }
    let slug = validate_slug(slug_raw)?;
    let path = resolve_safe_subdir(repo_root, &cfg.specs_dir)?
        .join(&slug)
        .join("decisions.md");
    let mut content =
        std::fs::read_to_string(&path).map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
    let next_num = content.matches("\n## ADR-").count() + 1;
    let adr_id = format!("ADR-{next_num:03}");
    let entry = format!(
        "\n## {adr_id}：{title}\n\n- **状态**：{status}\n- **日期**：{}\n- **背景**：{context}\n- **决策**：{decision}\n- **后果与权衡**：{consequences}\n",
        Utc::now().format("%Y-%m-%d")
    );
    content.push_str(&entry);
    atomic_write_bytes(&path, content.as_bytes())?;
    Ok(json!({ "slug": slug, "adr_id": adr_id, "status": status }))
}
