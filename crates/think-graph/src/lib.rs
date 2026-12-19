//! `zhuye_think_graph` —— 对标 `@modelcontextprotocol/server-sequential-thinking` 的
//! 结构化推理暂存区与审计修订图谱插件。

pub mod config;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, err_text, mutating_tool, ok_json, ok_text, opt_bool, opt_str, opt_u64,
    readonly_tool, req_str,
};

use crate::config::ThinkGraphConfig;

/// 单个推理节点（保留完整修订与分支谱系）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThoughtNode {
    pub id: u64,
    pub branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revises_id: Option<u64>,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hypothesis: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    pub confidence: f64,
    pub next_thought_needed: bool,
    pub created_at: String,
}

/// 持久化推理会话文档。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasoningSession {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub updated_at: String,
    pub next_id: u64,
    pub branches: Vec<String>,
    pub thoughts: Vec<ThoughtNode>,
}

impl ReasoningSession {
    fn new(session_id: String, title: Option<String>) -> Self {
        Self {
            session_id,
            title,
            updated_at: Utc::now().to_rfc3339(),
            next_id: 1,
            branches: vec!["main".to_string()],
            thoughts: Vec::new(),
        }
    }

    fn superseded_ids(&self) -> HashSet<u64> {
        self.thoughts.iter().filter_map(|t| t.revises_id).collect()
    }
}

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "think_step",
                "向指定推理会话追加一条编号思考步骤，支持标注置信度（0..1）、假设、证据以及是否仍需继续推理。",
                json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string", "description": "会话标识（仅允许字母、数字、_、-、.）" },
                        "thought": { "type": "string", "description": "当前推理步骤正文" },
                        "branch": { "type": "string", "default": "main", "description": "所属推理分支" },
                        "parent_id": { "type": "integer", "minimum": 1, "description": "可选：显式父节点 ID（默认挂接该分支最新节点）" },
                        "hypothesis": { "type": "string", "description": "可选：当前提出的假设" },
                        "evidence": { "type": "string", "description": "可选：支撑或反驳该假设的证据" },
                        "confidence": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.6 },
                        "next_thought_needed": { "type": "boolean", "default": true },
                        "title": { "type": "string", "description": "可选：设置或更新会话标题" }
                    },
                    "required": ["session_id", "thought"]
                }),
                false,
            ),
            mutating_tool(
                "think_branch",
                "从已有思考节点分叉出一条备选假设分支，并写入该分支的首条推理步骤。",
                json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "from_thought_id": { "type": "integer", "minimum": 1, "description": "分叉起点节点 ID" },
                        "branch": { "type": "string", "description": "新分支名称（不得与现有分支空值冲突）" },
                        "thought": { "type": "string", "description": "备选路径的首条思考" },
                        "hypothesis": { "type": "string" },
                        "evidence": { "type": "string" },
                        "confidence": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.5 },
                        "next_thought_needed": { "type": "boolean", "default": true }
                    },
                    "required": ["session_id", "from_thought_id", "branch", "thought"]
                }),
                false,
            ),
            mutating_tool(
                "think_revise",
                "对已有思考节点追加修订记录（保留原始节点与 `revises_id` 审计谱系，不覆写历史）。",
                json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "revises_id": { "type": "integer", "minimum": 1, "description": "被修订的旧节点 ID" },
                        "thought": { "type": "string", "description": "修订后的思考内容" },
                        "hypothesis": { "type": "string" },
                        "evidence": { "type": "string" },
                        "confidence": { "type": "number", "minimum": 0, "maximum": 1, "default": 0.7 },
                        "next_thought_needed": { "type": "boolean", "default": true }
                    },
                    "required": ["session_id", "revises_id", "thought"]
                }),
                false,
            ),
            readonly_tool(
                "think_tree",
                "以结构化 JSON、Markdown 缩进树或 Mermaid flowchart 导出推理图谱（含分支与修订边）。",
                json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "format": { "type": "string", "enum": ["markdown", "mermaid", "json"], "default": "markdown" }
                    },
                    "required": ["session_id"]
                }),
            ),
            readonly_tool(
                "think_summarize",
                "生成紧凑推理摘要：最新有效结论、未收口分支、假设与证据状态及待继续节点。",
                json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" }
                    },
                    "required": ["session_id"]
                }),
            ),
            mutating_tool(
                "think_clear",
                "破坏性操作：清空并删除指定推理会话的持久化记录。",
                json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" }
                    },
                    "required": ["session_id"]
                }),
                true,
            ),
        ]
    })
}

/// 分发同步 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &ThinkGraphConfig) -> Value {
    let dir = cfg.resolved_storage_dir();
    dispatch_tool_in_dir(name, args, cfg, &dir)
}

/// 可注入持久化目录的工具分发入口，便于单测隔离。
pub fn dispatch_tool_in_dir(
    name: &str,
    args: &Value,
    cfg: &ThinkGraphConfig,
    storage_dir: &Path,
) -> Value {
    let session_id = match req_str(args, "session_id") {
        Ok(v) => v,
        Err(e) => return err_text(e),
    };
    let path = match session_file_path(storage_dir, session_id) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };

    match name {
        "think_step" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let content = match req_str(args, "thought") {
                Ok(v) => v.to_string(),
                Err(e) => return err_text(e),
            };
            let branch = match validate_branch(opt_str(args, "branch").unwrap_or("main")) {
                Ok(b) => b,
                Err(e) => return err_text(e),
            };
            let mut session = match load_or_create(&path, session_id, opt_str(args, "title")) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            if session.thoughts.len() >= cfg.max_thoughts {
                return err_text(format!(
                    "会话 `{session_id}` 已达到最大节点数上限 ({})",
                    cfg.max_thoughts
                ));
            }
            if let Some(title) = opt_str(args, "title") {
                session.title = Some(title.to_string());
            }
            let explicit_parent = args.get("parent_id").and_then(|v| {
                if v.is_null() {
                    None
                } else {
                    Some(opt_u64(args, "parent_id", 0))
                }
            });
            let parent_id = if let Some(pid) = explicit_parent {
                if pid == 0 || !session.thoughts.iter().any(|t| t.id == pid) {
                    return err_text(format!("parent_id={pid} 在会话 `{session_id}` 中不存在"));
                }
                Some(pid)
            } else {
                session
                    .thoughts
                    .iter()
                    .rev()
                    .find(|t| t.branch == branch)
                    .map(|t| t.id)
            };
            if !session.branches.iter().any(|b| b == &branch) {
                session.branches.push(branch.clone());
            }
            let node = ThoughtNode {
                id: session.next_id,
                branch,
                parent_id,
                revises_id: None,
                content,
                hypothesis: opt_str(args, "hypothesis").map(str::to_string),
                evidence: opt_str(args, "evidence").map(str::to_string),
                confidence: opt_confidence(args, 0.6),
                next_thought_needed: opt_bool(args, "next_thought_needed", true),
                created_at: Utc::now().to_rfc3339(),
            };
            session.next_id += 1;
            session.updated_at = Utc::now().to_rfc3339();
            session.thoughts.push(node.clone());
            if let Err(e) = save_session(&path, &session) {
                return err_text(e);
            }
            ok_json(&json!({
                "session_id": session.session_id,
                "node": node,
                "total_thoughts": session.thoughts.len(),
                "branches": session.branches,
            }))
        }
        "think_branch" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let from_id = opt_u64(args, "from_thought_id", 0);
            if from_id == 0 {
                return err_text("缺少必需参数 `from_thought_id`（必须 >= 1）");
            }
            let branch = match req_str(args, "branch").and_then(validate_branch) {
                Ok(b) => b,
                Err(e) => return err_text(e),
            };
            let content = match req_str(args, "thought") {
                Ok(v) => v.to_string(),
                Err(e) => return err_text(e),
            };
            let mut session = match load_existing(&path, session_id) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            if session.thoughts.len() >= cfg.max_thoughts {
                return err_text(format!(
                    "会话 `{session_id}` 已达到最大节点数上限 ({})",
                    cfg.max_thoughts
                ));
            }
            if !session.thoughts.iter().any(|t| t.id == from_id) {
                return err_text(format!(
                    "分叉起点 from_thought_id={from_id} 在会话 `{session_id}` 中不存在"
                ));
            }
            if !session.branches.iter().any(|b| b == &branch) {
                session.branches.push(branch.clone());
            }
            let node = ThoughtNode {
                id: session.next_id,
                branch,
                parent_id: Some(from_id),
                revises_id: None,
                content,
                hypothesis: opt_str(args, "hypothesis").map(str::to_string),
                evidence: opt_str(args, "evidence").map(str::to_string),
                confidence: opt_confidence(args, 0.5),
                next_thought_needed: opt_bool(args, "next_thought_needed", true),
                created_at: Utc::now().to_rfc3339(),
            };
            session.next_id += 1;
            session.updated_at = Utc::now().to_rfc3339();
            session.thoughts.push(node.clone());
            if let Err(e) = save_session(&path, &session) {
                return err_text(e);
            }
            ok_json(&json!({
                "session_id": session.session_id,
                "forked_from": from_id,
                "node": node,
                "branches": session.branches,
            }))
        }
        "think_revise" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let revises_id = opt_u64(args, "revises_id", 0);
            if revises_id == 0 {
                return err_text("缺少必需参数 `revises_id`（必须 >= 1）");
            }
            let content = match req_str(args, "thought") {
                Ok(v) => v.to_string(),
                Err(e) => return err_text(e),
            };
            let mut session = match load_existing(&path, session_id) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            if session.thoughts.len() >= cfg.max_thoughts {
                return err_text(format!(
                    "会话 `{session_id}` 已达到最大节点数上限 ({})",
                    cfg.max_thoughts
                ));
            }
            let Some(orig) = session
                .thoughts
                .iter()
                .find(|t| t.id == revises_id)
                .cloned()
            else {
                return err_text(format!(
                    "被修订节点 revises_id={revises_id} 在会话 `{session_id}` 中不存在"
                ));
            };
            let node = ThoughtNode {
                id: session.next_id,
                branch: orig.branch,
                parent_id: Some(orig.id),
                revises_id: Some(orig.id),
                content,
                hypothesis: opt_str(args, "hypothesis")
                    .map(str::to_string)
                    .or(orig.hypothesis),
                evidence: opt_str(args, "evidence").map(str::to_string),
                confidence: opt_confidence(args, 0.7),
                next_thought_needed: opt_bool(args, "next_thought_needed", true),
                created_at: Utc::now().to_rfc3339(),
            };
            session.next_id += 1;
            session.updated_at = Utc::now().to_rfc3339();
            session.thoughts.push(node.clone());
            if let Err(e) = save_session(&path, &session) {
                return err_text(e);
            }
            ok_json(&json!({
                "session_id": session.session_id,
                "revises_id": revises_id,
                "node": node,
                "total_thoughts": session.thoughts.len(),
            }))
        }
        "think_tree" => {
            let session = match load_existing(&path, session_id) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            let fmt = opt_str(args, "format")
                .unwrap_or("markdown")
                .to_ascii_lowercase();
            match fmt.as_str() {
                "json" => ok_json(&serde_json::to_value(&session).unwrap_or_default()),
                "mermaid" => ok_text(render_mermaid(&session)),
                _ => ok_text(render_markdown_tree(&session)),
            }
        }
        "think_summarize" => {
            let session = match load_existing(&path, session_id) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            ok_json(&build_summary(&session))
        }
        "think_clear" => {
            if !cfg.allow_writes {
                return err_text("插件配置已关闭 allow_writes");
            }
            let cleared = if path.is_file() {
                if let Err(e) = std::fs::remove_file(&path) {
                    return err_text(format!("删除会话文件失败: {e}"));
                }
                true
            } else {
                false
            };
            ok_json(&json!({
                "session_id": session_id,
                "cleared": cleared,
            }))
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

/// 生成 Mermaid `flowchart TD` 推理图谱（节点标签全部加双引号并转义特殊字符）。
pub fn render_mermaid(session: &ReasoningSession) -> String {
    let superseded = session.superseded_ids();
    let mut out = String::from("flowchart TD\n");
    for t in &session.thoughts {
        let status = if superseded.contains(&t.id) {
            "superseded"
        } else if t.next_thought_needed {
            "open"
        } else {
            "done"
        };
        let snippet = truncate_chars(&t.content.replace('\n', " "), 42);
        let label = format!(
            "#{} [{}] {} ({:.0}%)",
            t.id,
            t.branch,
            snippet,
            t.confidence * 100.0
        )
        .replace('"', "'")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
        let tag = match status {
            "superseded" => " [已修订]",
            "done" => " [收敛]",
            _ => "",
        };
        out.push_str(&format!("    T{}[\"{label}{tag}\"]\n", t.id));
    }
    for t in &session.thoughts {
        if let Some(pid) = t.parent_id {
            if t.revises_id == Some(pid) {
                out.push_str(&format!("    T{pid} -.->|\"revises\"| T{}\n", t.id));
            } else {
                out.push_str(&format!("    T{pid} --> T{}\n", t.id));
            }
        }
    }
    out
}

/// 生成缩进式 Markdown 推理树。
pub fn render_markdown_tree(session: &ReasoningSession) -> String {
    let superseded = session.superseded_ids();
    let mut children: BTreeMap<Option<u64>, Vec<&ThoughtNode>> = BTreeMap::new();
    for t in &session.thoughts {
        children.entry(t.parent_id).or_default().push(t);
    }
    let mut out = format!(
        "# 推理会话 `{}`{}\n\n分支: {} · 节点: {}（已修订 {}）\n\n",
        session.session_id,
        session
            .title
            .as_deref()
            .map(|t| format!(" — {t}"))
            .unwrap_or_default(),
        session.branches.join(", "),
        session.thoughts.len(),
        superseded.len()
    );
    let mut visited = HashSet::new();
    render_subtree(&children, None, 0, &superseded, &mut visited, &mut out);
    // 兜底渲染可能因外部手改产生的孤立节点
    for t in &session.thoughts {
        if !visited.contains(&t.id) {
            render_single_line(t, 0, &superseded, &mut out);
        }
    }
    out
}

fn render_subtree(
    children: &BTreeMap<Option<u64>, Vec<&ThoughtNode>>,
    parent: Option<u64>,
    depth: usize,
    superseded: &HashSet<u64>,
    visited: &mut HashSet<u64>,
    out: &mut String,
) {
    let Some(list) = children.get(&parent) else {
        return;
    };
    for node in list {
        if !visited.insert(node.id) {
            continue;
        }
        render_single_line(node, depth, superseded, out);
        render_subtree(children, Some(node.id), depth + 1, superseded, visited, out);
    }
}

fn render_single_line(
    node: &ThoughtNode,
    depth: usize,
    superseded: &HashSet<u64>,
    out: &mut String,
) {
    let indent = "  ".repeat(depth);
    let mut tags = Vec::new();
    tags.push(format!("`{}`", node.branch));
    tags.push(format!("{:.0}%", node.confidence * 100.0));
    if let Some(rid) = node.revises_id {
        tags.push(format!("修订#{rid}"));
    }
    if superseded.contains(&node.id) {
        tags.push("已修订".to_string());
    } else if !node.next_thought_needed {
        tags.push("已收敛".to_string());
    }
    out.push_str(&format!(
        "{indent}- **#{}** [{}] {}\n",
        node.id,
        tags.join(" · "),
        node.content.replace('\n', " ")
    ));
    if let Some(h) = &node.hypothesis {
        out.push_str(&format!("{indent}  - 假设: {h}\n"));
    }
    if let Some(e) = &node.evidence {
        out.push_str(&format!("{indent}  - 证据: {e}\n"));
    }
}

/// 生成紧凑推理摘要 JSON。
pub fn build_summary(session: &ReasoningSession) -> Value {
    let superseded = session.superseded_ids();
    let active: Vec<&ThoughtNode> = session
        .thoughts
        .iter()
        .filter(|t| !superseded.contains(&t.id))
        .collect();
    let unresolved: Vec<Value> = active
        .iter()
        .filter(|t| t.next_thought_needed)
        .map(|t| {
            json!({
                "id": t.id,
                "branch": t.branch,
                "confidence": t.confidence,
                "content": truncate_chars(&t.content, 120),
            })
        })
        .collect();
    let mut latest_by_branch = serde_json::Map::new();
    for b in &session.branches {
        if let Some(last) = active.iter().rev().find(|t| t.branch == *b) {
            latest_by_branch.insert(
                b.clone(),
                json!({
                    "id": last.id,
                    "confidence": last.confidence,
                    "next_thought_needed": last.next_thought_needed,
                    "content": last.content,
                }),
            );
        }
    }
    let hypotheses: Vec<Value> = active
        .iter()
        .filter(|t| t.hypothesis.is_some())
        .map(|t| {
            json!({
                "id": t.id,
                "branch": t.branch,
                "hypothesis": t.hypothesis,
                "evidence": t.evidence,
                "confidence": t.confidence,
                "verified": t.evidence.is_some(),
            })
        })
        .collect();
    let conclusion = active
        .iter()
        .rev()
        .find(|t| !t.next_thought_needed)
        .map(|t| {
            json!({
                "id": t.id,
                "branch": t.branch,
                "confidence": t.confidence,
                "content": t.content,
            })
        });
    json!({
        "session_id": session.session_id,
        "title": session.title,
        "total_thoughts": session.thoughts.len(),
        "active_thoughts": active.len(),
        "superseded_thoughts": superseded.len(),
        "branches": session.branches,
        "conclusion": conclusion,
        "latest_by_branch": latest_by_branch,
        "hypotheses": hypotheses,
        "unresolved_count": unresolved.len(),
        "unresolved": unresolved,
    })
}

fn validate_session_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return Err("session_id 长度须在 1..=80 字符之间".to_string());
    }
    if trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(format!(
            "非法 session_id `{trimmed}`：仅允许 ASCII 字母、数字及 `_` `-` `.` 且不得包含 `..`"
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_branch(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("branch 名称长度须在 1..=64 字符之间".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '.'))
    {
        return Err(format!("非法分支名 `{trimmed}`"));
    }
    Ok(trimmed.to_string())
}

fn session_file_path(storage_dir: &Path, session_id: &str) -> Result<PathBuf, String> {
    let clean = validate_session_id(session_id)?;
    Ok(storage_dir.join(format!("{clean}.json")))
}

fn load_or_create(
    path: &Path,
    session_id: &str,
    title: Option<&str>,
) -> Result<ReasoningSession, String> {
    if path.is_file() {
        load_existing(path, session_id)
    } else {
        Ok(ReasoningSession::new(
            session_id.to_string(),
            title.map(str::to_string),
        ))
    }
}

fn load_existing(path: &Path, session_id: &str) -> Result<ReasoningSession, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("未找到推理会话 `{session_id}`（可先调用 think_step 创建）"))?;
    serde_json::from_str(&text).map_err(|e| format!("解析会话 `{session_id}` 失败: {e}"))
}

fn save_session(path: &Path, session: &ReasoningSession) -> Result<(), String> {
    let bytes =
        serde_json::to_vec_pretty(session).map_err(|e| format!("序列化推理会话失败: {e}"))?;
    atomic_write_bytes(path, &bytes)
}

fn opt_confidence(args: &Value, default: f64) -> f64 {
    args.get("confidence")
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
        })
        .filter(|n| n.is_finite())
        .unwrap_or(default)
        .clamp(0.0, 1.0)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn parse_ok(resp: &Value) -> Value {
        assert_eq!(resp["isError"], json!(false), "unexpected error: {resp}");
        let text = resp["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn step_revise_branch_tree_mermaid_and_summarize() {
        let dir = TempDir::new().unwrap();
        let cfg = ThinkGraphConfig::default();

        let s1 = parse_ok(&dispatch_tool_in_dir(
            "think_step",
            &json!({
                "session_id": "arch-decision",
                "title": "选择缓存方案",
                "thought": "先评估进程内 LRU 与 SQLite WAL 持久缓存",
                "hypothesis": "SQLite 足以满足单机读多写少场景",
                "confidence": 0.65,
                "next_thought_needed": true
            }),
            &cfg,
            dir.path(),
        ));
        assert_eq!(s1["node"]["id"], json!(1));

        let r2 = parse_ok(&dispatch_tool_in_dir(
            "think_revise",
            &json!({
                "session_id": "arch-decision",
                "revises_id": 1,
                "thought": "修订：实测写入频率高于预期，需启用 WAL 与批量提交",
                "evidence": "压测显示 fsync 占 78% 延迟",
                "confidence": 0.82,
                "next_thought_needed": true
            }),
            &cfg,
            dir.path(),
        ));
        assert_eq!(r2["node"]["id"], json!(2));
        assert_eq!(r2["node"]["revises_id"], json!(1));

        let b3 = parse_ok(&dispatch_tool_in_dir(
            "think_branch",
            &json!({
                "session_id": "arch-decision",
                "from_thought_id": 2,
                "branch": "alt-lru",
                "thought": "备选分支：只缓存热点 1000 条到内存，其余直读源站",
                "confidence": 0.55,
                "next_thought_needed": false
            }),
            &cfg,
            dir.path(),
        ));
        assert_eq!(b3["node"]["id"], json!(3));
        assert_eq!(b3["node"]["branch"], json!("alt-lru"));

        let mermaid = dispatch_tool_in_dir(
            "think_tree",
            &json!({ "session_id": "arch-decision", "format": "mermaid" }),
            &cfg,
            dir.path(),
        );
        let mtext = mermaid["content"][0]["text"].as_str().unwrap();
        assert!(mtext.starts_with("flowchart TD"));
        assert!(mtext.contains("T1 -.->|\"revises\"| T2"));
        assert!(mtext.contains("T2 --> T3"));
        assert!(mtext.contains("[已修订]"));
        assert!(mtext.contains("[收敛]"));

        let summary = parse_ok(&dispatch_tool_in_dir(
            "think_summarize",
            &json!({ "session_id": "arch-decision" }),
            &cfg,
            dir.path(),
        ));
        assert_eq!(summary["total_thoughts"], json!(3));
        assert_eq!(summary["active_thoughts"], json!(2));
        assert_eq!(summary["superseded_thoughts"], json!(1));
        assert_eq!(summary["conclusion"]["id"], json!(3));
        assert_eq!(summary["unresolved_count"], json!(1));
        assert_eq!(summary["hypotheses"][0]["verified"], json!(true));

        let cleared = parse_ok(&dispatch_tool_in_dir(
            "think_clear",
            &json!({ "session_id": "arch-decision" }),
            &cfg,
            dir.path(),
        ));
        assert_eq!(cleared["cleared"], json!(true));
    }

    #[test]
    fn rejects_traversal_session_id_and_missing_parent() {
        let dir = TempDir::new().unwrap();
        let cfg = ThinkGraphConfig::default();

        let bad_id = dispatch_tool_in_dir(
            "think_step",
            &json!({ "session_id": "../escape", "thought": "boom" }),
            &cfg,
            dir.path(),
        );
        assert_eq!(bad_id["isError"], json!(true));

        let bad_parent = dispatch_tool_in_dir(
            "think_step",
            &json!({ "session_id": "ok-1", "parent_id": 99, "thought": "orphan" }),
            &cfg,
            dir.path(),
        );
        assert_eq!(bad_parent["isError"], json!(true));
    }
}
