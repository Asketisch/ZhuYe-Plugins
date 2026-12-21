//! 证据账本：按工件追加 / 查询未知项、注释与发现（JSONL，对标 REA 的 unknowns 账本）。
//!
//! 账本文件按不可信输入处理：损坏行跳过，任何位置都不 panic；只追加不改写，更新即追加新修订。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};

/// 新增一条笔记的输入。
#[derive(Debug, Clone, Serialize)]
pub struct NoteInput {
    pub artifact: String,
    pub sha256: Option<String>,
    pub kind: String,
    pub title: String,
    pub text: String,
    pub tags: Vec<String>,
}

/// JSONL 账本。
pub struct Ledger {
    pub path: PathBuf,
}

const MAX_RECORDS: usize = 20_000;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// 12 位十六进制的笔记 id：时间戳与标题的 FNV 指纹，无需随机源也不会在同一毫秒内重复。
fn new_id(title: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in nanos
        .to_le_bytes()
        .iter()
        .chain(title.as_bytes())
        .chain(std::process::id().to_le_bytes().iter())
    {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("n-{h:012x}")
}

impl Ledger {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn read_all(&self) -> Result<Vec<Value>, String> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("无法读取账本 {}: {e}", self.path.display())),
        };
        Ok(raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .take(MAX_RECORDS)
            .collect())
    }

    /// 追加一行；每条记录压成一行，文本里的换行由 JSON 转义。
    fn append(&self, rec: &Value) -> Result<(), String> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建账本目录 {}: {e}", parent.display()))?;
        }
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("无法打开账本 {}: {e}", self.path.display()))?;
        let line = serde_json::to_string(rec).map_err(|e| e.to_string())?;
        file.write_all(line.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|e| format!("无法写入账本 {}: {e}", self.path.display()))
    }

    /// 追加笔记；给出 `id` 时更新既有笔记（如改状态、补注释）。
    ///
    /// 账本只追加：更新会沿用原 id 与创建时间，以新一行记录新修订，查询时只取每个 id 的最新修订。
    pub fn add(
        &self,
        input: NoteInput,
        id: Option<String>,
        status: Option<String>,
    ) -> Result<Value, String> {
        let stamp = now();
        let status = status.unwrap_or_else(|| "open".to_string());
        let rec = match id {
            Some(id) => {
                let records = self.read_all()?;
                let prev = records
                    .iter()
                    .rev()
                    .find(|r| r.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .ok_or_else(|| format!("未找到笔记 {id}"))?;
                let mut rec = prev.clone();
                rec["artifact"] = json!(input.artifact);
                if let Some(sha) = input.sha256 {
                    rec["sha256"] = json!(sha);
                }
                rec["kind"] = json!(input.kind);
                rec["title"] = json!(input.title);
                rec["text"] = json!(input.text);
                rec["tags"] = json!(input.tags);
                rec["status"] = json!(status);
                rec["updated_at"] = json!(stamp);
                rec
            }
            None => {
                if self.read_all()?.len() >= MAX_RECORDS {
                    return Err(format!("账本已满（{MAX_RECORDS} 条），请先归档"));
                }
                json!({
                    "id": new_id(&input.title),
                    "artifact": input.artifact,
                    "sha256": input.sha256,
                    "kind": input.kind,
                    "title": input.title,
                    "text": input.text,
                    "tags": input.tags,
                    "status": status,
                    "created_at": stamp,
                    "updated_at": stamp,
                })
            }
        };
        self.append(&rec)?;
        Ok(rec)
    }

    /// 按工件 / 类型 / 状态过滤，按时间倒序返回最近 `limit` 条。
    pub fn list(
        &self,
        artifact: Option<&str>,
        kind: Option<&str>,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Value, String> {
        let records = self.read_all()?;
        let matches = |r: &&Value| {
            artifact.is_none_or(|a| r.get("artifact").and_then(Value::as_str) == Some(a))
                && kind.is_none_or(|k| r.get("kind").and_then(Value::as_str) == Some(k))
                && status.is_none_or(|s| r.get("status").and_then(Value::as_str) == Some(s))
        };
        // 倒序遍历时首次遇到某 id 即为其最新修订；修订不重复列出
        let mut seen = Vec::new();
        let out: Vec<Value> = records
            .iter()
            .rev()
            .filter(|r| {
                let id = r.get("id").and_then(Value::as_str).map(str::to_string);
                let fresh = id.as_ref().is_none_or(|i| !seen.contains(i));
                if fresh && let Some(i) = id.as_ref() {
                    seen.push(i.clone());
                }
                fresh && matches(r)
            })
            .take(limit.min(1000))
            .cloned()
            .collect();
        Ok(Value::Array(out))
    }
}
