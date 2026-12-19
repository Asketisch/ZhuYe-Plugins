//! SQLite 持久化增量代码知识图谱存储与 BFS 查询引擎。

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use globset::{Glob, GlobSet, GlobSetBuilder};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::config::CodeGraphConfig;
use crate::parser::{detect_lang, extract_file_graph};

const MAX_FILE_BYTES: u64 = 512 * 1024;

pub struct GraphStore {
    conn: Connection,
}

impl GraphStore {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建图谱目录 {} 失败: {e}", parent.display()))?;
        }
        let conn = Connection::open(db_path)
            .map_err(|e| format!("打开图谱库 {} 失败: {e}", db_path.display()))?;
        let _ = conn.busy_timeout(Duration::from_millis(5000));
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS files (
                path TEXT PRIMARY KEY,
                language TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                lines INTEGER NOT NULL,
                indexed_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS symbols (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                file TEXT NOT NULL,
                line INTEGER NOT NULL,
                signature TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_symbols_name ON symbols(name);
            CREATE INDEX IF NOT EXISTS idx_symbols_file ON symbols(file);
            CREATE TABLE IF NOT EXISTS edges (
                src_file TEXT NOT NULL,
                src_sym TEXT NOT NULL,
                dst_sym TEXT NOT NULL,
                kind TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_edges_src ON edges(src_sym);
            CREATE INDEX IF NOT EXISTS idx_edges_dst ON edges(dst_sym);
            CREATE INDEX IF NOT EXISTS idx_edges_file ON edges(src_file);",
        )
        .map_err(|e| format!("初始化图谱表失败: {e}"))?;
        Ok(Self { conn })
    }

    /// 增量索引整个仓库（按 SHA-256 跳过未变动文件并清理已删除文件）。
    pub fn index_repo(
        &self,
        repo_root: &Path,
        cfg: &CodeGraphConfig,
        force: bool,
    ) -> Result<Value, String> {
        if !repo_root.is_dir() {
            return Err(format!("仓库目录不存在: {}", repo_root.display()));
        }
        let excludes = build_globset(&cfg.exclude_patterns())?;
        let mut prev_hashes: HashMap<String, String> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT path, sha256 FROM files")
                .map_err(|e| format!("读取历史哈希失败: {e}"))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| format!("遍历历史哈希失败: {e}"))?;
            for row in rows.flatten() {
                prev_hashes.insert(row.0, row.1);
            }
        }

        let mut seen_files: HashSet<String> = HashSet::new();
        let mut indexed = 0usize;
        let mut skipped = 0usize;
        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("开启索引事务失败: {e}"))?;

        for entry in WalkDir::new(repo_root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                let Ok(rel) = e.path().strip_prefix(repo_root) else {
                    return true;
                };
                if rel.as_os_str().is_empty() {
                    return true;
                }
                let norm = rel.to_string_lossy().replace('\\', "/");
                if norm == ".git" || norm.starts_with(".git/") {
                    return false;
                }
                !excludes.is_match(&norm) && !excludes.is_match(format!("{norm}/"))
            })
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            if seen_files.len() >= cfg.max_files {
                break;
            }
            let Ok(rel) = entry.path().strip_prefix(repo_root) else {
                continue;
            };
            let norm = rel.to_string_lossy().replace('\\', "/");
            if excludes.is_match(&norm) {
                continue;
            }
            let Some(lang) = detect_lang(&norm) else {
                continue;
            };
            if entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > MAX_FILE_BYTES {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            seen_files.insert(norm.clone());
            let mut hasher = Sha256::new();
            hasher.update(content.as_bytes());
            let sha = hex::encode(hasher.finalize());
            if !force && prev_hashes.get(&norm).is_some_and(|h| h == &sha) {
                skipped += 1;
                continue;
            }

            tx.execute("DELETE FROM symbols WHERE file = ?1", params![norm])
                .map_err(|e| format!("清理旧符号失败: {e}"))?;
            tx.execute("DELETE FROM edges WHERE src_file = ?1", params![norm])
                .map_err(|e| format!("清理旧边失败: {e}"))?;
            let (syms, edges) = extract_file_graph(lang, &content);
            for s in syms {
                tx.execute(
                    "INSERT INTO symbols (name, kind, file, line, signature) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![s.name, s.kind, norm, s.line as i64, s.signature],
                )
                .map_err(|e| format!("写入符号失败: {e}"))?;
            }
            for e in edges {
                tx.execute(
                    "INSERT INTO edges (src_file, src_sym, dst_sym, kind) VALUES (?1, ?2, ?3, ?4)",
                    params![norm, e.src_sym, e.dst_sym, e.kind],
                )
                .map_err(|err| format!("写入调用边失败: {err}"))?;
            }
            tx.execute(
                "INSERT INTO files (path, language, sha256, lines, indexed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(path) DO UPDATE SET language=excluded.language, sha256=excluded.sha256, lines=excluded.lines, indexed_at=excluded.indexed_at",
                params![norm, lang, sha, content.lines().count() as i64, now],
            )
            .map_err(|e| format!("写入文件记录失败: {e}"))?;
            indexed += 1;
        }

        let mut removed = 0usize;
        for old_file in prev_hashes.keys() {
            if !seen_files.contains(old_file) {
                tx.execute("DELETE FROM symbols WHERE file = ?1", params![old_file])
                    .map_err(|e| format!("删除过期符号失败: {e}"))?;
                tx.execute("DELETE FROM edges WHERE src_file = ?1", params![old_file])
                    .map_err(|e| format!("删除过期边失败: {e}"))?;
                tx.execute("DELETE FROM files WHERE path = ?1", params![old_file])
                    .map_err(|e| format!("删除过期文件失败: {e}"))?;
                removed += 1;
            }
        }
        tx.commit().map_err(|e| format!("提交索引事务失败: {e}"))?;

        let mut stats = self.stats()?;
        if let Some(obj) = stats.as_object_mut() {
            obj.insert("indexed_files_this_run".into(), json!(indexed));
            obj.insert("skipped_unchanged".into(), json!(skipped));
            obj.insert("removed_files".into(), json!(removed));
        }
        Ok(stats)
    }

    /// 查询符号定义位置以及直接调用方/被调用方。
    pub fn query_symbol(&self, symbol: &str) -> Result<Value, String> {
        let mut defs = Vec::new();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, kind, file, line, signature FROM symbols WHERE name = ?1 LIMIT 30",
            )
            .map_err(|e| format!("查询定义失败: {e}"))?;
        let rows = stmt
            .query_map(params![symbol], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "kind": r.get::<_, String>(1)?,
                    "file": r.get::<_, String>(2)?,
                    "line": r.get::<_, i64>(3)?,
                    "signature": r.get::<_, String>(4)?,
                }))
            })
            .map_err(|e| format!("读取定义失败: {e}"))?;
        for r in rows.flatten() {
            defs.push(r);
        }

        let callers = self.direct_callers(symbol)?;
        let callees = self.direct_callees(symbol)?;
        Ok(json!({
            "symbol": symbol,
            "definitions": defs,
            "callers": callers,
            "callees": callees,
        }))
    }

    /// 反向 BFS 影响面分析（修改 `symbol` 会波及哪些函数与文件）。
    pub fn impact_analysis(&self, symbol: &str, max_depth: usize) -> Result<Value, String> {
        let depth_cap = max_depth.clamp(1, 6);
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(symbol.to_string());
        let mut q: VecDeque<(String, usize)> = VecDeque::new();
        q.push_back((symbol.to_string(), 0));
        let mut impacted = Vec::new();
        let mut files: HashSet<String> = HashSet::new();

        while let Some((cur, d)) = q.pop_front() {
            if d >= depth_cap {
                continue;
            }
            let callers = self.direct_callers(&cur)?;
            for c in callers {
                let name = c["symbol"].as_str().unwrap_or("").to_string();
                let file = c["file"].as_str().unwrap_or("").to_string();
                if name.is_empty() || !visited.insert(name.clone()) {
                    continue;
                }
                if !file.is_empty() {
                    files.insert(file.clone());
                }
                impacted.push(json!({
                    "symbol": name,
                    "file": file,
                    "hop": d + 1,
                    "via": cur,
                }));
                if impacted.len() >= 150 {
                    break;
                }
                q.push_back((name, d + 1));
            }
            if impacted.len() >= 150 {
                break;
            }
        }
        let mut impacted_files: Vec<String> = files.into_iter().collect();
        impacted_files.sort();
        Ok(json!({
            "target": symbol,
            "max_depth": depth_cap,
            "impacted_count": impacted.len(),
            "impacted_files": impacted_files,
            "impacted": impacted,
        }))
    }

    /// BFS 追踪两个符号之间的最短调用路径。
    pub fn trace_path(&self, from: &str, to: &str, max_depth: usize) -> Result<Value, String> {
        let cap = max_depth.clamp(1, 8);
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(from.to_string());
        let mut q: VecDeque<Vec<String>> = VecDeque::new();
        q.push_back(vec![from.to_string()]);
        while let Some(path) = q.pop_front() {
            if path.len() > cap {
                continue;
            }
            let last = path.last().unwrap().clone();
            for next in self.direct_callees(&last)? {
                let sym = next["symbol"].as_str().unwrap_or("").to_string();
                if sym == to {
                    let mut found = path.clone();
                    found.push(sym);
                    return Ok(json!({ "found": true, "hops": found.len() - 1, "path": found }));
                }
                if !sym.is_empty() && visited.insert(sym.clone()) {
                    let mut next_path = path.clone();
                    next_path.push(sym);
                    q.push_back(next_path);
                }
            }
        }
        Ok(json!({ "found": false, "from": from, "to": to, "max_depth": cap }))
    }

    /// 统计入度/出度最高的架构枢纽符号与零引用疑似死代码符号。
    pub fn hotspots(&self, limit: usize) -> Result<Value, String> {
        let lim = limit.clamp(1, 50) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT dst_sym, COUNT(DISTINCT src_sym) AS fan_in
                 FROM edges
                 WHERE dst_sym IN (SELECT name FROM symbols)
                 GROUP BY dst_sym
                 ORDER BY fan_in DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("查询热点失败: {e}"))?;
        let hubs: Vec<Value> = stmt
            .query_map(params![lim], |r| {
                Ok(json!({ "symbol": r.get::<_, String>(0)?, "fan_in": r.get::<_, i64>(1)? }))
            })
            .map_err(|e| format!("遍历热点失败: {e}"))?
            .flatten()
            .collect();

        let mut dead_stmt = self
            .conn
            .prepare(
                "SELECT name, kind, file, line FROM symbols
                 WHERE kind IN ('fn', 'function', 'def', 'func')
                   AND name NOT IN ('main', 'new', 'default')
                   AND name NOT IN (SELECT dst_sym FROM edges)
                 LIMIT ?1",
            )
            .map_err(|e| format!("查询疑似未引用符号失败: {e}"))?;
        let unreferenced: Vec<Value> = dead_stmt
            .query_map(params![lim], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "kind": r.get::<_, String>(1)?,
                    "file": r.get::<_, String>(2)?,
                    "line": r.get::<_, i64>(3)?,
                }))
            })
            .map_err(|e| format!("遍历未引用符号失败: {e}"))?
            .flatten()
            .collect();

        Ok(json!({ "hubs": hubs, "unreferenced_candidates": unreferenced }))
    }

    pub fn stats(&self) -> Result<Value, String> {
        let files: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap_or(0);
        let symbols: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0))
            .unwrap_or(0);
        let edges: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0))
            .unwrap_or(0);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT language, COUNT(*) FROM files GROUP BY language ORDER BY COUNT(*) DESC",
            )
            .map_err(|e| format!("语言统计失败: {e}"))?;
        let langs: Vec<Value> = stmt
            .query_map([], |r| {
                Ok(json!({ "language": r.get::<_, String>(0)?, "files": r.get::<_, i64>(1)? }))
            })
            .map_err(|e| format!("遍历语言统计失败: {e}"))?
            .flatten()
            .collect();
        Ok(json!({ "files": files, "symbols": symbols, "edges": edges, "languages": langs }))
    }

    fn direct_callers(&self, symbol: &str) -> Result<Vec<Value>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT src_sym, src_file FROM edges WHERE dst_sym = ?1 LIMIT 60")
            .map_err(|e| format!("查询 callers 失败: {e}"))?;
        Ok(stmt
            .query_map(params![symbol], |r| {
                Ok(json!({ "symbol": r.get::<_, String>(0)?, "file": r.get::<_, String>(1)? }))
            })
            .map_err(|e| format!("读取 callers 失败: {e}"))?
            .flatten()
            .collect())
    }

    fn direct_callees(&self, symbol: &str) -> Result<Vec<Value>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT dst_sym, src_file FROM edges WHERE src_sym = ?1 LIMIT 60")
            .map_err(|e| format!("查询 callees 失败: {e}"))?;
        Ok(stmt
            .query_map(params![symbol], |r| {
                Ok(json!({ "symbol": r.get::<_, String>(0)?, "file": r.get::<_, String>(1)? }))
            })
            .map_err(|e| format!("读取 callees 失败: {e}"))?
            .flatten()
            .collect())
    }
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, String> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        let g = Glob::new(p).map_err(|e| format!("无效排除 glob `{p}`: {e}"))?;
        b.add(g);
    }
    b.build().map_err(|e| format!("构建 GlobSet 失败: {e}"))
}
