//! `zhuye_data_workbench` —— 本地 SQLite 数据库工作台与结构化表格分析 MCP 服务。

pub mod config;
pub mod csv_io;
pub mod sqlite_ops;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, format_markdown_table, mutating_tool, opt_bool, opt_str, opt_u64,
    readonly_tool, req_str, resolve_path, tool_json_result, tool_result,
};

use crate::config::DataConfig;
use crate::csv_io::{TabularData, load_tabular_file, render_delimited, render_json_records};
use crate::sqlite_ops::{
    diff_sqlite_dbs, exec_sqlite_write, format_query_output, inspect_sqlite, open_readonly,
    profile_tabular, query_tabular_files, run_select_query,
};

/// 暴露全部 `data_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "data_sqlite_inspect",
                "检查 SQLite 数据库架构（所有表、列类型、主键、外键、索引、视图、触发器、行数与页信息）。",
                json!({
                    "type": "object",
                    "properties": {
                        "db_path": { "type": "string", "description": "SQLite 文件路径（.db / .sqlite）" },
                        "integrity_check": { "type": "boolean", "default": false, "description": "是否顺带执行 PRAGMA quick_check" }
                    },
                    "required": ["db_path"]
                }),
            ),
            readonly_tool(
                "data_sqlite_query",
                "对 SQLite 数据库执行只读查询（SELECT / WITH / EXPLAIN / PRAGMA，支持 ? 参数绑定与 markdown/json/csv 输出）。",
                json!({
                    "type": "object",
                    "properties": {
                        "db_path": { "type": "string", "description": "SQLite 文件路径" },
                        "sql": { "type": "string", "description": "只读 SQL 语句" },
                        "params": { "type": "array", "description": "可选位置参数列表（绑定到 ?）" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 5000 },
                        "format": { "type": "string", "enum": ["markdown", "json", "csv"] }
                    },
                    "required": ["db_path", "sql"]
                }),
            ),
            mutating_tool(
                "data_sqlite_exec",
                "在事务中执行 SQLite 写入或 DDL（INSERT/UPDATE/DELETE/CREATE/ALTER）；需插件配置 allow_writes = true。",
                json!({
                    "type": "object",
                    "properties": {
                        "db_path": { "type": "string", "description": "SQLite 文件路径（不存在时自动创建）" },
                        "sql": { "type": "string", "description": "要执行的 SQL 脚本（整批事务原子提交）" }
                    },
                    "required": ["db_path", "sql"]
                }),
                true,
            ),
            readonly_tool(
                "data_sqlite_diff",
                "对比两个 SQLite 数据库的表结构（新增/缺失表、列定义变化与可选行数差异）。",
                json!({
                    "type": "object",
                    "properties": {
                        "left_db": { "type": "string" },
                        "right_db": { "type": "string" },
                        "compare_counts": { "type": "boolean", "default": true }
                    },
                    "required": ["left_db", "right_db"]
                }),
            ),
            readonly_tool(
                "data_query_file",
                "零依赖把一个或多个 CSV/TSV/JSONL/JSON 文件载入内存 SQLite 并执行任意 SQL（支持 JOIN / GROUP BY / 窗口函数 / json_extract）。单文件默认表名为 `t`。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string", "description": "单文件入口（载入为表 t）；多表可用 tables 映射" },
                        "tables": { "type": "object", "additionalProperties": { "type": "string" }, "description": "多文件映射：{\"users\": \"users.csv\", \"orders\": \"orders.jsonl\"}" },
                        "sql": { "type": "string", "description": "针对表 t 或 tables 键名的 SQL 查询" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 5000 },
                        "format": { "type": "string", "enum": ["markdown", "json", "csv"] }
                    },
                    "required": ["sql"]
                }),
            ),
            readonly_tool(
                "data_profile_file",
                "统计分析 CSV/TSV/JSONL/JSON 文件或 SQLite 表的数据画像（行数、推断类型、空值率、基数、数值最小/最大/均值/中位数、Top-K 高频值）。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string", "description": "数据文件路径（或 SQLite 文件路径配合 table 参数）" },
                        "table": { "type": "string", "description": "当 file_path 为 SQLite 库时指定表名" },
                        "top_k": { "type": "integer", "minimum": 1, "maximum": 50, "default": 5 }
                    },
                    "required": ["file_path"]
                }),
            ),
            mutating_tool(
                "data_convert",
                "转换或导出数据格式（支持 csv / tsv / jsonl / json / markdown 互转，以及从 SQLite 查询/表导出到磁盘文件）。",
                json!({
                    "type": "object",
                    "properties": {
                        "input_path": { "type": "string", "description": "源文件或 SQLite 库路径" },
                        "output_path": { "type": "string", "description": "输出文件路径" },
                        "output_format": { "type": "string", "enum": ["csv", "tsv", "jsonl", "json", "markdown"] },
                        "sql": { "type": "string", "description": "当 input_path 为 SQLite 库时，按此只读 SQL 导出" },
                        "table": { "type": "string", "description": "当 input_path 为 SQLite 库且未写 sql 时，导出整张表" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100000, "default": 50000 }
                    },
                    "required": ["input_path", "output_path"]
                }),
                false,
            ),
        ]
    })
}

/// 分派单个 `data_*` 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &DataConfig) -> Value {
    match name {
        "data_sqlite_inspect" => tool_json_result(handle_inspect(args, cfg)),
        "data_sqlite_query" => tool_result(handle_query(args, cfg)),
        "data_sqlite_exec" => tool_json_result(handle_exec(args, cfg)),
        "data_sqlite_diff" => tool_json_result(handle_diff(args, cfg)),
        "data_query_file" => tool_result(handle_query_file(args, cfg)),
        "data_profile_file" => tool_json_result(handle_profile(args, cfg)),
        "data_convert" => tool_json_result(handle_convert(args, cfg)),
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

fn handle_inspect(args: &Value, cfg: &DataConfig) -> Result<Value, String> {
    let raw_path = req_str(args, "db_path")?;
    let path = resolve_path(raw_path, cfg.workspace_only)?;
    let check = opt_bool(args, "integrity_check", false);
    inspect_sqlite(&path, check)
}

fn handle_query(args: &Value, cfg: &DataConfig) -> Result<String, String> {
    let raw_path = req_str(args, "db_path")?;
    let sql = req_str(args, "sql")?;
    let path = resolve_path(raw_path, cfg.workspace_only)?;
    let params = args
        .get("params")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let limit = opt_u64(args, "limit", cfg.default_row_limit as u64).clamp(1, 5000) as usize;
    let format = opt_str(args, "format").unwrap_or(&cfg.default_format);
    let conn = open_readonly(&path)?;
    let out = run_select_query(&conn, sql, &params, limit)?;
    Ok(format_query_output(&out, format))
}

fn handle_exec(args: &Value, cfg: &DataConfig) -> Result<Value, String> {
    if !cfg.allow_writes {
        return Err(
            "data_sqlite_exec 当前为安全只读模式（allow_writes = false）。\
             请在插件配置 [plugins.config.data-workbench] 中开启 allow_writes = true 后重载使用。"
                .to_string(),
        );
    }
    let raw_path = req_str(args, "db_path")?;
    let sql = req_str(args, "sql")?;
    let path = resolve_path(raw_path, cfg.workspace_only)?;
    exec_sqlite_write(&path, sql)
}

fn handle_diff(args: &Value, cfg: &DataConfig) -> Result<Value, String> {
    let left = resolve_path(req_str(args, "left_db")?, cfg.workspace_only)?;
    let right = resolve_path(req_str(args, "right_db")?, cfg.workspace_only)?;
    let counts = opt_bool(args, "compare_counts", true);
    diff_sqlite_dbs(&left, &right, counts)
}

fn handle_query_file(args: &Value, cfg: &DataConfig) -> Result<String, String> {
    let sql = req_str(args, "sql")?;
    let limit = opt_u64(args, "limit", cfg.default_row_limit as u64).clamp(1, 5000) as usize;
    let format = opt_str(args, "format").unwrap_or(&cfg.default_format);

    let mut table_paths: BTreeMap<String, PathBuf> = BTreeMap::new();
    if let Some(obj) = args.get("tables").and_then(Value::as_object) {
        for (tname, val) in obj {
            let p = val
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("tables.{tname} 必须是非空文件路径"))?;
            table_paths.insert(tname.clone(), resolve_path(p, cfg.workspace_only)?);
        }
    }
    if let Some(fp) = opt_str(args, "file_path") {
        table_paths.insert("t".to_string(), resolve_path(fp, cfg.workspace_only)?);
    }
    if table_paths.is_empty() {
        return Err("必须提供 file_path 或 tables 映射".to_string());
    }
    let sources: Vec<(String, &std::path::Path, Option<&str>)> = table_paths
        .iter()
        .map(|(k, v)| (k.clone(), v.as_path(), None))
        .collect();
    let out = query_tabular_files(&sources, sql, limit, cfg.max_file_mb)?;
    Ok(format_query_output(&out, format))
}

fn handle_profile(args: &Value, cfg: &DataConfig) -> Result<Value, String> {
    let raw_path = req_str(args, "file_path")?;
    let path = resolve_path(raw_path, cfg.workspace_only)?;
    let top_k = opt_u64(args, "top_k", 5).clamp(1, 50) as usize;
    if let Some(table) = opt_str(args, "table") {
        let conn = open_readonly(&path)?;
        let safe_table = table.replace('"', "\"\"");
        let out = run_select_query(
            &conn,
            &format!("SELECT * FROM \"{safe_table}\""),
            &[],
            100_000,
        )?;
        let data = TabularData {
            headers: out.headers,
            rows: out.rows,
        };
        return Ok(profile_tabular(&data, top_k));
    }
    let data = load_tabular_file(&path, None, cfg.max_file_mb)?;
    Ok(profile_tabular(&data, top_k))
}

fn handle_convert(args: &Value, cfg: &DataConfig) -> Result<Value, String> {
    let in_path = resolve_path(req_str(args, "input_path")?, cfg.workspace_only)?;
    let out_path = resolve_path(req_str(args, "output_path")?, cfg.workspace_only)?;
    let limit = opt_u64(args, "limit", 50_000).clamp(1, 100_000) as usize;

    let data = if let Some(sql) = opt_str(args, "sql") {
        let conn = open_readonly(&in_path)?;
        let q = run_select_query(&conn, sql, &[], limit)?;
        TabularData {
            headers: q.headers,
            rows: q.rows,
        }
    } else if let Some(table) = opt_str(args, "table") {
        let conn = open_readonly(&in_path)?;
        let safe_table = table.replace('"', "\"\"");
        let q = run_select_query(
            &conn,
            &format!("SELECT * FROM \"{safe_table}\""),
            &[],
            limit,
        )?;
        TabularData {
            headers: q.headers,
            rows: q.rows,
        }
    } else {
        load_tabular_file(&in_path, None, cfg.max_file_mb)?
    };

    let out_fmt = opt_str(args, "output_format")
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| crate::csv_io::infer_format_from_path(&out_path));

    let content = match out_fmt.as_str() {
        "csv" => render_delimited(&data.headers, &data.rows, ','),
        "tsv" => render_delimited(&data.headers, &data.rows, '\t'),
        "jsonl" | "ndjson" => render_json_records(&data.headers, &data.rows, true),
        "json" => render_json_records(&data.headers, &data.rows, false),
        "markdown" | "md" => {
            format_markdown_table(&data.headers, &data.rows, data.rows.len().max(1))
        }
        other => {
            return Err(format!(
                "不支持的输出格式 `{other}`（支持 csv / tsv / jsonl / json / markdown）"
            ));
        }
    };
    atomic_write_bytes(&out_path, content.as_bytes())?;
    Ok(json!({
        "outputPath": out_path.display().to_string(),
        "format": out_fmt,
        "rows": data.rows.len(),
        "bytes": content.len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn sqlite_readonly_blocks_writes_and_exec_respects_config() {
        let dir = TempDir::new().unwrap();
        let db = dir.path().join("app.db");
        let mut cfg = DataConfig::default();

        let blocked = dispatch_tool(
            "data_sqlite_exec",
            &json!({ "db_path": db.to_str().unwrap(), "sql": "CREATE TABLE u(id INT);" }),
            &cfg,
        );
        assert_eq!(blocked["isError"], json!(true));

        cfg.allow_writes = true;
        let created = dispatch_tool(
            "data_sqlite_exec",
            &json!({
                "db_path": db.to_str().unwrap(),
                "sql": "CREATE TABLE u(id INTEGER PRIMARY KEY, name TEXT); INSERT INTO u VALUES (1, 'alice'), (2, 'bob');"
            }),
            &cfg,
        );
        assert_eq!(created["isError"], json!(false));

        let query_res = dispatch_tool(
            "data_sqlite_query",
            &json!({
                "db_path": db.to_str().unwrap(),
                "sql": "SELECT name FROM u WHERE id = ?",
                "params": [2],
                "format": "json"
            }),
            &cfg,
        );
        assert_eq!(query_res["isError"], json!(false));
        let txt = query_res["content"][0]["text"].as_str().unwrap();
        assert!(txt.contains("bob"));

        let ro_reject = dispatch_tool(
            "data_sqlite_query",
            &json!({ "db_path": db.to_str().unwrap(), "sql": "DELETE FROM u" }),
            &cfg,
        );
        assert_eq!(ro_reject["isError"], json!(true));
    }

    #[test]
    fn query_and_profile_csv_jsonl_join_works() {
        let dir = TempDir::new().unwrap();
        let users_csv = dir.path().join("users.csv");
        let orders_jsonl = dir.path().join("orders.jsonl");
        std::fs::write(&users_csv, "id,name\n1,\"Alice, A.\"\n2,Bob\n").unwrap();
        std::fs::write(
            &orders_jsonl,
            "{\"user_id\":1,\"amount\":42.5}\n{\"user_id\":1,\"amount\":7.5}\n",
        )
        .unwrap();

        let cfg = DataConfig::default();
        let joined = dispatch_tool(
            "data_query_file",
            &json!({
                "tables": {
                    "users": users_csv.to_str().unwrap(),
                    "orders": orders_jsonl.to_str().unwrap()
                },
                "sql": "SELECT u.name, SUM(o.amount) AS total FROM users u JOIN orders o ON u.id = o.user_id GROUP BY u.id",
                "format": "json"
            }),
            &cfg,
        );
        assert_eq!(joined["isError"], json!(false));
        let text = joined["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Alice, A."));
        assert!(text.contains("50"));

        let prof = dispatch_tool(
            "data_profile_file",
            &json!({ "file_path": users_csv.to_str().unwrap() }),
            &cfg,
        );
        assert_eq!(prof["isError"], json!(false));
        assert!(
            prof["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"rowCount\": 2")
        );
    }

    #[test]
    fn diff_and_convert_roundtrip() {
        let dir = TempDir::new().unwrap();
        let db1 = dir.path().join("v1.db");
        let db2 = dir.path().join("v2.db");
        let cfg = DataConfig {
            allow_writes: true,
            ..Default::default()
        };
        dispatch_tool(
            "data_sqlite_exec",
            &json!({ "db_path": db1.to_str().unwrap(), "sql": "CREATE TABLE items(id INT);" }),
            &cfg,
        );
        dispatch_tool(
            "data_sqlite_exec",
            &json!({ "db_path": db2.to_str().unwrap(), "sql": "CREATE TABLE items(id INT, label TEXT);" }),
            &cfg,
        );
        let diff = dispatch_tool(
            "data_sqlite_diff",
            &json!({ "left_db": db1.to_str().unwrap(), "right_db": db2.to_str().unwrap() }),
            &cfg,
        );
        assert_eq!(diff["isError"], json!(false));
        assert!(
            diff["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("label")
        );

        let out_md = dir.path().join("out.md");
        let csv_in = dir.path().join("in.csv");
        std::fs::write(&csv_in, "k,v\na,1\nb,2\n").unwrap();
        let conv = dispatch_tool(
            "data_convert",
            &json!({
                "input_path": csv_in.to_str().unwrap(),
                "output_path": out_md.to_str().unwrap(),
                "output_format": "markdown"
            }),
            &cfg,
        );
        assert_eq!(conv["isError"], json!(false));
        assert!(
            std::fs::read_to_string(&out_md)
                .unwrap()
                .contains("| k | v |")
        );
    }
}
