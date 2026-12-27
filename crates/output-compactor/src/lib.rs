//! `zhuye_output_compactor` —— 工具输出压缩 Hook 与 SQLite FTS5 BM25 本地沙箱。

pub mod compactor;
pub mod config;
pub mod store;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, mutating_tool, ok_json, opt_str, opt_u64, readonly_tool, req_str, resolve_path,
};

use crate::compactor::compact_output;
use crate::config::{CompactMode, CompactorConfig};
use crate::store::ContextStore;

/// 返回插件暴露的 MCP 工具列表。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "ctx_compress_text",
                "对任意命令输出/日志文本执行多阶段智能压缩预览（ANSI 剥离、进度条归一化、按命令类型精简、错误锚点保留），返回节省统计。",
                json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "待压缩文本" },
                        "command": { "type": "string", "default": "", "description": "可选来源命令（如 cargo test / git diff / rg）" }
                    },
                    "required": ["text"]
                })
            ),
            mutating_tool(
                "ctx_index_file",
                "将大体积本地文件（日志、构建输出、文档等）分块写入 SQLite FTS5 本地沙箱，避免一次性全文读取撑爆上下文窗口。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "目标文件路径" },
                        "category": { "type": "string", "default": "file", "description": "分类标签" }
                    },
                    "required": ["path"]
                }),
                false
            ),
            readonly_tool(
                "ctx_search",
                "在本地 SQLite FTS5 沙箱中执行 BM25 检索（含自动归档的被压缩工具原始输出与手工索引文件）。",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "检索关键词" },
                        "doc_id": { "type": "integer", "description": "可选限定文档 ID" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 10 }
                    },
                    "required": ["query"]
                })
            ),
            readonly_tool(
                "ctx_get_chunk",
                "按行号区间从 SQLite FTS5 归档文档中精确读取原始完整行（单次最多 400 行）。",
                json!({
                    "type": "object",
                    "properties": {
                        "doc_id": { "type": "integer", "description": "文档 ID" },
                        "start_line": { "type": "integer", "minimum": 1, "default": 1 },
                        "end_line": { "type": "integer", "minimum": 1, "default": 80 }
                    },
                    "required": ["doc_id"]
                })
            ),
            readonly_tool(
                "ctx_list_docs",
                "列出 SQLite FTS5 沙箱中近期归档与索引的文档。",
                json!({
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 20 }
                    }
                })
            ),
            readonly_tool(
                "ctx_stats",
                "查询历史与当前压缩节省账本（字节节省量、压缩率、估算节省 Token 数与按命令分类分布）。",
                json!({
                    "type": "object",
                    "properties": {}
                })
            ),
            mutating_tool(
                "ctx_prune",
                "清理指定 doc_id 或超过保留天数的 FTS5 归档记录。",
                json!({
                    "type": "object",
                    "properties": {
                        "doc_id": { "type": "integer", "description": "指定删除的文档 ID" },
                        "older_than_days": { "type": "integer", "minimum": 0, "maximum": 3650, "description": "清理多少天前的文档" }
                    }
                }),
                true
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &CompactorConfig) -> Value {
    match name {
        "ctx_compress_text" => {
            let text = match req_str(args, "text") {
                Ok(t) => t,
                Err(e) => return err_text(e),
            };
            let cmd = opt_str(args, "command").unwrap_or("");
            let res = compact_output(cmd, text, cfg);
            match serde_json::to_value(res) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(format!("序列化压缩结果失败: {e}")),
            }
        }
        "ctx_index_file" => {
            let raw_path = match req_str(args, "path") {
                Ok(p) => p,
                Err(e) => return err_text(e),
            };
            let path = match resolve_path(raw_path, false) {
                Ok(p) => p,
                Err(e) => return err_text(e),
            };
            const MAX_INDEX_FILE_BYTES: u64 = 16 * 1024 * 1024;
            let meta = match std::fs::metadata(&path) {
                Ok(m) => m,
                Err(e) => return err_text(format!("读取 {} 元数据失败: {e}", path.display())),
            };
            if meta.len() > MAX_INDEX_FILE_BYTES {
                return err_text(format!(
                    "文件 {} 大小（{} 字节）超过 ctx_index_file 上限（{} 字节）",
                    path.display(),
                    meta.len(),
                    MAX_INDEX_FILE_BYTES
                ));
            }
            let content = match std::fs::read_to_string(&path) {
                Ok(c) => c,
                Err(e) => return err_text(format!("读取 {} 失败: {e}", path.display())),
            };
            let category = opt_str(args, "category").unwrap_or("file");
            let store = match ContextStore::open(&cfg.resolved_db_path()) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match store.archive_text(&path.display().to_string(), category, "", &content) {
                Ok(doc_id) => ok_json(&json!({
                    "doc_id": doc_id,
                    "path": path.display().to_string(),
                    "bytes": content.len(),
                    "lines": content.lines().count(),
                    "hint": format!("可用 ctx_search(doc_id={doc_id}, query=...) 精确检索")
                })),
                Err(e) => err_text(e),
            }
        }
        "ctx_search" => {
            let query = match req_str(args, "query") {
                Ok(q) => q,
                Err(e) => return err_text(e),
            };
            let doc_id = args.get("doc_id").and_then(Value::as_i64);
            let limit = opt_u64(args, "limit", 10) as usize;
            let store = match ContextStore::open(&cfg.resolved_db_path()) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match store.search(query, doc_id, limit) {
                Ok(hits) => ok_json(&json!({ "query": query, "count": hits.len(), "hits": hits })),
                Err(e) => err_text(e),
            }
        }
        "ctx_get_chunk" => {
            let Some(doc_id) = args.get("doc_id").and_then(Value::as_i64) else {
                return err_text("缺少必需参数 `doc_id`");
            };
            let start = opt_u64(args, "start_line", 1) as usize;
            let end = opt_u64(args, "end_line", start as u64 + 79) as usize;
            let store = match ContextStore::open(&cfg.resolved_db_path()) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match store.get_lines(doc_id, start, end) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "ctx_list_docs" => {
            let limit = opt_u64(args, "limit", 20) as usize;
            let store = match ContextStore::open(&cfg.resolved_db_path()) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match store.list_docs(limit) {
                Ok(docs) => ok_json(&json!({ "count": docs.len(), "docs": docs })),
                Err(e) => err_text(e),
            }
        }
        "ctx_stats" => {
            let store = match ContextStore::open(&cfg.resolved_db_path()) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match store.stats() {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "ctx_prune" => {
            let doc_id = args.get("doc_id").and_then(Value::as_i64);
            let days = args
                .get("older_than_days")
                .and_then(Value::as_u64)
                .or(Some(cfg.retention_days));
            let store = match ContextStore::open(&cfg.resolved_db_path()) {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match store.prune(doc_id, days) {
                Ok(removed) => ok_json(&json!({ "removed_docs": removed })),
                Err(e) => err_text(e),
            }
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

/// 评估来自 ZhuYe `HookEngine` 的 `PostToolUse` 事件 JSON。
///
/// 仅在确实能显著缩减字节数时返回 `rewrite_tool_output`；其余情形或异常一律返回 `allow`。
pub fn evaluate_post_tool_hook(raw: &str, cfg: &CompactorConfig) -> Value {
    let mode = cfg.compact_mode();
    if mode == CompactMode::Off || raw.trim().is_empty() {
        return json!({ "decision": "allow" });
    }
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return json!({ "decision": "allow" });
    };
    let tool = ev.get("tool").and_then(Value::as_str).unwrap_or("bash");
    let cmd = ev
        .get("args")
        .and_then(|a| a.get("cmd").or_else(|| a.get("command")))
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(first_text) = ev
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Value::as_array)
        .and_then(|blocks| {
            blocks.iter().find_map(|b| {
                if b.get("type").and_then(Value::as_str) == Some("text") {
                    b.get("text").and_then(Value::as_str)
                } else {
                    None
                }
            })
        })
    else {
        return json!({ "decision": "allow" });
    };

    let res = compact_output(cmd, first_text, cfg);
    if !res.should_rewrite {
        return json!({ "decision": "allow" });
    }

    let workspace = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let mut doc_id = None;
    if cfg.archive_raw_to_fts
        && let Ok(store) = ContextStore::open(&cfg.resolved_db_path())
    {
        let src = if cmd.is_empty() {
            tool.to_string()
        } else {
            cmd.chars().take(120).collect()
        };
        let redacted_archive = zhuye_sanitize::redact_string(first_text);
        if let Ok(id) = store.archive_text(&src, &res.category, &workspace, &redacted_archive) {
            doc_id = Some(id);
        }
        if mode != CompactMode::Observe {
            let _ = store.record_savings(
                &workspace,
                tool,
                &res.category,
                res.bytes_before,
                res.bytes_after,
                doc_id,
            );
        }
    }

    if mode == CompactMode::Observe {
        return json!({ "decision": "allow" });
    }

    let footer = if let Some(id) = doc_id {
        format!(
            "\n\n[output-compactor: 已压缩 {:.1}% ({}B→{}B, {})；完整原始输出已归档 doc_id={}，可用 ctx_search / ctx_get_chunk 检索细节]",
            res.saved_pct, res.bytes_before, res.bytes_after, res.category, id
        )
    } else {
        format!(
            "\n\n[output-compactor: 已压缩 {:.1}% ({}B→{}B, {})]",
            res.saved_pct, res.bytes_before, res.bytes_after, res.category
        )
    };
    let final_output = format!("{}{}", res.text, footer);
    if final_output.len() >= res.bytes_before {
        return json!({ "decision": "allow" });
    }

    json!({
        "decision": "rewrite_tool_output",
        "output": final_output,
        "metadata": {
            "compacted": true,
            "category": res.category,
            "bytes_before": res.bytes_before,
            "bytes_after": final_output.len(),
            "saved_pct": res.saved_pct,
            "doc_id": doc_id,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn test_cfg(dir: &TempDir) -> CompactorConfig {
        CompactorConfig {
            min_compress_bytes: 200,
            max_output_lines: 40,
            archive_raw_to_fts: true,
            db_path: dir.path().join("index.db").display().to_string(),
            ..CompactorConfig::default()
        }
    }

    #[test]
    fn compacts_cargo_test_noise_and_preserves_failure_details() {
        let dir = TempDir::new().unwrap();
        let cfg = test_cfg(&dir);
        let mut raw = String::new();
        for i in 0..80 {
            raw.push_str(&format!("   Compiling dep_{i} v0.1.0\n"));
        }
        for i in 0..80 {
            raw.push_str(&format!("test suite::pass_{i} ... ok\n"));
        }
        raw.push_str("test suite::critical_bug ... FAILED\n");
        raw.push_str("failures:\n");
        raw.push_str("    suite::critical_bug panicked at src/lib.rs:42: assertion failed\n");
        raw.push_str("test result: FAILED. 80 passed; 1 failed; 0 ignored\n");

        let res = compact_output("cargo test", &raw, &cfg);
        assert!(res.should_rewrite);
        assert_eq!(res.category, "test_runner");
        assert!(
            res.saved_pct > 70.0,
            "expected >70% saving, got {}",
            res.saved_pct
        );
        assert!(res.text.contains("critical_bug"));
        assert!(res.text.contains("assertion failed"));
        assert!(res.text.contains("1 failed"));
    }

    #[test]
    fn post_tool_hook_rewrites_archives_and_supports_fts_search() {
        let dir = TempDir::new().unwrap();
        let cfg = test_cfg(&dir);
        let mut raw_out = String::from("\x1b[32mStarting build\x1b[0m\n");
        for i in 0..100 {
            raw_out.push_str(&format!("progress tick {i}\n"));
        }
        raw_out.push_str("ERROR: missing unique_needle_token in config.toml\n");
        raw_out.push_str("Build failed with exit status 1\n");

        let ev = json!({
            "kind": "post_tool_use",
            "tool": "bash",
            "args": { "cmd": "my-build" },
            "result": {
                "content": [{ "type": "text", "text": raw_out }],
                "is_error": false,
                "metadata": {},
                "elapsed_ms": 250
            },
            "elapsed_ms": 250
        });
        let decision = evaluate_post_tool_hook(&ev.to_string(), &cfg);
        assert_eq!(decision["decision"], json!("rewrite_tool_output"));
        let doc_id = decision["metadata"]["doc_id"].as_i64().unwrap();
        assert!(
            decision["output"]
                .as_str()
                .unwrap()
                .contains("unique_needle_token")
        );
        assert!(!decision["output"].as_str().unwrap().contains("\x1b[32m"));

        let store = ContextStore::open(&cfg.resolved_db_path()).unwrap();
        let hits = store
            .search("unique_needle_token", Some(doc_id), 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
        let stats = store.stats().unwrap();
        assert_eq!(stats["compaction_events"], json!(1));
        assert!(stats["total_saved_bytes"].as_i64().unwrap() > 0);
        let lines = store.get_lines(doc_id, 100, 105).unwrap();
        assert!(
            lines["content"]
                .as_str()
                .unwrap()
                .contains("unique_needle_token")
        );
        assert_eq!(store.prune(Some(doc_id), None).unwrap(), 1);
    }

    #[test]
    fn summarizes_lockfile_diff_and_strips_ansi_progress() {
        let dir = TempDir::new().unwrap();
        let cfg = test_cfg(&dir);
        let mut diff = String::from(
            "diff --git a/Cargo.lock b/Cargo.lock\n--- a/Cargo.lock\n+++ b/Cargo.lock\n",
        );
        for i in 0..100 {
            diff.push_str(&format!("+pkg-{i}\n-old-{i}\n"));
        }
        diff.push_str("diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-fn a(){}\n+fn b(){}\n");
        let res = compact_output("git diff", &diff, &cfg);
        assert!(res.text.contains("lockfile diff 已摘要: +100/-100 行"));
        assert!(res.text.contains("+fn b(){}"));

        let cr = compactor::normalize_carriage_returns("10%\r50%\r100% done\nnext");
        assert_eq!(cr, "100% done\nnext");
    }

    #[test]
    fn sanitize_fts_query_handles_special_chars() {
        let q = store::sanitize_fts_query("error: foo/bar \"baz\"");
        assert_eq!(q, "\"error:\" \"foo/bar\" \"baz\"");
    }
}
