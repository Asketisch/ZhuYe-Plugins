//! `zhuye_code_graph` —— 持久化 SQLite 增量代码知识图谱 MCP 插件。

pub mod config;
pub mod parser;
pub mod store;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, mutating_tool, ok_json, opt_bool, opt_u64, readonly_tool, req_str, resolve_path,
};

use crate::config::CodeGraphConfig;
use crate::store::GraphStore;

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "cg_index",
                "对目标仓库执行增量 SQLite 代码图谱索引（按 SHA-256 跳过未变更文件），提取符号定义与调用关系边。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "force": { "type": "boolean", "default": false }
                    },
                    "required": ["repo_path"]
                }),
                false
            ),
            readonly_tool(
                "cg_query_symbol",
                "一次性返回符号定义位置、签名、直接调用方（callers）与被调用方（callees）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "symbol": { "type": "string" }
                    },
                    "required": ["repo_path", "symbol"]
                })
            ),
            readonly_tool(
                "cg_impact",
                "反向 BFS 影响面/爆炸半径分析：预测修改指定符号会影响哪些下游函数与文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "symbol": { "type": "string" },
                        "depth": { "type": "integer", "minimum": 1, "maximum": 6, "default": 3 }
                    },
                    "required": ["repo_path", "symbol"]
                })
            ),
            readonly_tool(
                "cg_trace_path",
                "使用 BFS 查找两个符号之间的最短调用链路。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "from_symbol": { "type": "string" },
                        "to_symbol": { "type": "string" },
                        "max_depth": { "type": "integer", "minimum": 1, "maximum": 8, "default": 6 }
                    },
                    "required": ["repo_path", "from_symbol", "to_symbol"]
                })
            ),
            readonly_tool(
                "cg_hotspots",
                "识别入度最高的架构核心枢纽符号及疑似零引用的孤立函数候选。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 15 }
                    },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "cg_stats",
                "查看目标仓库持久化代码图谱库的文件/符号/边数量与语言分布。",
                json!({
                    "type": "object",
                    "properties": { "repo_path": { "type": "string" } },
                    "required": ["repo_path"]
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &CodeGraphConfig) -> Value {
    let raw_repo = match req_str(args, "repo_path") {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    let repo = match resolve_path(raw_repo, false) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    let db_path = cfg.db_path_for_repo(&repo);
    let store = match GraphStore::open(&db_path) {
        Ok(s) => s,
        Err(e) => return err_text(e),
    };

    match name {
        "cg_index" => {
            let force = opt_bool(args, "force", false);
            match store.index_repo(&repo, cfg, force) {
                Ok(mut v) => {
                    if let Some(o) = v.as_object_mut() {
                        o.insert("db_path".into(), json!(db_path.display().to_string()));
                    }
                    ok_json(&v)
                }
                Err(e) => err_text(e),
            }
        }
        "cg_query_symbol" => match req_str(args, "symbol").and_then(|s| store.query_symbol(s)) {
            Ok(v) => ok_json(&v),
            Err(e) => err_text(e),
        },
        "cg_impact" => {
            let sym = match req_str(args, "symbol") {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            let depth = opt_u64(args, "depth", 3) as usize;
            match store.impact_analysis(sym, depth) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "cg_trace_path" => {
            let from = match req_str(args, "from_symbol") {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            let to = match req_str(args, "to_symbol") {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            let depth = opt_u64(args, "max_depth", 6) as usize;
            match store.trace_path(from, to, depth) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "cg_hotspots" => {
            let lim = opt_u64(args, "limit", 15) as usize;
            match store.hotspots(lim) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "cg_stats" => match store.stats() {
            Ok(v) => ok_json(&v),
            Err(e) => err_text(e),
        },
        other => err_text(format!("未知工具: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn incremental_index_impact_and_path_trace_work() {
        let repo = TempDir::new().unwrap();
        let db_dir = TempDir::new().unwrap();
        std::fs::write(
            repo.path().join("lib.rs"),
            "pub fn leaf_core() {}\npub fn middle_service() { leaf_core(); }\npub fn api_entry() { middle_service(); }\npub fn orphan_helper() {}\n",
        )
        .unwrap();
        let cfg = CodeGraphConfig {
            db_dir: db_dir.path().display().to_string(),
            ..CodeGraphConfig::default()
        };
        let store = GraphStore::open(&cfg.db_path_for_repo(repo.path())).unwrap();
        let idx1 = store.index_repo(repo.path(), &cfg, false).unwrap();
        assert_eq!(idx1["indexed_files_this_run"], json!(1));
        assert_eq!(idx1["symbols"], json!(4));

        // 第二次无变更应命中缓存跳过
        let idx2 = store.index_repo(repo.path(), &cfg, false).unwrap();
        assert_eq!(idx2["skipped_unchanged"], json!(1));
        assert_eq!(idx2["indexed_files_this_run"], json!(0));

        let impact = store.impact_analysis("leaf_core", 3).unwrap();
        assert_eq!(impact["impacted_count"], json!(2));

        let trace = store.trace_path("api_entry", "leaf_core", 5).unwrap();
        assert_eq!(trace["found"], json!(true));
        assert_eq!(
            trace["path"],
            json!(["api_entry", "middle_service", "leaf_core"])
        );

        let hs = store.hotspots(10).unwrap();
        assert!(
            hs["unreferenced_candidates"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["name"] == json!("orphan_helper"))
        );
    }
}
