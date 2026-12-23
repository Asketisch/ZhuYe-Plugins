//! SQLite FTS5（BM25）本地上下文沙箱与压缩节省账本。

use std::path::Path;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// 单次分块最大行数与重叠行数。
const CHUNK_LINES: usize = 60;
const CHUNK_OVERLAP: usize = 8;
/// 单次归档或索引允许的最大原始字节数（16 MiB）。
const MAX_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;

/// SQLite 忙等待超时（毫秒），必须严格小于 `plugins/output-compactor/hooks/hooks.json` 的 `timeout`（5s）。
pub const SQLITE_BUSY_TIMEOUT_MS: u64 = 2500;

/// 封装 SQLite FTS5 索引库。
pub struct ContextStore {
    conn: Connection,
}

impl ContextStore {
    /// 打开或创建数据库并初始化表结构（开启 WAL、2.5s 忙等待与私密权限）。
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            zhuye_plugin_mcp::ensure_private_dir(parent)?;
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("打开 FTS5 数据库 {} 失败: {e}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        let _ = conn.busy_timeout(Duration::from_millis(SQLITE_BUSY_TIMEOUT_MS));
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS docs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source TEXT NOT NULL,
                category TEXT NOT NULL,
                workspace TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL,
                byte_len INTEGER NOT NULL,
                line_count INTEGER NOT NULL,
                sha256 TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
                doc_id UNINDEXED,
                chunk_idx UNINDEXED,
                start_line UNINDEXED,
                end_line UNINDEXED,
                content,
                tokenize = 'unicode61'
            );
            CREATE TABLE IF NOT EXISTS savings_ledger (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts TEXT NOT NULL,
                workspace TEXT NOT NULL DEFAULT '',
                tool TEXT NOT NULL,
                category TEXT NOT NULL,
                bytes_before INTEGER NOT NULL,
                bytes_after INTEGER NOT NULL,
                doc_id INTEGER
            );",
        )
        .map_err(|e| format!("初始化 FTS5 表结构失败: {e}"))?;
        Ok(Self { conn })
    }

    /// 将原始文本分块写入 FTS5 索引，返回 `doc_id`。
    pub fn archive_text(
        &self,
        source: &str,
        category: &str,
        workspace: &str,
        text: &str,
    ) -> Result<i64, String> {
        let bounded = if text.len() > MAX_ARCHIVE_BYTES {
            let mut end = MAX_ARCHIVE_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            &text[..end]
        } else {
            text
        };
        let mut hasher = Sha256::new();
        hasher.update(bounded.as_bytes());
        let sha = hex::encode(hasher.finalize());
        let line_count = bounded.lines().count();
        let now = Utc::now().to_rfc3339();

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("开启事务失败: {e}"))?;
        tx.execute(
            "INSERT INTO docs (source, category, workspace, created_at, byte_len, line_count, sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                source,
                category,
                workspace,
                now,
                bounded.len() as i64,
                line_count as i64,
                sha
            ],
        )
        .map_err(|e| format!("写入 docs 表失败: {e}"))?;
        let doc_id = tx.last_insert_rowid();

        let lines: Vec<&str> = bounded.lines().collect();
        if lines.is_empty() {
            tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
            return Ok(doc_id);
        }
        let step = CHUNK_LINES.saturating_sub(CHUNK_OVERLAP).max(1);
        let mut start = 0usize;
        let mut chunk_idx = 0usize;
        while start < lines.len() {
            let end = (start + CHUNK_LINES).min(lines.len());
            let chunk = lines[start..end].join("\n");
            tx.execute(
                "INSERT INTO chunks_fts (doc_id, chunk_idx, start_line, end_line, content)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    doc_id,
                    chunk_idx as i64,
                    (start + 1) as i64,
                    end as i64,
                    chunk
                ],
            )
            .map_err(|e| format!("写入 FTS5 分块失败: {e}"))?;
            if end == lines.len() {
                break;
            }
            start += step;
            chunk_idx += 1;
        }
        tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
        Ok(doc_id)
    }

    /// 记录一次压缩节省事件。
    pub fn record_savings(
        &self,
        workspace: &str,
        tool: &str,
        category: &str,
        bytes_before: usize,
        bytes_after: usize,
        doc_id: Option<i64>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO savings_ledger (ts, workspace, tool, category, bytes_before, bytes_after, doc_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    Utc::now().to_rfc3339(),
                    workspace,
                    tool,
                    category,
                    bytes_before as i64,
                    bytes_after as i64,
                    doc_id
                ],
            )
            .map_err(|e| format!("记录节省账本失败: {e}"))?;
        Ok(())
    }

    /// 执行 BM25 全文检索，返回带高亮片段与来源行号的命中列表。
    pub fn search(
        &self,
        query: &str,
        doc_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Value>, String> {
        let fts_q = sanitize_fts_query(query);
        if fts_q.is_empty() {
            return Err("查询关键词不能为空".to_string());
        }
        let lim = limit.clamp(1, 50) as i64;
        let sql = if doc_id.is_some() {
            "SELECT c.doc_id, d.source, d.category, c.start_line, c.end_line,
                    snippet(chunks_fts, 4, '[', ']', ' … ', 24) AS snip,
                    bm25(chunks_fts) AS score
             FROM chunks_fts c
             JOIN docs d ON d.id = c.doc_id
             WHERE chunks_fts MATCH ?1 AND c.doc_id = ?2
             ORDER BY score ASC
             LIMIT ?3"
        } else {
            "SELECT c.doc_id, d.source, d.category, c.start_line, c.end_line,
                    snippet(chunks_fts, 4, '[', ']', ' … ', 24) AS snip,
                    bm25(chunks_fts) AS score
             FROM chunks_fts c
             JOIN docs d ON d.id = c.doc_id
             WHERE chunks_fts MATCH ?1
             ORDER BY score ASC
             LIMIT ?2"
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| format!("准备 FTS5 检索失败: {e}"))?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(json!({
                "doc_id": row.get::<_, i64>(0)?,
                "source": row.get::<_, String>(1)?,
                "category": row.get::<_, String>(2)?,
                "start_line": row.get::<_, i64>(3)?,
                "end_line": row.get::<_, i64>(4)?,
                "snippet": row.get::<_, String>(5)?,
                "bm25_score": (row.get::<_, f64>(6)? * 1000.0).round() / 1000.0,
            }))
        };
        let rows = if let Some(id) = doc_id {
            stmt.query_map(params![fts_q, id, lim], map_row)
        } else {
            stmt.query_map(params![fts_q, lim], map_row)
        }
        .map_err(|e| format!("执行 FTS5 检索失败: {e}"))?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| format!("读取检索结果失败: {e}"))?);
        }
        Ok(out)
    }

    /// 按行区间读取归档文档原始内容。
    pub fn get_lines(
        &self,
        doc_id: i64,
        start_line: usize,
        end_line: usize,
    ) -> Result<Value, String> {
        let (source, category, total_lines): (String, String, i64) = self
            .conn
            .query_row(
                "SELECT source, category, line_count FROM docs WHERE id = ?1",
                params![doc_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| format!("未找到 doc_id={doc_id}"))?;
        let s = start_line.max(1) as i64;
        let e = end_line.max(s as usize).min(s as usize + 400) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT start_line, end_line, content FROM chunks_fts
                 WHERE doc_id = ?1 AND end_line >= ?2 AND start_line <= ?3
                 ORDER BY chunk_idx ASC",
            )
            .map_err(|err| format!("查询分块失败: {err}"))?;
        let rows = stmt
            .query_map(params![doc_id, s, e], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|err| format!("读取分块失败: {err}"))?;
        let mut assembled: Vec<(i64, String)> = Vec::new();
        for row in rows {
            let (cs, _ce, content) = row.map_err(|err| format!("解码分块失败: {err}"))?;
            for (offset, line) in content.lines().enumerate() {
                let lineno = cs + offset as i64;
                if lineno >= s && lineno <= e && !assembled.iter().any(|(n, _)| *n == lineno) {
                    assembled.push((lineno, line.to_string()));
                }
            }
        }
        assembled.sort_by_key(|(n, _)| *n);
        let body = assembled
            .iter()
            .map(|(n, l)| format!("{n}: {l}"))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(json!({
            "doc_id": doc_id,
            "source": source,
            "category": category,
            "total_lines": total_lines,
            "returned_range": [s, e.min(total_lines.max(s))],
            "content": body,
        }))
    }

    /// 列出最近归档/索引的文档。
    pub fn list_docs(&self, limit: usize) -> Result<Vec<Value>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, source, category, created_at, byte_len, line_count
                 FROM docs ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| format!("查询 docs 失败: {e}"))?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200) as i64], |r| {
                Ok(json!({
                    "doc_id": r.get::<_, i64>(0)?,
                    "source": r.get::<_, String>(1)?,
                    "category": r.get::<_, String>(2)?,
                    "created_at": r.get::<_, String>(3)?,
                    "byte_len": r.get::<_, i64>(4)?,
                    "line_count": r.get::<_, i64>(5)?,
                }))
            })
            .map_err(|e| format!("遍历 docs 失败: {e}"))?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| format!("读取 doc 行失败: {e}"))?);
        }
        Ok(out)
    }

    /// 汇总压缩节省统计。
    pub fn stats(&self) -> Result<Value, String> {
        let (doc_count, total_indexed_bytes): (i64, i64) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(byte_len), 0) FROM docs",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| format!("统计 docs 失败: {e}"))?;
        let (events, before_sum, after_sum): (i64, i64, i64) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(bytes_before), 0), COALESCE(SUM(bytes_after), 0) FROM savings_ledger",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| format!("统计 savings_ledger 失败: {e}"))?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT category, COUNT(*), COALESCE(SUM(bytes_before), 0), COALESCE(SUM(bytes_after), 0)
                 FROM savings_ledger GROUP BY category ORDER BY SUM(bytes_before - bytes_after) DESC",
            )
            .map_err(|e| format!("分类统计失败: {e}"))?;
        let mut by_category = Vec::new();
        let rows = stmt
            .query_map([], |r| {
                let b: i64 = r.get(2)?;
                let a: i64 = r.get(3)?;
                let saved = (b - a).max(0);
                let pct = if b > 0 {
                    ((saved as f64 / b as f64) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                Ok(json!({
                    "category": r.get::<_, String>(0)?,
                    "events": r.get::<_, i64>(1)?,
                    "bytes_before": b,
                    "bytes_after": a,
                    "saved_bytes": saved,
                    "saved_pct": pct,
                }))
            })
            .map_err(|e| format!("遍历分类统计失败: {e}"))?;
        for item in rows {
            by_category.push(item.map_err(|e| format!("解码分类统计失败: {e}"))?);
        }
        let saved_bytes = (before_sum - after_sum).max(0);
        let saved_pct = if before_sum > 0 {
            ((saved_bytes as f64 / before_sum as f64) * 1000.0).round() / 10.0
        } else {
            0.0
        };
        Ok(json!({
            "indexed_docs": doc_count,
            "indexed_bytes": total_indexed_bytes,
            "compaction_events": events,
            "total_bytes_before": before_sum,
            "total_bytes_after": after_sum,
            "total_saved_bytes": saved_bytes,
            "overall_saved_pct": saved_pct,
            "est_tokens_saved": (saved_bytes as f64 / 3.8).round() as i64,
            "by_category": by_category,
        }))
    }

    /// 清理指定 `doc_id` 或超过保留天数的旧文档。
    pub fn prune(
        &self,
        doc_id: Option<i64>,
        older_than_days: Option<u64>,
    ) -> Result<usize, String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("开启清理事务失败: {e}"))?;
        let removed = if let Some(id) = doc_id {
            tx.execute("DELETE FROM chunks_fts WHERE doc_id = ?1", params![id])
                .map_err(|e| format!("删除 FTS 分块失败: {e}"))?;
            tx.execute("DELETE FROM docs WHERE id = ?1", params![id])
                .map_err(|e| format!("删除文档记录失败: {e}"))?
        } else {
            let days = older_than_days.unwrap_or(14).clamp(0, 3650) as i64;
            let cutoff = (Utc::now() - ChronoDuration::days(days)).to_rfc3339();
            tx.execute(
                "DELETE FROM chunks_fts WHERE doc_id IN (SELECT id FROM docs WHERE created_at < ?1)",
                params![cutoff],
            )
            .map_err(|e| format!("清理过期 FTS 分块失败: {e}"))?;
            tx.execute("DELETE FROM docs WHERE created_at < ?1", params![cutoff])
                .map_err(|e| format!("清理过期文档失败: {e}"))?
        };
        tx.commit().map_err(|e| format!("提交清理事务失败: {e}"))?;
        Ok(removed)
    }
}

/// 将任意用户输入清洗为安全的 FTS5 查询（避免 `-`、`:`、`/` 触发语法错误）。
pub fn sanitize_fts_query(raw: &str) -> String {
    let mut terms = Vec::new();
    for tok in raw.split_whitespace() {
        let cleaned = tok.replace('"', "");
        if cleaned.is_empty() {
            continue;
        }
        // 使用双引号包裹 token 作为安全字面量查询
        terms.push(format!("\"{cleaned}\""));
    }
    terms.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_busy_timeout_stays_below_hooks_json_timeout() {
        let raw = include_str!("../../../plugins/output-compactor/hooks/hooks.json");
        let parsed: Value = serde_json::from_str(raw).unwrap();
        let timeout_secs = parsed["hooks"]["PostToolUse"][0]["hooks"][0]["timeout"]
            .as_u64()
            .expect("PostToolUse timeout");
        assert!(
            SQLITE_BUSY_TIMEOUT_MS < timeout_secs * 1000,
            "SQLITE_BUSY_TIMEOUT_MS={SQLITE_BUSY_TIMEOUT_MS} must be < {}ms",
            timeout_secs * 1000
        );
    }

    #[cfg(unix)]
    #[test]
    fn store_dir_and_db_use_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::TempDir::new().unwrap();
        let db_dir = dir.path().join("oc");
        let db_path = db_dir.join("index.db");
        let _store = ContextStore::open(&db_path).unwrap();
        assert_eq!(
            std::fs::metadata(&db_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&db_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
