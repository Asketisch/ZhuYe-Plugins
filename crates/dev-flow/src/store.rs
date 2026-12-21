//! 主题台账的落盘：`.zhuye/flow/<id>.json` 是唯一事实源。
//!
//! 长对话会被压缩，模型会忘记自己问过什么；台账放在磁盘上，访谈就能跨会话续上。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::atomic_write_bytes;

/// 回答引用的文档位置；`quote` 是记录时那一行的原文。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// 相对工作区的路径。
    pub path: String,
    pub line: usize,
    pub quote: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub dimension: String,
    pub question: String,
    /// `open`（问了没答）、`answered`、`deferred`（带着默认假设推迟）。
    pub status: String,
    /// 没回答时是否挡住「就绪」。
    pub blocking: bool,
    #[serde(default)]
    pub answer: Option<String>,
    /// 回答放行了但含糊（`allow_vague` 打开时才可能为真）。
    #[serde(default)]
    pub vague: bool,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub assumption: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    /// 被修订掉的旧回答，按时间顺序。
    #[serde(default)]
    pub history: Vec<String>,
    pub at: u64,
}

/// 完成声明的证据：要么是一段代码位置，要么是一条跑过的命令。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub line: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Topic {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub goal: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub notes: Vec<Note>,
}

impl Topic {
    /// 至少有一个已回答或已推迟的问题的维度。
    pub fn covered_dimensions(&self) -> BTreeSet<&str> {
        self.questions
            .iter()
            .filter(|question| question.status != "open")
            .map(|question| question.dimension.as_str())
            .collect()
    }

    pub fn open_blocking(&self) -> usize {
        self.questions
            .iter()
            .filter(|question| question.status == "open" && question.blocking)
            .count()
    }

    pub fn open_questions(&self) -> usize {
        self.questions
            .iter()
            .filter(|question| question.status == "open")
            .count()
    }

    /// 下一个 `q<N>`：取现有最大编号加一，避免历史里出现过更大的号时撞名。
    pub fn next_question_id(&self) -> String {
        let max = self
            .questions
            .iter()
            .filter_map(|question| {
                question
                    .id
                    .strip_prefix('q')
                    .and_then(|n| n.parse::<u64>().ok())
            })
            .max()
            .unwrap_or(0);
        format!("q{}", max + 1)
    }

    pub fn next_note_id(&self) -> String {
        let max = self
            .notes
            .iter()
            .filter_map(|note| {
                note.id
                    .strip_prefix('n')
                    .and_then(|n| n.parse::<u64>().ok())
            })
            .max()
            .unwrap_or(0);
        format!("n{}", max + 1)
    }
}

fn flow_dir(workspace: &Path) -> PathBuf {
    workspace.join(".zhuye").join("flow")
}

/// id 会成为文件名，所以只放行小写字母、数字、`-`、`_`。
pub fn validate_id(raw: &str) -> Result<&str, String> {
    let valid = (2..=48).contains(&raw.len())
        && raw.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
        && raw
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric());
    if valid {
        Ok(raw)
    } else {
        Err(format!(
            "id 只能由小写字母、数字、`-`、`_` 组成（2–48 个字符），收到的是: {raw}"
        ))
    }
}

pub fn exists(workspace: &Path, id: &str) -> bool {
    flow_dir(workspace).join(format!("{id}.json")).is_file()
}

pub fn load(workspace: &Path, id: &str) -> Result<Topic, String> {
    let path = flow_dir(workspace).join(format!("{id}.json"));
    let bytes = std::fs::read(&path).map_err(|_| {
        format!("主题不存在: {id}（用 flow_start 新建，或用 flow_status 列出已有主题）")
    })?;
    let topic: Topic =
        serde_json::from_slice(&bytes).map_err(|e| format!("主题 {id} 的台账无法解析: {e}"))?;
    if topic.id != id {
        return Err(format!(
            "主题 {id} 的文件内容对不上（文件里是 `{}`）",
            topic.id
        ));
    }
    Ok(topic)
}

pub fn save(workspace: &Path, topic: &mut Topic) -> Result<(), String> {
    topic.updated_at = now_secs();
    let bytes = serde_json::to_string_pretty(topic).map_err(|e| format!("序列化台账失败: {e}"))?;
    atomic_write_bytes(
        &flow_dir(workspace).join(format!("{}.json", topic.id)),
        bytes.as_bytes(),
    )
}

/// 全部主题，按 id 排序；读不出来的文件跳过而不是让整个调用失败。
pub fn list(workspace: &Path) -> Vec<Topic> {
    let Ok(entries) = std::fs::read_dir(flow_dir(workspace)) else {
        return Vec::new();
    };
    let mut topics: Vec<Topic> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<Topic>(&bytes).ok())
        .collect();
    topics.sort_by(|a, b| a.id.cmp(&b.id));
    topics
}

pub fn next_id(workspace: &Path) -> String {
    (1..=9999)
        .map(|n| format!("topic-{n:03}"))
        .find(|id| !exists(workspace, id))
        .unwrap_or_else(|| format!("topic-{}", now_secs()))
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
