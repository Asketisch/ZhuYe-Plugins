//! Plannotator 风格交互式计划/Diff 批注、结构化反馈摘要与离线 HTML 审阅报告导出。

use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::SpecReviewConfig;
use crate::specs::{resolve_safe_subdir, validate_slug};

/// 单条审阅批注。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub target_file: String,
    pub line_start: Option<u64>,
    pub line_end: Option<u64>,
    pub kind: String,
    pub quote: String,
    pub body: String,
    pub replacement: String,
    pub author: String,
    pub status: String,
    pub created_at: String,
}

fn annotations_file(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug: &str,
) -> Result<PathBuf, String> {
    let clean = validate_slug(slug)?;
    Ok(resolve_safe_subdir(repo_root, &cfg.specs_dir)?
        .join(clean)
        .join("annotations.json"))
}

fn load_annotations(path: &Path) -> Vec<Annotation> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_annotations(path: &Path, items: &[Annotation]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(items).map_err(|e| format!("序列化批注失败: {e}"))?;
    atomic_write_bytes(path, &bytes)
}

/// 添加一条行锚点/摘录锚点批注。
#[allow(clippy::too_many_arguments)]
pub fn add_annotation(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug: &str,
    target_file: &str,
    line_start: Option<u64>,
    line_end: Option<u64>,
    kind: &str,
    quote: &str,
    body: &str,
    replacement: &str,
    author: &str,
) -> Result<Annotation, String> {
    if !cfg.allow_writes {
        return Err("插件配置已关闭 allow_writes".to_string());
    }
    let norm_kind = match kind.trim().to_ascii_lowercase().as_str() {
        "approve" | "comment" | "request_changes" | "delete_scope" | "replace" | "question" => {
            kind.trim().to_ascii_lowercase()
        }
        other => {
            return Err(format!(
                "无效批注类型 `{other}`（可选：approve/comment/request_changes/delete_scope/replace/question）"
            ));
        }
    };
    let path = annotations_file(repo_root, cfg, slug)?;
    if !path.parent().is_some_and(Path::is_dir) {
        return Err(format!("未找到规格 `{slug}`（请先调用 spec_create）"));
    }
    let mut items = load_annotations(&path);
    let short_id = Uuid::new_v4().to_string()[..8].to_string();
    let ann = Annotation {
        id: format!("ann-{short_id}"),
        target_file: target_file.trim().to_string(),
        line_start,
        line_end,
        kind: norm_kind,
        quote: quote.trim().to_string(),
        body: body.trim().to_string(),
        replacement: replacement.trim().to_string(),
        author: if author.trim().is_empty() {
            "human".to_string()
        } else {
            author.trim().to_string()
        },
        status: "open".to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    items.push(ann.clone());
    save_annotations(&path, &items)?;
    Ok(ann)
}

/// 列出指定规格的批注。
pub fn list_annotations(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug: &str,
    status_filter: Option<&str>,
) -> Result<Vec<Annotation>, String> {
    let path = annotations_file(repo_root, cfg, slug)?;
    let filter = status_filter.map(|s| s.trim().to_ascii_lowercase());
    Ok(load_annotations(&path)
        .into_iter()
        .filter(|a| {
            filter
                .as_deref()
                .is_none_or(|f| f == "all" || a.status == f)
        })
        .collect())
}

/// 将指定批注标记为 `resolved` 或重新打开。
pub fn resolve_annotation(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug: &str,
    ann_id: &str,
    resolved: bool,
) -> Result<Value, String> {
    if !cfg.allow_writes {
        return Err("插件配置已关闭 allow_writes".to_string());
    }
    let path = annotations_file(repo_root, cfg, slug)?;
    let mut items = load_annotations(&path);
    let Some(item) = items.iter_mut().find(|a| a.id == ann_id.trim()) else {
        return Err(format!("未找到批注 `{ann_id}`"));
    };
    item.status = if resolved { "resolved" } else { "open" }.to_string();
    let updated_id = item.id.clone();
    let updated_status = item.status.clone();
    save_annotations(&path, &items)?;
    Ok(json!({ "slug": slug, "id": updated_id, "status": updated_status }))
}

/// 将未关闭批注导出为可直接回喂 Agent 下一回合的结构化修订指令 Markdown。
pub fn export_feedback_markdown(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug: &str,
) -> Result<String, String> {
    let open = list_annotations(repo_root, cfg, slug, Some("open"))?;
    if open.is_empty() {
        return Ok(format!(
            "# 审阅反馈：{slug}\n\n当前无未处理批注，计划/改动已可推进执行。\n"
        ));
    }
    let mut out = format!(
        "# 审阅反馈：{slug}\n\n以下 {} 条待处理批注请逐条落实后再继续实现：\n\n",
        open.len()
    );
    for (idx, a) in open.iter().enumerate() {
        let loc = match (a.line_start, a.line_end) {
            (Some(s), Some(e)) if e > s => format!("{}:L{s}-L{e}", a.target_file),
            (Some(s), _) => format!("{}:L{s}", a.target_file),
            _ => a.target_file.clone(),
        };
        out.push_str(&format!(
            "## {}. [{}] `{}` (`{}`)\n",
            idx + 1,
            a.kind.to_ascii_uppercase(),
            loc,
            a.id
        ));
        if !a.quote.is_empty() {
            out.push_str(&format!("> {}\n\n", a.quote.replace('\n', "\n> ")));
        }
        out.push_str(&format!("**意见（{}）**：{}\n", a.author, a.body));
        if !a.replacement.is_empty() {
            out.push_str(&format!(
                "\n**建议替换为**：\n```\n{}\n```\n",
                a.replacement
            ));
        }
        out.push('\n');
    }
    Ok(out)
}

/// 导出零外部 CDN、支持明暗自适应的独立本地 HTML 审阅报告。
pub fn export_review_html(
    repo_root: &Path,
    cfg: &SpecReviewConfig,
    slug_raw: &str,
) -> Result<Value, String> {
    if !cfg.allow_writes {
        return Err("插件配置已关闭 allow_writes".to_string());
    }
    let slug = validate_slug(slug_raw)?;
    let spec_dir = resolve_safe_subdir(repo_root, &cfg.specs_dir)?.join(&slug);
    let spec_md = std::fs::read_to_string(spec_dir.join("spec.md")).unwrap_or_default();
    let tasks_md = std::fs::read_to_string(spec_dir.join("tasks.md")).unwrap_or_default();
    let anns = list_annotations(repo_root, cfg, &slug, Some("all"))?;

    let mut cards = String::new();
    for a in &anns {
        let loc = match (a.line_start, a.line_end) {
            (Some(s), Some(e)) if e > s => format!("{}:L{s}-L{e}", a.target_file),
            (Some(s), _) => format!("{}:L{s}", a.target_file),
            _ => a.target_file.clone(),
        };
        let badge_cls = if a.status == "resolved" {
            "resolved"
        } else {
            "open"
        };
        cards.push_str(&format!(
            "<div class=\"ann {badge_cls}\"><div class=\"meta\"><strong>{}</strong> · {} · <code>{}</code> · <span class=\"badge\">{}</span></div>{}<p>{}</p>{}</div>\n",
            esc_html(&a.kind.to_ascii_uppercase()),
            esc_html(&a.author),
            esc_html(&loc),
            esc_html(&a.status),
            if a.quote.is_empty() {
                String::new()
            } else {
                format!("<blockquote>{}</blockquote>", esc_html(&a.quote))
            },
            esc_html(&a.body),
            if a.replacement.is_empty() {
                String::new()
            } else {
                format!("<pre>{}</pre>", esc_html(&a.replacement))
            }
        ));
    }
    if cards.is_empty() {
        cards = "<p class=\"muted\">暂无批注。</p>".to_string();
    }

    let html = format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>Spec Review · {slug}</title>
<style>
:root{{color-scheme:light dark;--bg:#fff;--fg:#18181b;--card:#f4f4f5;--border:#e4e4e7;--accent:#2563eb}}
@media(prefers-color-scheme:dark){{:root{{--bg:#09090b;--fg:#f4f4f5;--card:#18181b;--border:#27272a;--accent:#60a5fa}}}}
body{{font-family:system-ui,-apple-system,sans-serif;background:var(--bg);color:var(--fg);max-width:980px;margin:2rem auto;padding:0 1.25rem;line-height:1.6}}
pre,blockquote{{background:var(--card);border:1px solid var(--border);border-radius:8px;padding:.75rem;overflow:auto;white-space:pre-wrap}}
.ann{{background:var(--card);border:1px solid var(--border);border-left:4px solid var(--accent);border-radius:8px;padding:.8rem 1rem;margin:.75rem 0}}
.ann.resolved{{opacity:.65;border-left-color:#16a34a}}.badge{{font-size:.75rem;padding:.1rem .45rem;border:1px solid var(--border);border-radius:999px}}.muted{{opacity:.7}}
</style></head><body>
<h1>Spec Review：{slug}</h1><p class=\"muted\">生成时间：{}</p>
<h2>规格正文（spec.md）</h2><pre>{}</pre>
<h2>任务清单（tasks.md）</h2><pre>{}</pre>
<h2>审阅批注（{} 条）</h2>{cards}
</body></html>\n",
        Utc::now().to_rfc3339(),
        esc_html(&spec_md),
        esc_html(&tasks_md),
        anns.len(),
        slug = esc_html(&slug)
    );

    let out_dir = resolve_safe_subdir(repo_root, &cfg.export_dir)?;
    let out_path = out_dir.join(format!("{slug}-review.html"));
    atomic_write_bytes(&out_path, html.as_bytes())?;
    Ok(json!({
        "slug": slug,
        "output_path": out_path.display().to_string(),
        "annotations": anns.len(),
        "bytes": html.len(),
    }))
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
