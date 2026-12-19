//! `zhuye_task_board` —— 项目级持久化 Kanban 任务看板 MCP 插件。

pub mod config;

use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, err_text, mutating_tool, ok_json, ok_text, opt_bool, opt_str, opt_str_vec,
    readonly_tool, req_str, resolve_path,
};

use crate::config::BoardConfig;

pub const COLUMNS: &[&str] = &[
    "backlog",
    "todo",
    "in_progress",
    "review",
    "done",
    "blocked",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardCard {
    pub id: String,
    pub title: String,
    pub description: String,
    pub column: String,
    pub priority: String, // p0 | p1 | p2 | p3
    pub assignee: String,
    pub labels: Vec<String>,
    pub depends_on: Vec<String>,
    pub review_required: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardState {
    pub next_id: u64,
    pub cards: Vec<BoardCard>,
}

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "board_add_card",
                "在项目 Kanban 看板（`.zhuye/board/board.json`）新建任务卡片，支持优先级、依赖阻塞与人工审阅门。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "title": { "type": "string" },
                        "description": { "type": "string", "default": "" },
                        "column": { "type": "string", "enum": ["backlog", "todo", "in_progress", "review", "done", "blocked"], "default": "todo" },
                        "priority": { "type": "string", "enum": ["p0", "p1", "p2", "p3"], "default": "p2" },
                        "assignee": { "type": "string", "default": "" },
                        "labels": { "type": "array", "items": { "type": "string" } },
                        "depends_on": { "type": "array", "items": { "type": "string" } },
                        "review_required": { "type": "boolean", "default": false }
                    },
                    "required": ["repo_path", "title"]
                }),
                false
            ),
            mutating_tool(
                "board_move_card",
                "流转任务卡片到目标列（自动校验未完成的 depends_on 依赖阻塞与 WIP 限制提醒）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "id": { "type": "string" },
                        "column": { "type": "string", "enum": ["backlog", "todo", "in_progress", "review", "done", "blocked"] },
                        "assignee": { "type": "string" },
                        "force": { "type": "boolean", "default": false }
                    },
                    "required": ["repo_path", "id", "column"]
                }),
                false
            ),
            readonly_tool(
                "board_list",
                "按列/标签/负责人查询看板全部卡片与统计计数。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "column": { "type": "string" },
                        "label": { "type": "string" }
                    },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "board_ready",
                "列出所有前置依赖已完成、可直接开工的 `todo`/`backlog` 卡片（按 p0→p3 排序）。",
                json!({
                    "type": "object",
                    "properties": { "repo_path": { "type": "string" } },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "board_export_markdown",
                "导出看板为紧凑 Markdown 汇总表格。",
                json!({
                    "type": "object",
                    "properties": { "repo_path": { "type": "string" } },
                    "required": ["repo_path"]
                })
            ),
            mutating_tool(
                "board_export_html",
                "导出零 CDN、明暗自适应的离线 Kanban 看板 HTML（`.zhuye/board/board.html`）。",
                json!({
                    "type": "object",
                    "properties": { "repo_path": { "type": "string" } },
                    "required": ["repo_path"]
                }),
                false
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &BoardConfig) -> Value {
    let raw_repo = match req_str(args, "repo_path") {
        Ok(v) => v,
        Err(e) => return err_text(e),
    };
    let repo = match resolve_path(raw_repo, false) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    let board_dir = match safe_board_dir(&repo, cfg) {
        Ok(d) => d,
        Err(e) => return err_text(e),
    };
    let file = board_dir.join("board.json");

    match name {
        "board_add_card" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let title = match req_str(args, "title") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let col = normalize_col(opt_str(args, "column").unwrap_or("todo"));
            let mut state = load_board(&file);
            state.next_id += 1;
            let now = Utc::now().to_rfc3339();
            let card = BoardCard {
                id: format!("TB-{}", state.next_id),
                title: title.to_string(),
                description: opt_str(args, "description").unwrap_or("").to_string(),
                column: col.to_string(),
                priority: opt_str(args, "priority")
                    .unwrap_or("p2")
                    .to_ascii_lowercase(),
                assignee: opt_str(args, "assignee").unwrap_or("").to_string(),
                labels: opt_str_vec(args, "labels"),
                depends_on: opt_str_vec(args, "depends_on"),
                review_required: opt_bool(args, "review_required", false),
                created_at: now.clone(),
                updated_at: now,
            };
            state.cards.push(card.clone());
            if let Err(e) = save_board(&file, &state) {
                return err_text(e);
            }
            ok_json(&json!({ "created": true, "card": card }))
        }
        "board_move_card" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let id = match req_str(args, "id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let col = match req_str(args, "column") {
                Ok(v) => normalize_col(v),
                Err(e) => return err_text(e),
            };
            let force = opt_bool(args, "force", false);
            let mut state = load_board(&file);

            let Some(pos) = state.cards.iter().position(|c| c.id == id) else {
                return err_text(format!("未找到卡片 `{id}`"));
            };
            let deps = state.cards[pos].depends_on.clone();
            if matches!(col, "in_progress" | "review" | "done") && !force {
                let unmet: Vec<String> = deps
                    .into_iter()
                    .filter(|d| !state.cards.iter().any(|c| c.id == *d && c.column == "done"))
                    .collect();
                if !unmet.is_empty() {
                    return err_text(format!(
                        "卡片 `{id}` 存在未完成前置依赖：{}（可先完成依赖或传 force=true）",
                        unmet.join(", ")
                    ));
                }
            }
            state.cards[pos].column = col.to_string();
            if let Some(a) = opt_str(args, "assignee") {
                state.cards[pos].assignee = a.to_string();
            }
            state.cards[pos].updated_at = Utc::now().to_rfc3339();
            let card_clone = state.cards[pos].clone();
            let wip_count = state
                .cards
                .iter()
                .filter(|c| c.column == "in_progress")
                .count();
            if let Err(e) = save_board(&file, &state) {
                return err_text(e);
            }
            let wip_warning = (col == "in_progress" && wip_count > cfg.wip_limit).then(|| {
                format!(
                    "in_progress 当前 {wip_count} 项，超过 WIP 上限 {}",
                    cfg.wip_limit
                )
            });
            ok_json(
                &json!({ "card": card_clone, "wip_count": wip_count, "wip_warning": wip_warning }),
            )
        }
        "board_list" => {
            let state = load_board(&file);
            let col_f = opt_str(args, "column").map(|s| s.to_ascii_lowercase());
            let lbl_f = opt_str(args, "label").map(|s| s.to_ascii_lowercase());
            let cards: Vec<_> = state
                .cards
                .iter()
                .filter(|c| col_f.as_deref().is_none_or(|f| c.column == f))
                .filter(|c| {
                    lbl_f
                        .as_deref()
                        .is_none_or(|l| c.labels.iter().any(|x| x.eq_ignore_ascii_case(l)))
                })
                .cloned()
                .collect();
            let mut counts = serde_json::Map::new();
            for c in COLUMNS {
                counts.insert(
                    (*c).to_string(),
                    json!(state.cards.iter().filter(|x| x.column == *c).count()),
                );
            }
            ok_json(&json!({ "total": state.cards.len(), "counts": counts, "cards": cards }))
        }
        "board_ready" => {
            let state = load_board(&file);
            let mut ready: Vec<BoardCard> = state
                .cards
                .iter()
                .filter(|c| matches!(c.column.as_str(), "todo" | "backlog"))
                .filter(|c| {
                    c.depends_on
                        .iter()
                        .all(|d| state.cards.iter().any(|x| x.id == *d && x.column == "done"))
                })
                .cloned()
                .collect();
            ready.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id)));
            ok_json(&json!({ "count": ready.len(), "ready_cards": ready }))
        }
        "board_export_markdown" => {
            let state = load_board(&file);
            ok_text(render_markdown(&state))
        }
        "board_export_html" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let state = load_board(&file);
            let html = render_html(&state);
            let out_path = board_dir.join("board.html");
            match atomic_write_bytes(&out_path, html.as_bytes()) {
                Ok(()) => ok_json(
                    &json!({ "output_path": out_path.display().to_string(), "cards": state.cards.len() }),
                ),
                Err(e) => err_text(e),
            }
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

fn safe_board_dir(repo: &Path, cfg: &BoardConfig) -> Result<PathBuf, String> {
    let rel = cfg.board_dir.trim();
    if rel.starts_with('/') || rel.contains("..") {
        return Err(format!(
            "安全限制：board_dir 必须为仓库内安全相对路径: `{rel}`"
        ));
    }
    Ok(repo.join(rel))
}

fn normalize_col(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "backlog" => "backlog",
        "in_progress" | "doing" => "in_progress",
        "review" => "review",
        "done" | "completed" => "done",
        "blocked" => "blocked",
        _ => "todo",
    }
}

fn load_board(path: &Path) -> BoardState {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return BoardState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_board(path: &Path, state: &BoardState) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("序列化看板失败: {e}"))?;
    atomic_write_bytes(path, &bytes)
}

pub fn render_markdown(state: &BoardState) -> String {
    let mut out = String::from("# 项目 Kanban 看板\n\n");
    for col in COLUMNS {
        let items: Vec<&BoardCard> = state.cards.iter().filter(|c| c.column == *col).collect();
        out.push_str(&format!("## {col} ({})\n\n", items.len()));
        for c in items {
            let deps = if c.depends_on.is_empty() {
                String::new()
            } else {
                format!(" [依赖: {}]", c.depends_on.join(", "))
            };
            out.push_str(&format!(
                "- **{}** (`{}`) {}{deps}\n",
                c.id, c.priority, c.title
            ));
        }
        out.push('\n');
    }
    out
}

pub fn render_html(state: &BoardState) -> String {
    let mut cols_html = String::new();
    for col in COLUMNS {
        let items: Vec<&BoardCard> = state.cards.iter().filter(|c| c.column == *col).collect();
        let mut cards_html = String::new();
        for c in items {
            cards_html.push_str(&format!(
                "<div class=\"card\"><div class=\"meta\"><span>{}</span><span class=\"pri {}\">{}</span></div><div class=\"title\">{}</div><p>{}</p></div>",
                esc(&c.id),
                esc(&c.priority),
                esc(&c.priority),
                esc(&c.title),
                esc(&c.description)
            ));
        }
        cols_html.push_str(&format!(
            "<section class=\"col\"><h2>{} <span>{}</span></h2>{cards_html}</section>",
            esc(col),
            state.cards.iter().filter(|c| c.column == *col).count()
        ));
    }
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>ZhuYe Task Board</title>
<style>
:root{{color-scheme:light dark;--bg:#f8fafc;--col:#f1f5f9;--card:#fff;--fg:#0f172a;--border:#cbd5e1}}
@media(prefers-color-scheme:dark){{:root{{--bg:#09090b;--col:#18181b;--card:#27272a;--fg:#f4f4f5;--border:#3f3f46}}}}
body{{font-family:system-ui,sans-serif;background:var(--bg);color:var(--fg);margin:0;padding:1rem}}
.board{{display:grid;grid-template-columns:repeat(6,minmax(210px,1fr));gap:.75rem;overflow-x:auto}}
.col{{background:var(--col);border:1px solid var(--border);border-radius:10px;padding:.65rem}}
h2{{font-size:.9rem;margin:0 0 .6rem;display:flex;justify-content:space-between;text-transform:uppercase}}
.card{{background:var(--card);border:1px solid var(--border);border-radius:8px;padding:.55rem;margin-bottom:.5rem;font-size:.85rem}}
.meta{{display:flex;justify-content:space-between;opacity:.75;font-size:.75rem}}.title{{font-weight:600;margin:.25rem 0}}.pri.p0{{color:#ef4444;font-weight:700}}
</style></head><body><h1>ZhuYe Task Board</h1><div class=\"board\">{cols_html}</div></body></html>\n"
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn board_blocks_unmet_dependencies_and_exports_html() {
        let dir = TempDir::new().unwrap();
        let cfg = BoardConfig::default();
        let repo = dir.path().display().to_string();

        let c1 = dispatch_tool(
            "board_add_card",
            &json!({ "repo_path": repo, "title": "搭建基础库", "priority": "p0" }),
            &cfg,
        );
        assert_eq!(c1["isError"], json!(false));
        let c2 = dispatch_tool(
            "board_add_card",
            &json!({ "repo_path": repo, "title": "接入 UI", "depends_on": ["TB-1"] }),
            &cfg,
        );
        assert_eq!(c2["isError"], json!(false));

        let blocked = dispatch_tool(
            "board_move_card",
            &json!({ "repo_path": repo, "id": "TB-2", "column": "in_progress" }),
            &cfg,
        );
        assert_eq!(blocked["isError"], json!(true));

        let ready_before = dispatch_tool("board_ready", &json!({ "repo_path": repo }), &cfg);
        assert!(
            ready_before["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("TB-1")
        );
        assert!(
            !ready_before["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("TB-2")
        );

        assert_eq!(
            dispatch_tool(
                "board_move_card",
                &json!({ "repo_path": repo, "id": "TB-1", "column": "done" }),
                &cfg
            )["isError"],
            json!(false)
        );
        assert_eq!(
            dispatch_tool(
                "board_move_card",
                &json!({ "repo_path": repo, "id": "TB-2", "column": "in_progress" }),
                &cfg
            )["isError"],
            json!(false)
        );

        let html = dispatch_tool("board_export_html", &json!({ "repo_path": repo }), &cfg);
        assert_eq!(html["isError"], json!(false));
        assert!(dir.path().join(".zhuye/board/board.html").is_file());
    }
}
