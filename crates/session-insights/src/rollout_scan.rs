//! 会话 Rollout JSONL 扫描、浪费/循环诊断、每日工作摘要与脱敏评测夹具导出。

use std::collections::{BTreeMap, HashMap};
use std::fs::{File, Metadata};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use walkdir::WalkDir;
use zhuye_plugin_mcp::{atomic_write_bytes, expand_user_path, zhuye_home_dir};
use zhuye_sanitize::redact_string;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub path: String,
    pub file_name: String,
    pub modified_at: String,
    pub size_bytes: u64,
    pub workspace: Option<String>,
    pub user_turns: usize,
    pub assistant_turns: usize,
    pub tool_calls: usize,
    pub tool_errors: usize,
    pub first_prompt_preview: String,
}

#[derive(Debug, Clone)]
struct ParsedTrace {
    workspace: Option<String>,
    user_prompts: Vec<String>,
    assistant_answers: Vec<String>,
    tool_events: Vec<(String, String, bool, usize)>,
}

pub fn discover_sessions_dir(explicit: Option<&str>, cfg_dir: &str) -> Result<PathBuf, String> {
    if let Some(raw) = explicit.filter(|s| !s.trim().is_empty()) {
        return Ok(expand_user_path(raw));
    }
    if !cfg_dir.trim().is_empty() {
        return Ok(expand_user_path(cfg_dir));
    }
    if let Some(rollout_base) = std::env::var_os("ZHUYE_ROLLOUT_BASE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return Ok(rollout_base);
    }
    let home = zhuye_home_dir();
    for sub in ["sessions", "rollouts", "traces"] {
        let cand = home.join(sub);
        if cand.is_dir() {
            return Ok(cand);
        }
    }
    Ok(home.join("sessions"))
}

pub fn list_recent_sessions(base_dir: &Path, limit: usize) -> Result<Vec<SessionSummary>, String> {
    if !base_dir.exists() {
        return Ok(Vec::new());
    }
    let files = collect_jsonl_files(base_dir);
    let mut out = Vec::new();
    for (path, meta) in files.into_iter().take(limit.clamp(1, 200)) {
        let trace = parse_trace_file(&path);
        let modified_at = meta_modified_iso(&meta);
        let preview = trace
            .user_prompts
            .first()
            .map(|p| redact_string(&truncate_chars(p, 160)))
            .unwrap_or_default();
        let tool_errors = trace.tool_events.iter().filter(|e| e.2).count();
        out.push(SessionSummary {
            path: path.display().to_string(),
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            modified_at,
            size_bytes: meta.len(),
            workspace: trace.workspace.map(|w| redact_string(&w)),
            user_turns: trace.user_prompts.len(),
            assistant_turns: trace.assistant_answers.len(),
            tool_calls: trace.tool_events.len(),
            tool_errors,
            first_prompt_preview: preview,
        });
    }
    Ok(out)
}

pub fn analyze_session_waste(trace_path: &Path) -> Result<Value, String> {
    if !trace_path.is_file() {
        return Err(format!("会话文件不存在: {}", trace_path.display()));
    }
    let trace = parse_trace_file(trace_path);

    let mut per_tool_total: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_tool_errors: BTreeMap<String, usize> = BTreeMap::new();
    let mut repeated_calls: HashMap<String, usize> = HashMap::new();
    let mut consecutive_loops = Vec::new();
    let mut oversized_outputs = Vec::new();
    let mut prev_sig: Option<String> = None;
    let mut streak: usize = 0;

    for (idx, (tool, sig, is_err, bytes)) in trace.tool_events.iter().enumerate() {
        *per_tool_total.entry(tool.clone()).or_insert(0) += 1;
        if *is_err {
            *per_tool_errors.entry(tool.clone()).or_insert(0) += 1;
        }
        *repeated_calls.entry(sig.clone()).or_insert(0) += 1;

        if prev_sig.as_deref() == Some(sig.as_str()) {
            streak += 1;
            if streak == 3 {
                consecutive_loops.push(json!({
                    "index": idx,
                    "tool": tool,
                    "signature": redact_string(&truncate_chars(sig, 120)),
                }));
            }
        } else {
            prev_sig = Some(sig.clone());
            streak = 1;
        }

        if *bytes > 16 * 1024 {
            oversized_outputs.push(json!({
                "index": idx,
                "tool": tool,
                "bytes": bytes,
            }));
        }
    }

    let duplicate_tool_calls: Vec<Value> = repeated_calls
        .into_iter()
        .filter(|(_, count)| *count >= 3)
        .take(20)
        .map(|(sig, count)| {
            json!({
                "signature": redact_string(&truncate_chars(&sig, 120)),
                "count": count,
            })
        })
        .collect();

    let total_calls = trace.tool_events.len();
    let total_errors: usize = per_tool_errors.values().sum();
    let error_rate = if total_calls == 0 {
        0.0
    } else {
        (total_errors as f64 / total_calls as f64 * 1000.0).round() / 10.0
    };

    Ok(json!({
        "file": trace_path.display().to_string(),
        "userTurns": trace.user_prompts.len(),
        "assistantTurns": trace.assistant_answers.len(),
        "totalToolCalls": total_calls,
        "totalToolErrors": total_errors,
        "errorRatePercent": error_rate,
        "perToolCounts": per_tool_total,
        "perToolErrors": per_tool_errors,
        "consecutiveRetryLoops": consecutive_loops,
        "duplicateSignaturesGte3": duplicate_tool_calls,
        "oversizedOutputsGt16Kb": oversized_outputs,
    }))
}

pub fn build_standup_digest(base_dir: &Path, days: u64, limit: usize) -> Result<Value, String> {
    if !base_dir.exists() {
        return Ok(json!({
            "days": days,
            "sessionCount": 0,
            "markdown": format!("近 {days} 天在 `{}` 下未发现会话记录。", base_dir.display()),
        }));
    }
    let cutoff = Utc::now() - Duration::days(days.clamp(1, 90) as i64);
    let files = collect_jsonl_files(base_dir);
    let mut by_workspace: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut count = 0_usize;

    for (path, meta) in files {
        if count >= limit.clamp(1, 200) {
            break;
        }
        if let Ok(mod_t) = meta.modified() {
            let dt: DateTime<Utc> = mod_t.into();
            if dt < cutoff {
                continue;
            }
        }
        let trace = parse_trace_file(&path);
        let ws = trace
            .workspace
            .as_deref()
            .map(redact_string)
            .unwrap_or_else(|| "(未绑定工作区)".to_string());
        if let Some(first) = trace.user_prompts.first() {
            let clean = redact_string(&truncate_chars(first, 140)).replace('\n', " ");
            by_workspace.entry(ws).or_default().push(format!(
                "- {} （工具调用 {} 次）",
                clean,
                trace.tool_events.len()
            ));
            count += 1;
        }
    }

    let mut md = format!("## 近 {days} 天工程会话工作摘要（共 {count} 条会话）\n");
    for (ws, items) in &by_workspace {
        md.push_str(&format!("\n### 工作区：`{ws}`\n"));
        for item in items {
            md.push_str(item);
            md.push('\n');
        }
    }
    Ok(json!({
        "days": days,
        "sessionCount": count,
        "workspaces": by_workspace.keys().cloned().collect::<Vec<_>>(),
        "markdown": md,
    }))
}

pub fn export_eval_cases(
    trace_path: &Path,
    out_path: Option<&Path>,
    redact: bool,
) -> Result<Value, String> {
    if !trace_path.is_file() {
        return Err(format!("会话文件不存在: {}", trace_path.display()));
    }
    let trace = parse_trace_file(trace_path);
    let pair_count = trace.user_prompts.len().min(trace.assistant_answers.len());
    let mut lines = Vec::new();
    let mut cases = Vec::new();
    for i in 0..pair_count {
        let prompt_raw = &trace.user_prompts[i];
        let ref_raw = &trace.assistant_answers[i];
        let prompt = if redact {
            redact_string(prompt_raw)
        } else {
            prompt_raw.clone()
        };
        let reference = if redact {
            redact_string(ref_raw)
        } else {
            ref_raw.clone()
        };
        let case = json!({
            "id": format!("case-{}", i + 1),
            "input": prompt,
            "expectedContains": Vec::<String>::new(),
            "referenceOutput": reference,
        });
        lines.push(serde_json::to_string(&case).map_err(|e| format!("序列化失败: {e}"))?);
        cases.push(case);
    }

    let written_path = if let Some(target) = out_path {
        let body = format!("{}\n", lines.join("\n"));
        atomic_write_bytes(target, body.as_bytes())?;
        Some(target.display().to_string())
    } else {
        None
    };

    Ok(json!({
        "source": trace_path.display().to_string(),
        "exportedCount": cases.len(),
        "redacted": redact,
        "outputPath": written_path,
        "cases": cases,
    }))
}

fn collect_jsonl_files(base_dir: &Path) -> Vec<(PathBuf, Metadata)> {
    let mut items = Vec::new();
    for entry in WalkDir::new(base_dir)
        .follow_links(false)
        .max_depth(5)
        .into_iter()
        .flatten()
    {
        let p = entry.path();
        if !entry.file_type().is_file() {
            continue;
        }
        let is_jsonl = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
        if !is_jsonl {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            items.push((p.to_path_buf(), meta));
        }
    }
    items.sort_by(|a, b| {
        let ta = a.1.modified().ok();
        let tb = b.1.modified().ok();
        tb.cmp(&ta)
    });
    items
}

fn meta_modified_iso(meta: &Metadata) -> String {
    meta.modified()
        .ok()
        .map(|st| DateTime::<Utc>::from(st).to_rfc3339())
        .unwrap_or_default()
}

fn parse_trace_file(path: &Path) -> ParsedTrace {
    let mut out = ParsedTrace {
        workspace: None,
        user_prompts: Vec::new(),
        assistant_answers: Vec::new(),
        tool_events: Vec::new(),
    };
    let Ok(f) = File::open(path) else {
        return out;
    };
    let reader = BufReader::new(f);
    // 配对 ZhuYe RolloutRecord::Message 内嵌套的 ToolUse.id -> tool_events 下标，便于回填 ToolResult 的错误标记与输出字节数。
    let mut call_index_by_id: HashMap<String, usize> = HashMap::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if out.workspace.is_none() {
            out.workspace = v
                .get("workspace")
                .or_else(|| v.get("cwd"))
                .and_then(Value::as_str)
                .map(str::to_string);
        }

        let rec_type = v
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if rec_type == "session_meta" {
            continue;
        }

        let role = v
            .get("role")
            .or_else(|| v.get("kind"))
            .or_else(|| v.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();

        let text_content = v
            .get("content")
            .or_else(|| v.get("text"))
            .or_else(|| v.get("message"))
            .and_then(extract_text);

        if role == "user" {
            if let Some(t) = text_content
                .map(|s| strip_system_reminders(&s))
                .filter(|s| !s.is_empty())
            {
                out.user_prompts.push(t);
            }
        } else if role == "assistant"
            && let Some(t) = text_content
                .map(|s| strip_system_reminders(&s))
                .filter(|s| !s.is_empty())
        {
            out.assistant_answers.push(t);
        }

        // 解析 ZhuYe ContentBlock 数组中的 ToolUse / ToolResult（`RolloutRecord::Message` 格式）。
        let mut saw_nested_blocks = false;
        if let Some(blocks) = v.get("content").and_then(Value::as_array) {
            for block in blocks {
                let btype = block
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if btype == "tool_use" {
                    saw_nested_blocks = true;
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown_tool")
                        .to_string();
                    let args_str = block.get("args").map(Value::to_string).unwrap_or_default();
                    let sig = format!("{name}:{args_str}");
                    let idx = out.tool_events.len();
                    out.tool_events
                        .push((name, sig, false, block.to_string().len()));
                    if let Some(id) = block.get("id").and_then(Value::as_str)
                        && !id.is_empty()
                    {
                        call_index_by_id.insert(id.to_string(), idx);
                    }
                } else if btype == "tool_result" {
                    saw_nested_blocks = true;
                    let call_id = block.get("call_id").and_then(Value::as_str).unwrap_or("");
                    let output = block.get("output").unwrap_or(&Value::Null);
                    let is_err = output
                        .get("is_error")
                        .or_else(|| output.get("isError"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let result_bytes = output.to_string().len();
                    if let Some(&idx) = call_index_by_id.get(call_id)
                        && let Some(ev) = out.tool_events.get_mut(idx)
                    {
                        ev.2 |= is_err;
                        ev.3 = ev.3.max(result_bytes);
                    } else {
                        out.tool_events.push((
                            "tool_result".to_string(),
                            format!("tool_result:{call_id}"),
                            is_err,
                            result_bytes,
                        ));
                    }
                }
            }
        }

        // 回退兼容顶层扁平 JSONL 工具调用事件格式。
        if !saw_nested_blocks
            && (role.contains("tool")
                || v.get("tool_name").is_some()
                || v.get("toolName").is_some())
        {
            let name = v
                .get("tool_name")
                .or_else(|| v.get("toolName"))
                .or_else(|| v.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("unknown_tool")
                .to_string();
            let args_str = v
                .get("arguments")
                .or_else(|| v.get("args"))
                .or_else(|| v.get("input"))
                .map(|a| a.to_string())
                .unwrap_or_default();
            let is_err = v
                .get("is_error")
                .or_else(|| v.get("isError"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || v.get("error").is_some_and(|e| !e.is_null());
            let sig = format!("{name}:{args_str}");
            out.tool_events.push((name, sig, is_err, trimmed.len()));
        }
    }
    out
}

fn strip_system_reminders(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<system-reminder>") {
        out.push_str(&rest[..start]);
        if let Some(end_rel) = rest[start..].find("</system-reminder>") {
            rest = &rest[start + end_rel + "</system-reminder>".len()..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

fn extract_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(arr) => {
            let parts: Vec<String> = arr
                .iter()
                .filter_map(|item| {
                    if let Some(s) = item.as_str() {
                        return Some(s.to_string());
                    }
                    let btype = item.get("type").and_then(Value::as_str).unwrap_or("text");
                    if btype == "text" {
                        item.get("text").and_then(Value::as_str).map(str::to_string)
                    } else {
                        None
                    }
                })
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_waste_and_exports_redacted_cases() {
        let dir = tempfile::tempdir().expect("tempdir");
        let trace = dir.path().join("s1.jsonl");
        let lines = [
            json!({"workspace": "/tmp/demo", "role": "user", "content": "请用 token ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ123456 调试"}).to_string(),
            json!({"type": "tool_call", "toolName": "shell", "arguments": {"cmd": "ls"}, "isError": true}).to_string(),
            json!({"type": "tool_call", "toolName": "shell", "arguments": {"cmd": "ls"}, "isError": true}).to_string(),
            json!({"type": "tool_call", "toolName": "shell", "arguments": {"cmd": "ls"}, "isError": false}).to_string(),
            json!({"role": "assistant", "content": "已完成检查。"}).to_string(),
        ];
        std::fs::write(&trace, format!("{}\n", lines.join("\n"))).expect("write");

        let list = list_recent_sessions(dir.path(), 10).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tool_calls, 3);
        assert_eq!(list[0].tool_errors, 2);

        let waste = analyze_session_waste(&trace).expect("waste");
        assert_eq!(
            waste["consecutiveRetryLoops"]
                .as_array()
                .expect("loops")
                .len(),
            1
        );

        let out_jsonl = dir.path().join("eval.jsonl");
        let exported = export_eval_cases(&trace, Some(&out_jsonl), true).expect("export");
        assert_eq!(exported["exportedCount"].as_u64(), Some(1));
        let raw_out = std::fs::read_to_string(&out_jsonl).expect("read out");
        assert!(!raw_out.contains("ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ123456"));
    }

    #[test]
    fn parses_zhuye_rollout_records_with_tool_use_and_result() {
        let dir = tempfile::tempdir().expect("tempdir");
        let trace = dir.path().join("zhuye-session.jsonl");
        let lines = [
            json!({
                "type": "session_meta",
                "session_id": "01950000-0000-7000-8000-000000000001",
                "model": "openai/gpt-4o",
                "started_at": "2026-12-18T00:00:00Z",
                "workspace": "/Users/demo/workspace/app"
            })
            .to_string(),
            json!({
                "type": "message",
                "turn_id": "01950000-0000-7000-8000-000000000002",
                "role": "user",
                "content": [{ "type": "text", "text": "检查构建失败<system-reminder>internal</system-reminder>" }]
            })
            .to_string(),
            json!({
                "type": "message",
                "turn_id": "01950000-0000-7000-8000-000000000002",
                "role": "assistant",
                "content": [
                    { "type": "tool_use", "id": "call-1", "name": "bash", "args": { "cmd": "cargo test" } },
                    { "type": "tool_use", "id": "call-2", "name": "bash", "args": { "cmd": "cargo test" } },
                    { "type": "tool_use", "id": "call-3", "name": "bash", "args": { "cmd": "cargo test" } }
                ]
            })
            .to_string(),
            json!({
                "type": "message",
                "turn_id": "01950000-0000-7000-8000-000000000002",
                "role": "tool",
                "content": [
                    { "type": "tool_result", "call_id": "call-1", "output": { "is_error": true, "content": [{ "type": "text", "text": "err" }] } },
                    { "type": "tool_result", "call_id": "call-2", "output": { "is_error": true, "content": [{ "type": "text", "text": "err" }] } },
                    { "type": "tool_result", "call_id": "call-3", "output": { "is_error": false, "content": [{ "type": "text", "text": "ok" }] } }
                ]
            })
            .to_string(),
            json!({
                "type": "message",
                "turn_id": "01950000-0000-7000-8000-000000000002",
                "role": "assistant",
                "content": [{ "type": "text", "text": "已定位并修复问题。" }]
            })
            .to_string(),
        ];
        std::fs::write(&trace, format!("{}\n", lines.join("\n"))).expect("write");

        let list = list_recent_sessions(dir.path(), 10).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(
            list[0].workspace.as_deref(),
            Some("/Users/demo/workspace/app")
        );
        assert_eq!(list[0].first_prompt_preview, "检查构建失败");
        assert_eq!(list[0].tool_calls, 3);
        assert_eq!(list[0].tool_errors, 2);

        let waste = analyze_session_waste(&trace).expect("waste");
        assert_eq!(waste["perToolCounts"]["bash"].as_u64(), Some(3));
        assert_eq!(waste["perToolErrors"]["bash"].as_u64(), Some(2));
        assert_eq!(
            waste["consecutiveRetryLoops"]
                .as_array()
                .expect("loops")
                .len(),
            1
        );
    }
}
