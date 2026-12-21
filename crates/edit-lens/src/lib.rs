//! `edit-lens`：编辑后即时诊断。PostToolUse 钩子只注入「新出现」的诊断，主线程不必主动重跑 lint。

pub mod builtin;
pub mod config;
pub mod event;
pub mod external;
pub mod state;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    mutating_tool, opt_bool, opt_u64, readonly_tool, req_str, resolve_path_with_base,
    tool_json_result,
};

use crate::config::LensConfig;
use crate::external::{ToolEnv, detect_tools, relative_key};

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "lens_check",
                "对单个文件手动运行全部诊断（内置检查 + 项目已装的 linter / formatter），返回完整清单；`fix=true` 时允许格式化器写回。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "工作区内的文件路径" },
                        "fix": { "type": "boolean", "description": "运行格式化器写回（仅格式化器，不跑 linter 的自动修复）", "default": false }
                    },
                    "required": ["path"]
                }),
                false
            ),
            readonly_tool(
                "lens_tools",
                "探测本项目适用且本机可用的 linter / formatter，以及时间预算；不运行任何工具。",
                json!({ "type": "object", "properties": {} })
            ),
            mutating_tool(
                "lens_baseline",
                "查看或重置诊断基线（已报告过的问题不会在每次编辑后重复注入）。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["show", "clear", "forget"] },
                        "path": { "type": "string", "description": "action=forget 时要忘记的文件（相对工作区）" }
                    },
                    "required": ["action"]
                }),
                false
            ),
            readonly_tool(
                "lens_history",
                "查看近期的诊断历史（哪些文件被检查过、新增了多少诊断、是否自动格式化）。",
                json!({ "type": "object", "properties": { "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 50 } } })
            )
        ]
    })
}

/// 分发 MCP 工具调用（以当前工作目录为工作区根）。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &LensConfig) -> Value {
    dispatch_tool_at(
        name,
        args,
        cfg,
        &std::env::current_dir().unwrap_or_else(|_| ".".into()),
    )
}

/// 分发 MCP 工具调用（显式工作区根，便于测试）。
pub fn dispatch_tool_at(name: &str, args: &Value, cfg: &LensConfig, workspace: &Path) -> Value {
    let res: Result<Value, String> = match name {
        "lens_check" => lens_check(args, cfg, workspace),
        "lens_tools" => Ok(detect_tools(&ToolEnv::for_workspace(workspace, cfg))),
        "lens_baseline" => baseline_tool(args, workspace),
        "lens_history" => {
            let limit = opt_u64(args, "limit", 50).clamp(1, 500) as usize;
            let entries = state::read_history(workspace, limit);
            Ok(json!({ "total": entries.len(), "entries": entries }))
        }
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}

/// 相对路径按给定工作区解析，并要求落在工作区内。
fn workspace_file(raw: &str, workspace: &Path) -> Result<PathBuf, String> {
    let file = resolve_path_with_base(raw, false, workspace, None)?;
    // 不存在的文件交给后续检查给出「文件不存在」，而不是误报成越界
    if file.exists() && relative_key(workspace, &file).is_none() {
        return Err(format!(
            "安全限制：路径 {} 超出当前工作区 {}",
            file.display(),
            workspace.display()
        ));
    }
    Ok(file)
}

fn lens_check(args: &Value, cfg: &LensConfig, workspace: &Path) -> Result<Value, String> {
    let raw = req_str(args, "path")?;
    let file = workspace_file(raw, workspace)?;
    let fix = opt_bool(args, "fix", false);
    let outcome = event::check_file(&file, cfg, workspace, fix)?;
    Ok(json!({
        "path": file,
        "relative": outcome.relative,
        "skipped": outcome.skipped,
        "diagnostics": outcome.diagnostics,
        "new_count": outcome.fresh.len(),
        "fixed": outcome.fixed,
        "tools_ran": outcome.ran,
        "tools_skipped": outcome.skipped_tools,
    }))
}

fn baseline_tool(args: &Value, workspace: &Path) -> Result<Value, String> {
    let action = req_str(args, "action")?;
    match action {
        "show" => {
            let baseline = state::load_baseline(workspace);
            let total: usize = baseline.values().map(Vec::len).sum();
            let files: serde_json::Map<String, Value> = baseline
                .iter()
                .map(|(k, v)| (k.clone(), json!(v.len())))
                .collect();
            Ok(json!({ "files": files, "total_files": baseline.len(), "total": total }))
        }
        "clear" => {
            let cleared = state::load_baseline(workspace).len();
            state::save_baseline(workspace, &std::collections::BTreeMap::new())?;
            Ok(json!({ "cleared": cleared }))
        }
        "forget" => {
            let raw = req_str(args, "path")?;
            let file = workspace_file(raw, workspace)?;
            let key =
                relative_key(workspace, &file).unwrap_or_else(|| raw.trim().replace('\\', "/"));
            let mut baseline = state::load_baseline(workspace);
            let forgotten = baseline.remove(&key).map_or(0, |v| v.len());
            state::save_baseline(workspace, &baseline)?;
            Ok(json!({ "forgotten": forgotten, "path": key }))
        }
        other => Err(format!(
            "`action` 仅支持 show / clear / forget，收到 `{other}`"
        )),
    }
}
