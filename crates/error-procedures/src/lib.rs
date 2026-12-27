//! `zhuye_error_procedures` —— 按工具报错按需注入的经验卡记忆插件。

pub mod cards;
pub mod config;

use std::path::Path;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, mutating_tool, ok_json, ok_text, opt_bool, opt_str, opt_str_vec, opt_u64,
    readonly_tool, req_str,
};

use crate::cards::{ProcedureCard, load_all_cards, match_cards, sanitize_id, save_card};
use crate::config::ProceduresConfig;

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "proc_list",
                "列出当前生效的全部排障经验卡（项目级 > 全局级 > 20 张内置卡），平常零上下文常驻占用。",
                json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string", "description": "可选工作区绝对路径" },
                        "tag": { "type": "string", "description": "可选标签过滤" }
                    }
                })
            ),
            readonly_tool(
                "proc_search",
                "按错误文本或关键词检索匹配的排障经验卡。",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "tool": { "type": "string", "default": "*" },
                        "workspace": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 20, "default": 5 }
                    },
                    "required": ["query"]
                })
            ),
            mutating_tool(
                "proc_add",
                "新增或更新一张排障经验卡（Markdown + frontmatter），供后续同类工具报错自动单行注入自愈。",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "经验卡 ID（小写字母/数字/-/_）" },
                        "tool": { "type": "string", "default": "*", "description": "限定工具名或 *" },
                        "pattern": { "type": "string", "description": "匹配报错文本的正则或子串" },
                        "hint": { "type": "string", "description": "报错时自动注入的单行精简提示" },
                        "detail": { "type": "string", "default": "", "description": "可选详细排查说明" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "scope": { "type": "string", "enum": ["project", "global"], "default": "project" },
                        "workspace": { "type": "string", "description": "scope=project 时必需的工作区路径" }
                    },
                    "required": ["id", "pattern", "hint"]
                }),
                false
            ),
            mutating_tool(
                "proc_record_feedback",
                "记录某张自定义经验卡是否有帮助（helpful +/-），影响排序优先级。",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "helpful": { "type": "boolean", "default": true },
                        "workspace": { "type": "string" }
                    },
                    "required": ["id"]
                }),
                false
            ),
            mutating_tool(
                "proc_delete",
                "删除自定义经验卡（内置卡不可删除，可用同 ID 覆写）。",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "scope": { "type": "string", "enum": ["project", "global"], "default": "project" },
                        "workspace": { "type": "string" }
                    },
                    "required": ["id"]
                }),
                true
            ),
            readonly_tool(
                "proc_export",
                "导出当前全部生效经验卡为紧凑 Markdown 汇总清单。",
                json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" }
                    }
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &ProceduresConfig) -> Value {
    let ws = opt_str(args, "workspace").map(Path::new);
    match name {
        "proc_list" => {
            let tag = opt_str(args, "tag").map(|t| t.to_ascii_lowercase());
            let cards: Vec<_> = load_all_cards(cfg, ws)
                .into_iter()
                .filter(|c| {
                    tag.as_deref()
                        .is_none_or(|t| c.tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
                })
                .collect();
            ok_json(&json!({ "count": cards.len(), "cards": cards }))
        }
        "proc_search" => {
            let q = match req_str(args, "query") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let tool = opt_str(args, "tool").unwrap_or("*");
            let lim = opt_u64(args, "limit", 5) as usize;
            let all = load_all_cards(cfg, ws);
            let mut hits = match_cards(&all, tool, q, lim);
            if hits.is_empty() {
                let qlow = q.to_ascii_lowercase();
                hits = all
                    .into_iter()
                    .filter(|c| {
                        c.id.contains(&qlow)
                            || c.hint.to_ascii_lowercase().contains(&qlow)
                            || c.tags
                                .iter()
                                .any(|t| t.to_ascii_lowercase().contains(&qlow))
                    })
                    .take(lim)
                    .collect();
            }
            ok_json(&json!({ "query": q, "count": hits.len(), "matches": hits }))
        }
        "proc_add" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let id = match req_str(args, "id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let pattern = match req_str(args, "pattern") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let hint = match req_str(args, "hint") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let scope = opt_str(args, "scope").unwrap_or("project");
            let target_dir = if scope == "global" {
                cfg.resolved_global_dir()
            } else {
                let Some(w) = ws else {
                    return err_text("scope=project 时必须传入 `workspace` 绝对路径");
                };
                w.join(".zhuye").join("procedures")
            };
            let clean_id = match sanitize_id(id) {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let card = ProcedureCard {
                id: clean_id.clone(),
                tool: opt_str(args, "tool").unwrap_or("*").to_string(),
                pattern: pattern.to_string(),
                hint: hint.to_string(),
                detail: opt_str(args, "detail").unwrap_or("").to_string(),
                source: scope.to_string(),
                tags: opt_str_vec(args, "tags"),
                hits: 0,
                helpful: 0,
                updated_at: String::new(),
            };
            match save_card(&target_dir, &card) {
                Ok(p) => ok_json(
                    &json!({ "id": clean_id, "scope": scope, "path": p.display().to_string() }),
                ),
                Err(e) => err_text(e),
            }
        }
        "proc_record_feedback" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let id = match req_str(args, "id").and_then(sanitize_id) {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let helpful = opt_bool(args, "helpful", true);
            let mut all = load_all_cards(cfg, ws);
            let Some(mut card) = all.drain(..).find(|c| c.id == id) else {
                return err_text(format!("未找到经验卡 `{id}`"));
            };
            if helpful {
                card.helpful += 1;
            }
            card.hits += 1;
            let save_dir = if card.source == "project"
                && let Some(w) = ws
            {
                w.join(".zhuye").join("procedures")
            } else {
                cfg.resolved_global_dir()
            };
            card.source = if card.source == "project" {
                "project"
            } else {
                "global"
            }
            .to_string();
            match save_card(&save_dir, &card) {
                Ok(p) => ok_json(
                    &json!({ "id": card.id, "helpful": card.helpful, "hits": card.hits, "path": p.display().to_string() }),
                ),
                Err(e) => err_text(e),
            }
        }
        "proc_delete" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let id = match req_str(args, "id").and_then(sanitize_id) {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let scope = opt_str(args, "scope").unwrap_or("project");
            let dir = if scope == "global" {
                cfg.resolved_global_dir()
            } else {
                let Some(w) = ws else {
                    return err_text("scope=project 时必须传入 `workspace`");
                };
                w.join(".zhuye").join("procedures")
            };
            let path = dir.join(format!("{id}.md"));
            if !path.is_file() {
                return err_text(format!("未在 {scope} 范围找到经验卡 `{id}`"));
            }
            match std::fs::remove_file(&path) {
                Ok(()) => ok_json(&json!({ "deleted": id, "scope": scope })),
                Err(e) => err_text(format!("删除失败: {e}")),
            }
        }
        "proc_export" => {
            let cards = load_all_cards(cfg, ws);
            let mut md = format!("# Error Procedures 经验卡清单（{} 张）\n\n", cards.len());
            for c in cards {
                md.push_str(&format!(
                    "- **`{}`** (`{}` / `{}`): {}\n",
                    c.id, c.source, c.tool, c.hint
                ));
            }
            ok_text(md)
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

/// 评估来自 ZhuYe `HookEngine` 的 `PostToolUseFailure` 或错误态 `PostToolUse` 事件。
pub fn evaluate_error_hook(raw: &str, cfg: &ProceduresConfig) -> Value {
    if !cfg.enabled || raw.trim().is_empty() {
        return json!({ "decision": "allow" });
    }
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return json!({ "decision": "allow" });
    };
    let kind = ev.get("kind").and_then(Value::as_str).unwrap_or("");
    let tool = ev.get("tool").and_then(Value::as_str).unwrap_or("");

    let err_text = match kind {
        "post_tool_use_failure" => ev
            .get("error")
            .map(|v| {
                if let Some(s) = v.as_str() {
                    s.to_string()
                } else {
                    v.to_string()
                }
            })
            .unwrap_or_default(),
        "post_tool_use" => {
            let is_err = ev
                .pointer("/result/is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let txt = ev
                .pointer("/result/content")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|b| {
                            if b.get("type").and_then(Value::as_str) == Some("text") {
                                b.get("text").and_then(Value::as_str)
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            let looks_failed = is_err
                || (tool.eq_ignore_ascii_case("bash")
                    && (txt.contains("exit status:")
                        || txt.contains("error[E")
                        || txt.contains("FAILED")
                        || txt.contains("ModuleNotFoundError")
                        || txt.contains("ERESOLVE")));
            if !looks_failed {
                return json!({ "decision": "allow" });
            }
            txt
        }
        _ => return json!({ "decision": "allow" }),
    };

    let ws_opt = ev
        .pointer("/ctx/workspace")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from);
    let cards = load_all_cards(cfg, ws_opt.as_deref());
    let hits = match_cards(&cards, tool, &err_text, cfg.max_hints_per_error);
    if hits.is_empty() {
        return json!({ "decision": "allow" });
    }
    let lines: Vec<String> = hits
        .iter()
        .map(|c| format!("[procedure:{}] {}", c.id, c.hint))
        .collect();
    json!({
        "decision": "inject",
        "content": lines.join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn custom_project_card_overrides_builtin_and_matches_errors() {
        let dir = TempDir::new().unwrap();
        let cfg = ProceduresConfig {
            global_dir: dir.path().join("global").display().to_string(),
            ..ProceduresConfig::default()
        };
        let proj_dir = dir.path().join(".zhuye/procedures");
        save_card(
            &proj_dir,
            &ProcedureCard {
                id: "my-db-fix".to_string(),
                tool: "bash".to_string(),
                pattern: "CUSTOM_CONN_REFUSED".to_string(),
                hint: "请先运行 scripts/dev-db.sh 启动本地测试库。".to_string(),
                detail: String::new(),
                source: "project".to_string(),
                tags: vec!["db".to_string()],
                hits: 0,
                helpful: 0,
                updated_at: String::new(),
            },
        )
        .unwrap();

        let all = load_all_cards(&cfg, Some(dir.path()));
        assert!(all.len() >= 21);
        let hits = match_cards(&all, "bash", "Error: CUSTOM_CONN_REFUSED on :5432", 2);
        assert_eq!(hits[0].id, "my-db-fix");
    }

    #[test]
    fn error_hook_injects_on_failure_and_stays_silent_on_success() {
        let dir = TempDir::new().unwrap();
        let cfg = ProceduresConfig {
            global_dir: dir.path().join("global").display().to_string(),
            ..ProceduresConfig::default()
        };

        let ok_ev = json!({
            "kind": "post_tool_use",
            "tool": "bash",
            "result": { "content": [{ "type": "text", "text": "all good" }], "is_error": false }
        });
        assert_eq!(
            evaluate_error_hook(&ok_ev.to_string(), &cfg)["decision"],
            json!("allow")
        );

        let fail_ev = json!({
            "kind": "post_tool_use_failure",
            "tool": "bash",
            "error": { "Io": "SQLITE_BUSY: database is locked" }
        });
        let resp = evaluate_error_hook(&fail_ev.to_string(), &cfg);
        assert_eq!(resp["decision"], json!("inject"));
        assert!(resp["content"].as_str().unwrap().contains("sqlite-locked"));

        let bash_err = json!({
            "kind": "post_tool_use",
            "tool": "bash",
            "result": { "content": [{ "type": "text", "text": "npm ERR! ERESOLVE unable to resolve dependency tree" }], "is_error": false }
        });
        let resp2 = evaluate_error_hook(&bash_err.to_string(), &cfg);
        assert_eq!(resp2["decision"], json!("inject"));
        assert!(resp2["content"].as_str().unwrap().contains("node-eresolve"));
    }

    #[test]
    fn preserves_pattern_quotes_strips_newlines_and_uses_ctx_workspace() {
        let dir = TempDir::new().unwrap();
        let cfg = ProceduresConfig {
            global_dir: dir.path().join("global").display().to_string(),
            ..ProceduresConfig::default()
        };
        let added_inject = dispatch_tool(
            "proc_add",
            &json!({
                "workspace": dir.path().display().to_string(),
                "id": "Inject_Test",
                "tool": "bash\ninjected: true",
                "pattern": "INJECT_PAT",
                "hint": "检查引号\r\n第二行",
                "tags": ["a\nb"]
            }),
            &cfg,
        );
        let inject_parsed: Value =
            serde_json::from_str(added_inject["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(inject_parsed["id"], json!("inject_test"));
        let raw_md =
            std::fs::read_to_string(dir.path().join(".zhuye/procedures/inject_test.md")).unwrap();
        assert!(
            !raw_md.contains("\ninjected:"),
            "frontmatter 不应出现注入键: {raw_md}"
        );

        let added = dispatch_tool(
            "proc_add",
            &json!({
                "workspace": dir.path().display().to_string(),
                "id": "My_Card",
                "tool": "bash",
                "pattern": r#""MY_QUOTED_ERR""#,
                "hint": "检查引号\r\n第二行",
                "tags": ["a\nb"]
            }),
            &cfg,
        );
        let text = added["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["id"], json!("my_card"));

        let loaded = load_all_cards(&cfg, Some(dir.path()));
        let inject_card = loaded.iter().find(|c| c.id == "inject_test").unwrap();
        assert!(!inject_card.tool.contains('\n') && !inject_card.hint.contains('\r'));
        assert!(inject_card.tags.iter().all(|t| !t.contains('\n')));

        let card = loaded.iter().find(|c| c.id == "my_card").unwrap();
        assert_eq!(card.pattern, r#""MY_QUOTED_ERR""#);
        assert!(!card.hint.contains('\r') && !card.hint.contains('\n'));

        let ev = json!({
            "kind": "post_tool_use_failure",
            "tool": "bash",
            "ctx": { "workspace": dir.path().display().to_string() },
            "error": r#"hit "MY_QUOTED_ERR" now"#
        });
        let hook_out = evaluate_error_hook(&ev.to_string(), &cfg);
        assert_eq!(hook_out["decision"], json!("inject"));
        assert!(hook_out["content"].as_str().unwrap().contains("my_card"));
    }
}
