//! `zhuye_spec_review` —— 规格驱动开发（SDD/ADR）、交互式计划批注与极简重构审计插件。

pub mod annotations;
pub mod config;
pub mod simplify;
pub mod specs;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, mutating_tool, ok_json, ok_text, opt_bool, opt_str, opt_str_vec, readonly_tool,
    req_str, resolve_path,
};

use crate::annotations::{
    add_annotation, export_feedback_markdown, export_review_html, list_annotations,
    resolve_annotation,
};
use crate::config::SpecReviewConfig;
use crate::simplify::simplify_audit;
use crate::specs::{add_adr, create_spec, list_specs, spec_status, update_task_status};

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "spec_create",
                "创建结构化 SDD 规格包（spec.md / design.md / tasks.md / decisions.md / annotations.json），自动建立 REQ-* ↔ T-* 可追溯映射。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "仓库绝对路径" },
                        "slug": { "type": "string", "description": "规格标识（小写字母/数字/-/_）" },
                        "title": { "type": "string" },
                        "summary": { "type": "string" },
                        "requirements": { "type": "array", "items": { "type": "string" } },
                        "non_goals": { "type": "array", "items": { "type": "string" } },
                        "acceptance": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["repo_path", "slug", "title", "summary"]
                }),
                false
            ),
            readonly_tool(
                "spec_list",
                "列出仓库中全部 SDD 规格及完成进度摘要。",
                json!({
                    "type": "object",
                    "properties": { "repo_path": { "type": "string" } },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "spec_status",
                "查看指定规格的任务进度、未覆盖需求（uncovered_requirements）与未关闭审阅批注数。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" }
                    },
                    "required": ["repo_path", "slug"]
                })
            ),
            mutating_tool(
                "spec_update_task",
                "更新规格 `tasks.md` 中指定任务（如 T-1）的状态：todo / in_progress / done / blocked。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" },
                        "task_id": { "type": "string" },
                        "status": { "type": "string", "enum": ["todo", "in_progress", "done", "blocked"] }
                    },
                    "required": ["repo_path", "slug", "task_id", "status"]
                }),
                false
            ),
            mutating_tool(
                "spec_add_adr",
                "向规格 `decisions.md` 追加一条 ADR 架构决策记录。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" },
                        "title": { "type": "string" },
                        "status": { "type": "string", "default": "accepted" },
                        "context": { "type": "string" },
                        "decision": { "type": "string" },
                        "consequences": { "type": "string" }
                    },
                    "required": ["repo_path", "slug", "title", "context", "decision", "consequences"]
                }),
                false
            ),
            mutating_tool(
                "review_annotate",
                "为计划、规格或代码文件添加行锚点/摘录锚点批注（Plannotator 风格）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" },
                        "target_file": { "type": "string" },
                        "line_start": { "type": "integer", "minimum": 1 },
                        "line_end": { "type": "integer", "minimum": 1 },
                        "kind": { "type": "string", "enum": ["approve", "comment", "request_changes", "delete_scope", "replace", "question"], "default": "comment" },
                        "quote": { "type": "string", "default": "" },
                        "body": { "type": "string" },
                        "replacement": { "type": "string", "default": "" },
                        "author": { "type": "string", "default": "human" }
                    },
                    "required": ["repo_path", "slug", "target_file", "body"]
                }),
                false
            ),
            readonly_tool(
                "review_list_annotations",
                "列出指定规格的审阅批注（可按 open / resolved / all 过滤）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" },
                        "status": { "type": "string", "enum": ["open", "resolved", "all"], "default": "open" }
                    },
                    "required": ["repo_path", "slug"]
                })
            ),
            mutating_tool(
                "review_resolve_annotation",
                "将指定批注标记为 resolved 或重新打开。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" },
                        "id": { "type": "string" },
                        "resolved": { "type": "boolean", "default": true }
                    },
                    "required": ["repo_path", "slug", "id"]
                }),
                false
            ),
            readonly_tool(
                "review_export_feedback",
                "将未处理批注导出为可直接回喂 Agent 下一回合的结构化修订指令 Markdown。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" }
                    },
                    "required": ["repo_path", "slug"]
                })
            ),
            mutating_tool(
                "review_export_html",
                "导出零外部 CDN、自适应明暗主题的独立本地 HTML 审阅报告至 export_dir。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "slug": { "type": "string" }
                    },
                    "required": ["repo_path", "slug"]
                }),
                false
            ),
            readonly_tool(
                "review_simplify_audit",
                "按极简工程纪律审计当前 git diff（长新增函数、深层嵌套、调试残留、吞错写法、重复行与缺失测试改动）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "base_ref": { "type": "string", "description": "可选对比基线（如 HEAD~1 / main）" }
                    },
                    "required": ["repo_path"]
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &SpecReviewConfig) -> Value {
    let raw_repo = match req_str(args, "repo_path") {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    let repo = match resolve_path(raw_repo, false) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    match name {
        "spec_create" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let title = match req_str(args, "title") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let summary = match req_str(args, "summary") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match create_spec(
                &repo,
                cfg,
                slug,
                title,
                summary,
                &opt_str_vec(args, "requirements"),
                &opt_str_vec(args, "non_goals"),
                &opt_str_vec(args, "acceptance"),
            ) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "spec_list" => match list_specs(&repo, cfg) {
            Ok(v) => ok_json(&v),
            Err(e) => err_text(e),
        },
        "spec_status" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match spec_status(&repo, cfg, slug) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "spec_update_task" => {
            let (slug, tid, st) = (
                req_str(args, "slug"),
                req_str(args, "task_id"),
                req_str(args, "status"),
            );
            match (slug, tid, st) {
                (Ok(s), Ok(t), Ok(v)) => match update_task_status(&repo, cfg, s, t, v) {
                    Ok(r) => ok_json(&r),
                    Err(e) => err_text(e),
                },
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => err_text(e),
            }
        }
        "spec_add_adr" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let title = match req_str(args, "title") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let status = opt_str(args, "status").unwrap_or("accepted");
            let ctx = match req_str(args, "context") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let dec = match req_str(args, "decision") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let cons = match req_str(args, "consequences") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match add_adr(&repo, cfg, slug, title, status, ctx, dec, cons) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "review_annotate" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let target = match req_str(args, "target_file") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let body = match req_str(args, "body") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let kind = opt_str(args, "kind").unwrap_or("comment");
            let ls = args.get("line_start").and_then(Value::as_u64);
            let le = args.get("line_end").and_then(Value::as_u64);
            let quote = opt_str(args, "quote").unwrap_or("");
            let rep = opt_str(args, "replacement").unwrap_or("");
            let author = opt_str(args, "author").unwrap_or("human");
            match add_annotation(
                &repo, cfg, slug, target, ls, le, kind, quote, body, rep, author,
            ) {
                Ok(a) => match serde_json::to_value(a) {
                    Ok(v) => ok_json(&v),
                    Err(e) => err_text(format!("序列化失败: {e}")),
                },
                Err(e) => err_text(e),
            }
        }
        "review_list_annotations" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let st = opt_str(args, "status");
            match list_annotations(&repo, cfg, slug, st) {
                Ok(items) => {
                    ok_json(&json!({ "slug": slug, "count": items.len(), "annotations": items }))
                }
                Err(e) => err_text(e),
            }
        }
        "review_resolve_annotation" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let id = match req_str(args, "id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let resolved = opt_bool(args, "resolved", true);
            match resolve_annotation(&repo, cfg, slug, id, resolved) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "review_export_feedback" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match export_feedback_markdown(&repo, cfg, slug) {
                Ok(md) => ok_text(md),
                Err(e) => err_text(e),
            }
        }
        "review_export_html" => {
            let slug = match req_str(args, "slug") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match export_review_html(&repo, cfg, slug) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "review_simplify_audit" => {
            let base = opt_str(args, "base_ref");
            match simplify_audit(&repo, base, None, cfg) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn spec_lifecycle_annotations_and_html_export_work() {
        let dir = TempDir::new().unwrap();
        let cfg = SpecReviewConfig::default();

        create_spec(
            dir.path(),
            &cfg,
            "auth-refresh",
            "令牌自动续期",
            "避免桌面端长会话 401 中断",
            &["支持提前 60 秒无感刷新".into(), "失败时回退重新登录".into()],
            &["不修改远端 OAuth 服务端".into()],
            &["断网恢复后可正常重连".into()],
        )
        .unwrap();

        update_task_status(dir.path(), &cfg, "auth-refresh", "T-1", "done").unwrap();
        let adr = add_adr(
            dir.path(),
            &cfg,
            "auth-refresh",
            "单飞刷新锁",
            "accepted",
            "并发请求可能同时触发 refresh",
            "使用 tokio::sync::Mutex 合并同账号刷新",
            "减少令牌轮换竞态，略微增加首请求等待",
        )
        .unwrap();
        assert_eq!(adr["adr_id"], json!("ADR-001"));

        let ann = add_annotation(
            dir.path(),
            &cfg,
            "auth-refresh",
            "spec.md",
            Some(10),
            Some(12),
            "request_changes",
            "提前 60 秒",
            "建议改成可配置并默认 120 秒",
            "提前 120 秒（可配置）",
            "human",
        )
        .unwrap();

        let status = spec_status(dir.path(), &cfg, "auth-refresh").unwrap();
        assert_eq!(status["progress_pct"], json!(50.0));
        assert_eq!(status["open_annotations"], json!(1));
        assert!(
            status["uncovered_requirements"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        let fb = export_feedback_markdown(dir.path(), &cfg, "auth-refresh").unwrap();
        assert!(fb.contains("REQUEST_CHANGES"));
        assert!(fb.contains("提前 120 秒"));

        let html = export_review_html(dir.path(), &cfg, "auth-refresh").unwrap();
        let html_body = std::fs::read_to_string(html["output_path"].as_str().unwrap()).unwrap();
        assert!(html_body.contains("令牌自动续期"));
        assert!(html_body.contains("REQUEST_CHANGES"));

        resolve_annotation(dir.path(), &cfg, "auth-refresh", &ann.id, true).unwrap();
        let after = spec_status(dir.path(), &cfg, "auth-refresh").unwrap();
        assert_eq!(after["open_annotations"], json!(0));
    }

    #[test]
    fn simplify_audit_detects_debug_unwrap_and_missing_tests() {
        let dir = TempDir::new().unwrap();
        let cfg = SpecReviewConfig {
            max_function_lines: 5,
            ..SpecReviewConfig::default()
        };
        let mut diff = String::from(
            "+++ b/src/service.rs\n@@ -1,0 +1,45 @@\n+pub fn big() {\n+    dbg!(1);\n+    let x = foo().unwrap();\n+                deep();\n",
        );
        for i in 0..42 {
            diff.push_str(&format!("+    let v_{i} = {i};\n"));
        }
        let report = simplify_audit(dir.path(), None, Some(&diff), &cfg).unwrap();
        let rules: Vec<&str> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|f| f["rule"].as_str())
            .collect();
        assert!(rules.contains(&"debug_leftover"));
        assert!(rules.contains(&"unsafe_error_suppression"));
        assert!(rules.contains(&"deep_nesting"));
        assert!(rules.contains(&"long_added_function"));
        assert!(rules.contains(&"missing_test_change"));
    }
}
