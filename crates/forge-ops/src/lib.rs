//! `zhuye_forge_ops` —— GitHub/GitLab PR/MR、Issue、CI Actions 与 Release Notes 生成 MCP 服务。

pub mod config;
pub mod forge_api;
pub mod git_notes;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{opt_str, opt_u64, readonly_tool, req_str, resolve_path, tool_json_result};

use crate::config::ForgeConfig;
use crate::forge_api::{inspect_pr, list_ci_runs, list_issues, list_prs};
use crate::git_notes::{detect_forge_repo, generate_release_notes};

/// 暴露全部 `forge_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "forge_repo_detect",
                "从本地 Git 仓库自动识别托管平台（GitHub/GitLab）、owner/repo 与当前分支。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "本地 Git 仓库根目录绝对路径" }
                    },
                    "required": ["root_path"]
                }),
            ),
            readonly_tool(
                "forge_pr_list",
                "查询 GitHub Pull Requests 或 GitLab Merge Requests 列表。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "本地 Git 仓库绝对路径；与 repo 二选一" },
                        "provider": { "type": "string", "enum": ["auto", "github", "gitlab"], "default": "auto" },
                        "repo": { "type": "string", "description": "owner/repo；省略时从 root_path git remote 提取" },
                        "state": { "type": "string", "enum": ["open", "closed", "all", "merged"], "default": "open" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                    }
                }),
            ),
            readonly_tool(
                "forge_pr_inspect",
                "查看指定 PR/MR 的正文详情、可合并状态与变更文件统计。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "本地 Git 仓库绝对路径；与 repo 二选一" },
                        "provider": { "type": "string", "enum": ["auto", "github", "gitlab"], "default": "auto" },
                        "repo": { "type": "string" },
                        "number": { "type": "integer", "minimum": 1 }
                    },
                    "required": ["number"]
                }),
            ),
            readonly_tool(
                "forge_issue_list",
                "检索 GitHub/GitLab Issues（支持按状态、标签过滤）。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "本地 Git 仓库绝对路径；与 repo 二选一" },
                        "provider": { "type": "string", "enum": ["auto", "github", "gitlab"], "default": "auto" },
                        "repo": { "type": "string" },
                        "state": { "type": "string", "enum": ["open", "closed", "all"], "default": "open" },
                        "labels": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                    }
                }),
            ),
            readonly_tool(
                "forge_ci_runs",
                "获取近期 GitHub Actions Workflow Runs 或 GitLab CI Pipelines 执行状态，快速定位失败流水线。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "本地 Git 仓库绝对路径；与 repo 二选一" },
                        "provider": { "type": "string", "enum": ["auto", "github", "gitlab"], "default": "auto" },
                        "repo": { "type": "string" },
                        "branch": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 15 }
                    }
                }),
            ),
            readonly_tool(
                "forge_release_notes",
                "完全离线解析本地 Git Conventional Commits（支持 from_ref..to_ref），生成分组 Release Notes Markdown。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "本地 Git 仓库根目录绝对路径" },
                        "from_ref": { "type": "string", "description": "起点 tag 或 commit；省略则自动取最近 tag" },
                        "to_ref": { "type": "string", "default": "HEAD" }
                    },
                    "required": ["root_path"]
                }),
            ),
        ]
    })
}

/// 异步分派 `forge_*` 工具调用。
pub async fn dispatch_tool(name: String, args: Value, cfg: ForgeConfig) -> Value {
    let res = match name.as_str() {
        "forge_repo_detect" => handle_detect(&args),
        "forge_pr_list" => {
            let resolved = resolve_target(&args);
            match resolved {
                Ok((prov, repo)) => {
                    let state = opt_str(&args, "state").unwrap_or("open");
                    let limit = opt_u64(&args, "limit", 20) as usize;
                    list_prs(&cfg, &prov, &repo, state, limit).await
                }
                Err(e) => Err(e),
            }
        }
        "forge_pr_inspect" => match resolve_target(&args) {
            Ok((prov, repo)) => {
                let number = args
                    .get("number")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "缺少必需参数 `number`".to_string());
                match number {
                    Ok(num) => inspect_pr(&cfg, &prov, &repo, num).await,
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        },
        "forge_issue_list" => match resolve_target(&args) {
            Ok((prov, repo)) => {
                let state = opt_str(&args, "state").unwrap_or("open");
                let labels = opt_str(&args, "labels");
                let limit = opt_u64(&args, "limit", 20) as usize;
                list_issues(&cfg, &prov, &repo, state, labels, limit).await
            }
            Err(e) => Err(e),
        },
        "forge_ci_runs" => match resolve_target(&args) {
            Ok((prov, repo)) => {
                let branch = opt_str(&args, "branch");
                let limit = opt_u64(&args, "limit", 15) as usize;
                list_ci_runs(&cfg, &prov, &repo, branch, limit).await
            }
            Err(e) => Err(e),
        },
        "forge_release_notes" => handle_release_notes(&args),
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}

fn handle_detect(args: &Value) -> Result<Value, String> {
    let root = resolve_path(req_str(args, "root_path")?, false)?;
    let info = detect_forge_repo(&root)?;
    serde_json::to_value(info).map_err(|e| format!("序列化失败: {e}"))
}

fn handle_release_notes(args: &Value) -> Result<Value, String> {
    let root = resolve_path(req_str(args, "root_path")?, false)?;
    let from_ref = opt_str(args, "from_ref");
    let to_ref = opt_str(args, "to_ref").unwrap_or("HEAD");
    generate_release_notes(&root, from_ref, to_ref)
}

fn resolve_target(args: &Value) -> Result<(String, String), String> {
    let explicit_prov = opt_str(args, "provider").unwrap_or("auto");
    let explicit_repo = opt_str(args, "repo").filter(|s| !s.trim().is_empty());
    if let Some(repo) = explicit_repo {
        let prov = if explicit_prov == "auto" {
            if let Some(root_raw) = opt_str(args, "root_path")
                && let Ok(root) = resolve_path(root_raw, false)
                && let Ok(detected) = detect_forge_repo(&root)
            {
                detected.provider
            } else {
                "github".to_string()
            }
        } else {
            explicit_prov.to_string()
        };
        return Ok((prov, repo.to_string()));
    }
    let root = resolve_path(req_str(args, "root_path")?, false)?;
    let detected = detect_forge_repo(&root)?;
    let prov = if explicit_prov == "auto" {
        detected.provider
    } else {
        explicit_prov.to_string()
    };
    Ok((prov, detected.repo_slug))
}
