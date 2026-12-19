//! `zhuye_session_insights` —— 会话 Trace 诊断、效率分析、每日脱敏工作摘要、评测用例导出与上下文文档审计 MCP 服务。

pub mod config;
pub mod doc_linter;
pub mod rollout_scan;

use std::path::PathBuf;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    mutating_tool, opt_bool, opt_str, opt_u64, readonly_tool, req_str, resolve_path,
    tool_json_result,
};

use crate::config::SessionConfig;
use crate::doc_linter::lint_workspace_context_docs;
use crate::rollout_scan::{
    analyze_session_waste, build_standup_digest, discover_sessions_dir, export_eval_cases,
    list_recent_sessions,
};

/// 暴露全部 `session_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "session_list_recent",
                "扫描本机 ZhuYe 会话轨迹目录（JSONL），返回近期会话时间、工作区、轮次、工具调用及错误计数（自动脱敏）。",
                json!({
                    "type": "object",
                    "properties": {
                        "sessions_dir": { "type": "string", "description": "可选自定义目录，留空则自动探测 $ZHUYE_HOME" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 20 }
                    }
                }),
            ),
            readonly_tool(
                "session_waste_analyze",
                "剖析单条会话 Trace 的低效信号：连续重复重试死循环、高失败率工具与 >16KiB 超大工具输出。",
                json!({
                    "type": "object",
                    "properties": {
                        "trace_path": { "type": "string" }
                    },
                    "required": ["trace_path"]
                }),
            ),
            readonly_tool(
                "session_standup_digest",
                "汇总最近 N 天各工作区的用户目标与工具轨迹，生成可直接发送的脱敏工程站会摘要 Markdown。",
                json!({
                    "type": "object",
                    "properties": {
                        "sessions_dir": { "type": "string" },
                        "days": { "type": "integer", "minimum": 1, "maximum": 90, "default": 1 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
                    }
                }),
            ),
            readonly_tool(
                "session_lint_context_docs",
                "审计工作区 AGENTS.md / CLAUDE.md / SKILL.md / plugin.toml 的相对链接有效性、体积预算、Frontmatter 与版本一致性。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "工作区根目录绝对路径（请勿省略用 .）" }
                    },
                    "required": ["root_path"]
                }),
            ),
            mutating_tool(
                "session_export_eval_cases",
                "从历史会话轨迹抽取脱敏后的（输入/参考输出）JSONL 评测数据集，便于做回归验证。",
                json!({
                    "type": "object",
                    "properties": {
                        "trace_path": { "type": "string" },
                        "output_path": { "type": "string", "description": "可选输出 .jsonl 文件路径；省略则仅返回 JSON 结构" },
                        "redact": { "type": "boolean", "default": true }
                    },
                    "required": ["trace_path"]
                }),
                false,
            ),
        ]
    })
}

/// 分派 `session_*` 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &SessionConfig) -> Value {
    match name {
        "session_list_recent" => tool_json_result(handle_list(args, cfg)),
        "session_waste_analyze" => tool_json_result(handle_waste(args)),
        "session_standup_digest" => tool_json_result(handle_standup(args, cfg)),
        "session_lint_context_docs" => tool_json_result(handle_lint_docs(args, cfg)),
        "session_export_eval_cases" => tool_json_result(handle_export_eval(args, cfg)),
        other => zhuye_plugin_mcp::err_text(format!("未知工具: {other}")),
    }
}

fn handle_list(args: &Value, cfg: &SessionConfig) -> Result<Value, String> {
    let base = discover_sessions_dir(opt_str(args, "sessions_dir"), &cfg.sessions_dir)?;
    let limit = opt_u64(args, "limit", 20) as usize;
    let items = list_recent_sessions(&base, limit)?;
    Ok(json!({
        "sessionsDir": base.display().to_string(),
        "count": items.len(),
        "sessions": items,
    }))
}

fn handle_waste(args: &Value) -> Result<Value, String> {
    let p = resolve_path(req_str(args, "trace_path")?, false)?;
    analyze_session_waste(&p)
}

fn handle_standup(args: &Value, cfg: &SessionConfig) -> Result<Value, String> {
    let base = discover_sessions_dir(opt_str(args, "sessions_dir"), &cfg.sessions_dir)?;
    let days = opt_u64(args, "days", 1);
    let limit = opt_u64(args, "limit", 50) as usize;
    build_standup_digest(&base, days, limit)
}

fn handle_lint_docs(args: &Value, cfg: &SessionConfig) -> Result<Value, String> {
    let root = resolve_path(req_str(args, "root_path")?, false)?;
    lint_workspace_context_docs(&root, cfg)
}

fn handle_export_eval(args: &Value, cfg: &SessionConfig) -> Result<Value, String> {
    let trace = resolve_path(req_str(args, "trace_path")?, false)?;
    let out: Option<PathBuf> = opt_str(args, "output_path")
        .map(|raw| resolve_path(raw, false))
        .transpose()?;
    let redact = cfg.redact_before_export && opt_bool(args, "redact", true);
    export_eval_cases(&trace, out.as_deref(), redact)
}
