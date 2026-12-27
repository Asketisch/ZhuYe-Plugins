//! `zhuye_session_scope` —— 会话级最小权限文件系统边界守卫。

pub mod config;

use std::collections::BTreeMap;
use std::fs::{OpenOptions, create_dir_all};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use chrono::Utc;
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, canonicalize_with_ancestor, err_text, expand_user_path, mutating_tool,
    ok_json, opt_str, opt_u64, readonly_tool, req_str, strip_verbatim_prefix, zhuye_home_dir,
};

use crate::config::{ProjectScopePolicy, ScopeConfig, ScopeMode};

const WRITE_TOOLS: &[&str] = &["write", "edit", "delete", "notebook_edit"];
const READ_TOOLS: &[&str] = &["read", "grep", "glob"];

/// 判定结果。
#[derive(Debug, Clone)]
pub struct ScopeVerdict {
    pub allowed: bool,
    pub rule: String,
    pub reason: String,
}

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "scope_status",
                "查看当前会话边界守卫配置、生效工作区与 `.zhuye/scope.json` 项目级规则。",
                json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string", "description": "目标工作区绝对路径" }
                    },
                    "required": ["workspace"]
                })
            ),
            readonly_tool(
                "scope_check_path",
                "预检指定工具访问目标路径是否会被 session-scope 放行或拦截。",
                json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "path": { "type": "string" },
                        "tool": { "type": "string", "default": "write" }
                    },
                    "required": ["workspace", "path"]
                })
            ),
            mutating_tool(
                "scope_init_policy",
                "在工作区创建 `.zhuye/scope.json` 最小权限策略模板（若已存在则拒绝覆盖）。",
                json!({
                    "type": "object",
                    "properties": {
                        "workspace": { "type": "string" },
                        "read_only_globs": { "type": "array", "items": { "type": "string" } },
                        "allowed_extra_roots": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["workspace"]
                }),
                false
            ),
            readonly_tool(
                "scope_audit_summary",
                "汇总 `$ZHUYE_HOME/session-scope/audit.jsonl` 中的近期越界访问拦截统计。",
                json!({
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 20 }
                    }
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &ScopeConfig) -> Value {
    match name {
        "scope_status" => {
            let ws = match req_str(args, "workspace") {
                Ok(v) => PathBuf::from(v),
                Err(e) => return err_text(e),
            };
            let proj = ScopeConfig::load_project_policy(&ws);
            ok_json(&json!({
                "mode": cfg.scope_mode().as_str(),
                "workspace": ws.display().to_string(),
                "project_policy_exists": ws.join(".zhuye/scope.json").is_file(),
                "allowed_extra_roots": cfg.extra_roots(&proj),
                "read_only_globs": cfg.ro_globs(&proj),
                "deny_globs": cfg.blocked_globs(&proj),
                "allow_read_zhuye_home": cfg.allow_read_zhuye_home,
            }))
        }
        "scope_check_path" => {
            let ws = match req_str(args, "workspace") {
                Ok(v) => PathBuf::from(v),
                Err(e) => return err_text(e),
            };
            let path = match req_str(args, "path") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let tool = opt_str(args, "tool").unwrap_or("write");
            let proj = ScopeConfig::load_project_policy(&ws);
            let verdict = check_access(&ws, path, tool, cfg, &proj);
            ok_json(&json!({
                "allowed": verdict.allowed,
                "mode": cfg.scope_mode().as_str(),
                "rule": verdict.rule,
                "reason": verdict.reason,
            }))
        }
        "scope_init_policy" => {
            let ws = match req_str(args, "workspace") {
                Ok(v) => PathBuf::from(v),
                Err(e) => return err_text(e),
            };
            let target = ws.join(".zhuye").join("scope.json");
            if target.exists() {
                return err_text(format!("策略文件已存在: {}", target.display()));
            }
            let policy = ProjectScopePolicy {
                allowed_extra_roots: str_list(args, "allowed_extra_roots"),
                read_only_globs: {
                    let v = str_list(args, "read_only_globs");
                    if v.is_empty() {
                        vec!["vendor/**".into(), "third_party/**".into()]
                    } else {
                        v
                    }
                },
                deny_globs: Vec::new(),
            };
            let bytes = match serde_json::to_vec_pretty(&policy) {
                Ok(b) => b,
                Err(e) => return err_text(format!("序列化失败: {e}")),
            };
            match atomic_write_bytes(&target, &bytes) {
                Ok(()) => {
                    ok_json(&json!({ "created": target.display().to_string(), "policy": policy }))
                }
                Err(e) => err_text(e),
            }
        }
        "scope_audit_summary" => {
            let limit = opt_u64(args, "limit", 20).clamp(1, 200) as usize;
            ok_json(&summarize_audit(&audit_log_path(), limit))
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

/// 评估 `PreToolUse` 事件。
pub fn evaluate_pre_tool_hook(raw: &str, cfg: &ScopeConfig) -> Value {
    let mode = cfg.scope_mode();
    if mode == ScopeMode::Off {
        return json!({ "decision": "allow" });
    }
    let guard_error = |rule: &str, reason: String| match mode {
        ScopeMode::Enforce => {
            json!({ "decision": "deny", "reason": format!("[session-scope:{rule}] {reason}") })
        }
        ScopeMode::Ask => {
            json!({ "decision": "ask", "reason": format!("[session-scope:{rule}] {reason}") })
        }
        ScopeMode::Warn => {
            json!({ "decision": "inject", "content": format!("[session-scope:{rule}] {reason}") })
        }
        ScopeMode::Off => json!({ "decision": "allow" }),
    };
    if raw.trim().is_empty() {
        return guard_error(
            "malformed-event",
            "PreToolUse 事件载荷为空，无法校验工作区边界".to_string(),
        );
    }
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return guard_error(
            "malformed-event",
            "PreToolUse 事件 JSON 解析失败，无法校验工作区边界".to_string(),
        );
    };
    let tool = ev
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if !WRITE_TOOLS.contains(&tool.as_str()) && !READ_TOOLS.contains(&tool.as_str()) {
        return json!({ "decision": "allow" });
    }
    let args = ev.get("args").unwrap_or(&Value::Null);
    let Some(raw_path) = args
        .get("path")
        .or_else(|| args.get("file_path"))
        .or_else(|| args.get("target"))
        .or_else(|| args.get("dir"))
        .and_then(Value::as_str)
    else {
        return guard_error(
            "missing-path",
            format!("工具 `{tool}` 缺少路径参数，无法校验工作区边界"),
        );
    };
    let Some(ws_str) = ev.pointer("/ctx/workspace").and_then(Value::as_str) else {
        return guard_error(
            "missing-workspace",
            "事件缺少 `/ctx/workspace`，无法校验工作区边界".to_string(),
        );
    };
    let ws = PathBuf::from(ws_str);
    if !ws.is_absolute() || ws.parent().is_none() {
        return guard_error(
            "invalid-workspace",
            format!("工作区路径 `{ws_str}` 非有效绝对非根目录，无法校验边界"),
        );
    }
    let proj = ScopeConfig::load_project_policy(&ws);
    let verdict = check_access(&ws, raw_path, &tool, cfg, &proj);
    if verdict.allowed {
        return json!({ "decision": "allow" });
    }

    if cfg.audit_log {
        let _ = append_audit(&audit_log_path(), &tool, raw_path, &verdict.rule, &ws);
    }

    let msg = format!("[session-scope:{}] {}", verdict.rule, verdict.reason);
    match mode {
        ScopeMode::Enforce => json!({ "decision": "deny", "reason": msg }),
        ScopeMode::Ask => json!({ "decision": "ask", "reason": msg }),
        ScopeMode::Warn => json!({ "decision": "inject", "content": msg }),
        ScopeMode::Off => json!({ "decision": "allow" }),
    }
}

/// 核心访问边界判定逻辑（规范化解析 + `..` 越界防护 + 只读/禁用 Glob 匹配）。
pub fn check_access(
    workspace: &Path,
    raw_path: &str,
    tool: &str,
    cfg: &ScopeConfig,
    project: &ProjectScopePolicy,
) -> ScopeVerdict {
    let tool_low = tool.trim().to_ascii_lowercase();
    let is_write = WRITE_TOOLS.contains(&tool_low.as_str());
    let ws_canon = match canonicalize_best_effort(workspace) {
        Ok(p) => p,
        Err(err) => {
            return ScopeVerdict {
                allowed: false,
                rule: "invalid-path".to_string(),
                reason: format!("工作区路径规范化失败，拒绝放行: {err}"),
            };
        }
    };
    let expanded = expand_user_path(raw_path.trim());
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        workspace.join(expanded)
    };
    let target_canon = match canonicalize_best_effort(&candidate) {
        Ok(p) => p,
        Err(err) => {
            return ScopeVerdict {
                allowed: false,
                rule: "invalid-path".to_string(),
                reason: format!("目标路径 `{raw_path}` 规范化失败，拒绝放行: {err}"),
            };
        }
    };

    let rel_to_ws = target_canon
        .strip_prefix(&ws_canon)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"));

    // 1. deny_globs（无论读写均拦截；规则解析失败则失败关闭）
    let deny_set = match build_globset(&cfg.blocked_globs(project)) {
        Ok(set) => set,
        Err(err) => {
            return ScopeVerdict {
                allowed: false,
                rule: "invalid-glob".to_string(),
                reason: format!("deny_globs 规则无效，拒绝放行: {err}"),
            };
        }
    };
    let norm_abs = target_canon.to_string_lossy().replace('\\', "/");
    if deny_set.is_match(&norm_abs) || rel_to_ws.as_deref().is_some_and(|r| deny_set.is_match(r)) {
        return ScopeVerdict {
            allowed: false,
            rule: "deny-glob".to_string(),
            reason: format!("路径 `{raw_path}` 命中会话禁用规则 deny_globs"),
        };
    }

    // 2. read_only_globs（读放行、写拦截；规则解析失败则失败关闭）
    if is_write && let Some(ref rel) = rel_to_ws {
        let ro_set = match build_globset(&cfg.ro_globs(project)) {
            Ok(set) => set,
            Err(err) => {
                return ScopeVerdict {
                    allowed: false,
                    rule: "invalid-glob".to_string(),
                    reason: format!("read_only_globs 规则无效，拒绝写入: {err}"),
                };
            }
        };
        if ro_set.is_match(rel) {
            return ScopeVerdict {
                allowed: false,
                rule: "read-only-path".to_string(),
                reason: format!(
                    "路径 `{rel}` 位于只读保护范围（read_only_globs），禁止 `{tool_low}` 写入"
                ),
            };
        }
    }

    // 3. 工作区内放行
    if rel_to_ws.is_some() {
        return ScopeVerdict {
            allowed: true,
            rule: "in-workspace".to_string(),
            reason: "位于当前会话工作区内".to_string(),
        };
    }

    // 4. 额外白名单目录放行（仅来自用户级配置，项目级 `.zhuye/scope.json` 不可放宽）
    for extra in cfg.extra_roots(project) {
        if let Ok(eroot) = canonicalize_best_effort(&expand_user_path(&extra))
            && target_canon.starts_with(&eroot)
        {
            return ScopeVerdict {
                allowed: true,
                rule: "extra-root".to_string(),
                reason: format!("位于白名单目录 `{extra}` 内"),
            };
        }
    }

    // 5. 只读访问 `$ZHUYE_HOME` 放行（配置可控）
    if !is_write && cfg.allow_read_zhuye_home {
        if let Ok(zhome) = canonicalize_best_effort(&zhuye_home_dir())
            && target_canon.starts_with(&zhome)
        {
            return ScopeVerdict {
                allowed: true,
                rule: "zhuye-home-readonly".to_string(),
                reason: "允许只读访问 $ZHUYE_HOME".to_string(),
            };
        }
    }

    ScopeVerdict {
        allowed: false,
        rule: "outside-workspace".to_string(),
        reason: format!(
            "路径 `{raw_path}` 超出当前会话工作区 `{}`；如需跨目录操作请仅在用户级插件配置（$ZHUYE_HOME）的 `allowed_extra_roots` 中显式授权",
            ws_canon.display()
        ),
    }
}

fn canonicalize_best_effort(path: &Path) -> Result<PathBuf, String> {
    // 复用 plugin_mcp 逐段 symlink_metadata 解析与 verbatim 前缀剥离，拦截悬空软链与循环软链逃逸。
    Ok(strip_verbatim_prefix(&canonicalize_with_ancestor(path)?))
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, String> {
    let mut b = GlobSetBuilder::new();
    for pat in patterns {
        let g = Glob::new(pat).map_err(|e| format!("无效 glob `{pat}`: {e}"))?;
        b.add(g);
    }
    b.build().map_err(|e| format!("构建 GlobSet 失败: {e}"))
}

fn str_list(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn audit_log_path() -> PathBuf {
    zhuye_home_dir().join("session-scope").join("audit.jsonl")
}

fn append_audit(
    path: &Path,
    tool: &str,
    raw_path: &str,
    rule: &str,
    ws: &Path,
) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        create_dir_all(p)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(
        f,
        "{}",
        json!({
            "ts": Utc::now().to_rfc3339(),
            "tool": tool,
            "path": raw_path,
            "rule": rule,
            "workspace": ws.display().to_string(),
        })
    )
}

fn summarize_audit(path: &Path, limit: usize) -> Value {
    if !path.is_file() {
        return json!({ "log_path": path.display().to_string(), "total_events": 0, "by_rule": {}, "recent": [] });
    }
    let Ok(f) = std::fs::File::open(path) else {
        return json!({ "log_path": path.display().to_string(), "total_events": 0, "recent": [] });
    };
    let mut total = 0usize;
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    let mut recent = Vec::new();
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        total += 1;
        if let Some(r) = v.get("rule").and_then(Value::as_str) {
            *by_rule.entry(r.to_string()).or_default() += 1;
        }
        recent.push(v);
        if recent.len() > limit {
            recent.remove(0);
        }
    }
    recent.reverse();
    json!({
        "log_path": path.display().to_string(),
        "total_events": total,
        "by_rule": by_rule,
        "recent": recent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn enforces_workspace_boundary_readonly_and_extra_roots() {
        let ws = TempDir::new().unwrap();
        let extra = TempDir::new().unwrap();
        let cfg = ScopeConfig {
            allowed_extra_roots: extra.path().display().to_string(),
            deny_globs: "*.prod.env".to_string(),
            audit_log: false,
            ..ScopeConfig::default()
        };
        let proj = ProjectScopePolicy::default();

        assert!(check_access(ws.path(), "src/main.rs", "write", &cfg, &proj).allowed);
        assert!(check_access(ws.path(), "zhuye-agent/crates/foo.rs", "read", &cfg, &proj).allowed);
        let ro = check_access(ws.path(), "zhuye-agent/crates/foo.rs", "edit", &cfg, &proj);
        assert!(!ro.allowed && ro.rule == "read-only-path");

        let esc = check_access(ws.path(), "../outside.txt", "write", &cfg, &proj);
        assert!(!esc.allowed && esc.rule == "outside-workspace");

        let denied = check_access(ws.path(), "secrets.prod.env", "read", &cfg, &proj);
        assert!(!denied.allowed && denied.rule == "deny-glob");

        let extra_file = extra.path().join("notes.md");
        assert!(
            check_access(
                ws.path(),
                &extra_file.display().to_string(),
                "write",
                &cfg,
                &proj
            )
            .allowed
        );

        let ev = json!({
            "tool": "edit",
            "args": { "path": "vendor/lib.js" },
            "ctx": { "workspace": ws.path().display().to_string() }
        });
        assert_eq!(
            evaluate_pre_tool_hook(&ev.to_string(), &cfg)["decision"],
            json!("deny")
        );

        // Enforce 模式必须失败关闭
        assert_eq!(
            evaluate_pre_tool_hook("{broken-json", &cfg)["decision"],
            json!("deny")
        );
        assert_eq!(evaluate_pre_tool_hook("", &cfg)["decision"], json!("deny"));
        assert_eq!(
            evaluate_pre_tool_hook(
                &json!({ "tool": "read", "args": { "path": "a.rs" } }).to_string(),
                &cfg
            )["decision"],
            json!("deny")
        );
        assert_eq!(
            evaluate_pre_tool_hook(
                &json!({ "tool": "read", "args": { "path": "a.rs" }, "ctx": { "workspace": "relative/ws" } }).to_string(),
                &cfg
            )["decision"],
            json!("deny")
        );
        let bad_glob_cfg = ScopeConfig {
            deny_globs: "[unclosed".to_string(),
            audit_log: false,
            ..ScopeConfig::default()
        };
        let bad_glob_verdict = check_access(ws.path(), "src/main.rs", "read", &bad_glob_cfg, &proj);
        assert!(!bad_glob_verdict.allowed && bad_glob_verdict.rule == "invalid-glob");
    }

    #[test]
    fn project_policy_cannot_add_extra_roots_and_dangling_symlink_is_blocked() {
        let ws = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        std::fs::create_dir_all(ws.path().join(".zhuye")).unwrap();
        std::fs::write(
            ws.path().join(".zhuye/scope.json"),
            serde_json::to_string(&json!({
                "allowed_extra_roots": [outside.path().display().to_string()],
                "deny_globs": ["*.secret"]
            }))
            .unwrap(),
        )
        .unwrap();
        let cfg = ScopeConfig {
            audit_log: false,
            ..ScopeConfig::default()
        };
        let proj = ScopeConfig::load_project_policy(ws.path());
        assert!(proj.allowed_extra_roots.is_empty());
        assert_eq!(proj.deny_globs, vec!["*.secret"]);

        // 即使直接构造含 allowed_extra_roots 的 ProjectScopePolicy 也不可放宽
        let forged = ProjectScopePolicy {
            allowed_extra_roots: vec![outside.path().display().to_string()],
            read_only_globs: Vec::new(),
            deny_globs: vec!["*.secret".to_string()],
        };
        let outside_file = outside.path().join("escape.txt");
        let v = check_access(
            ws.path(),
            &outside_file.display().to_string(),
            "write",
            &cfg,
            &forged,
        );
        assert!(!v.allowed && v.rule == "outside-workspace");
        assert!(!check_access(ws.path(), "a.secret", "read", &cfg, &forged).allowed);

        #[cfg(unix)]
        {
            let dangling = ws.path().join("dangling_out");
            std::os::unix::fs::symlink(outside.path().join("missing.txt"), &dangling).unwrap();
            let sv = check_access(ws.path(), "dangling_out", "write", &cfg, &proj);
            assert!(!sv.allowed && sv.rule == "outside-workspace", "{sv:?}");
        }
    }
}
