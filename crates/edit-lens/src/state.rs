//! 基线与历史：`.zhuye/lens/baseline.json` 与 `.zhuye/lens/history.jsonl`。
//!
//! 都按不可信输入处理：缺失或损坏当作空；写入失败不影响诊断本身（调用方 best-effort）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use zhuye_plugin_mcp::atomic_write_bytes;

/// 历史压缩后保留的条数；超过 `HISTORY_COMPACT_AT` 行时触发压缩。
const HISTORY_KEEP: usize = 500;
const HISTORY_COMPACT_AT: usize = 1000;

pub fn state_dir(workspace: &Path) -> PathBuf {
    workspace.join(".zhuye/lens")
}

/// 每个文件（工作区相对键）当前已知的诊断指纹。
pub fn load_baseline(workspace: &Path) -> BTreeMap<String, Vec<String>> {
    std::fs::read(state_dir(workspace).join("baseline.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_baseline(
    workspace: &Path,
    baseline: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(baseline).map_err(|e| e.to_string())?;
    atomic_write_bytes(&state_dir(workspace).join("baseline.json"), &bytes)
        .map_err(|e| format!("无法写入诊断基线: {e}"))
}

/// 追加一条历史；过长时只保留最近 `HISTORY_KEEP` 条。
pub fn append_history(workspace: &Path, entry: &Value) -> Result<(), String> {
    let path = state_dir(workspace).join("history.jsonl");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<&str> = existing.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() >= HISTORY_COMPACT_AT {
        lines.drain(..lines.len() - HISTORY_KEEP);
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&entry.to_string());
    out.push('\n');
    atomic_write_bytes(&path, out.as_bytes()).map_err(|e| format!("无法写入诊断历史: {e}"))
}

/// 最近的历史，新的在前。
pub fn read_history(workspace: &Path, limit: usize) -> Vec<Value> {
    let mut entries: Vec<Value> =
        std::fs::read_to_string(state_dir(workspace).join("history.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
    entries.reverse();
    entries.truncate(limit);
    entries
}

/// 历史条目的骨架。
pub fn history_entry(
    relative: &str,
    event: &str,
    tool: &str,
    diagnostics: usize,
    fresh: usize,
    fixed: &[String],
) -> Value {
    json!({
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "path": relative,
        "event": event,
        "tool": tool,
        "diagnostics": diagnostics,
        "fresh": fresh,
        "fixed": fixed,
    })
}
