//! SQLite 工作台、内存 SQL 文件查询、库结构比对与统计画像核心逻辑。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde_json::{Value, json};
use zhuye_plugin_mcp::format_markdown_table;

use crate::csv_io::{TabularData, load_tabular_file, render_delimited, render_json_records};

/// SQLite 查询执行结果。
pub struct QueryOutput {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

/// 打开只读 SQLite 连接并设置 `PRAGMA query_only = ON`。
pub fn open_readonly(path: &Path) -> Result<Connection, String> {
    if !path.is_file() {
        return Err(format!("SQLite 文件不存在: {}", path.display()));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)
        .map_err(|e| format!("打开 SQLite 只读连接失败 ({}): {e}", path.display()))?;
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA busy_timeout = 3000;")
        .map_err(|e| format!("设置只读 PRAGMA 失败: {e}"))?;
    Ok(conn)
}

/// 打开可写 SQLite 连接（必要时创建文件并启用 busy_timeout）。
pub fn open_readwrite(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录 {} 失败: {e}", parent.display()))?;
    }
    let conn = Connection::open(path)
        .map_err(|e| format!("打开 SQLite 可写连接失败 ({}): {e}", path.display()))?;
    conn.execute_batch("PRAGMA busy_timeout = 5000;")
        .map_err(|e| format!("设置 PRAGMA 失败: {e}"))?;
    Ok(conn)
}

/// 检查 SQL 是否为只读单语句（剥离字符串字面量与注释后禁止分号多语句注入，并对 PRAGMA 执行只读白名单校验）。
pub fn ensure_readonly_sql(sql: &str) -> Result<(), String> {
    let trimmed = strip_leading_sql_comments(sql).trim();
    if trimmed.is_empty() {
        return Err("SQL 语句不能为空".to_string());
    }
    if has_embedded_statement_separator(trimmed) {
        return Err("只读查询工具禁止分号多语句；请每次仅执行单条查询".to_string());
    }
    let upper = trimmed.to_ascii_uppercase();
    let first_word = upper
        .split(|c: char| c.is_whitespace() || c == '(' || c == ';')
        .next()
        .unwrap_or("");
    if first_word == "PRAGMA" {
        let rest = upper["PRAGMA".len()..].trim_start();
        if rest.contains('=') {
            return Err("只读查询工具禁止通过 PRAGMA 赋值修改数据库状态".to_string());
        }
        let pragma_name = rest
            .split(|c: char| c.is_whitespace() || c == '(' || c == ';')
            .next()
            .unwrap_or("");
        let pragma_bare = pragma_name.rsplit('.').next().unwrap_or(pragma_name);
        let safe = matches!(
            pragma_bare,
            "TABLE_INFO"
                | "TABLE_XINFO"
                | "INDEX_LIST"
                | "INDEX_INFO"
                | "INDEX_XINFO"
                | "FOREIGN_KEY_LIST"
                | "DATABASE_LIST"
                | "SCHEMA_VERSION"
                | "USER_VERSION"
                | "APPLICATION_ID"
                | "ENCODING"
                | "PAGE_SIZE"
                | "PAGE_COUNT"
                | "FREELIST_COUNT"
                | "JOURNAL_MODE"
                | "QUERY_ONLY"
                | "COMPILE_OPTIONS"
                | "COLLATION_LIST"
                | "FUNCTION_LIST"
                | "INTEGRITY_CHECK"
                | "QUICK_CHECK"
        );
        if !safe {
            return Err(format!("只读查询工具不允许执行 PRAGMA `{pragma_bare}`"));
        }
        return Ok(());
    }
    let allowed = matches!(first_word, "SELECT" | "WITH" | "EXPLAIN" | "VALUES");
    if !allowed {
        return Err(
            "只读查询工具仅允许 SELECT / WITH / EXPLAIN / VALUES / 只读 PRAGMA；写操作请使用 data_sqlite_exec"
                .to_string(),
        );
    }
    Ok(())
}

/// 检查剥离单/双引号字面量与注释后，末尾前是否还出现 `;` 分隔符。
fn has_embedded_statement_separator(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0;
    let mut saw_semicolon = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => {
                if saw_semicolon {
                    return true;
                }
                let q = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == q {
                        if i + 1 < bytes.len() && bytes[i + 1] == q {
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b';' => {
                saw_semicolon = true;
                i += 1;
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
            }
            _ => {
                if saw_semicolon {
                    return true;
                }
                i += 1;
            }
        }
    }
    false
}

fn strip_leading_sql_comments(mut sql: &str) -> &str {
    loop {
        sql = sql.trim_start();
        if let Some(rest) = sql.strip_prefix("--") {
            sql = rest.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(rest) = sql.strip_prefix("/*") {
            sql = rest.split_once("*/").map_or("", |(_, after)| after);
        } else {
            return sql;
        }
    }
}

/// 检查 SQLite 数据库表、列、索引、外键、视图、触发器及可选完整性检查。
pub fn inspect_sqlite(path: &Path, include_integrity: bool) -> Result<Value, String> {
    let conn = open_readonly(path)?;
    let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let page_size: i64 = conn
        .query_row("PRAGMA page_size;", [], |r| r.get(0))
        .unwrap_or(0);
    let page_count: i64 = conn
        .query_row("PRAGMA page_count;", [], |r| r.get(0))
        .unwrap_or(0);
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .unwrap_or_default();

    let mut stmt = conn
        .prepare(
            "SELECT type, name, tbl_name, sql FROM sqlite_schema \
             WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
        )
        .map_err(|e| format!("查询 sqlite_schema 失败: {e}"))?;

    let mut tables = Vec::new();
    let mut views = Vec::new();
    let mut indexes = Vec::new();
    let mut triggers = Vec::new();

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|e| format!("读取 schema 行失败: {e}"))?;

    for item in rows {
        let (kind, name, tbl_name, sql) = item.map_err(|e| e.to_string())?;
        match kind.as_str() {
            "table" => {
                let cols = read_table_columns(&conn, &name)?;
                let fks = read_table_fks(&conn, &name)?;
                let count = count_table_rows(&conn, &name);
                tables.push(json!({
                    "name": name,
                    "rowCount": count,
                    "columns": cols,
                    "foreignKeys": fks,
                    "sql": sql,
                }));
            }
            "view" => views.push(json!({ "name": name, "sql": sql })),
            "index" => indexes.push(json!({ "name": name, "table": tbl_name, "sql": sql })),
            "trigger" => triggers.push(json!({ "name": name, "table": tbl_name, "sql": sql })),
            _ => {}
        }
    }

    let integrity = if include_integrity {
        let res: String = conn
            .query_row("PRAGMA quick_check;", [], |r| r.get(0))
            .unwrap_or_else(|e| format!("error: {e}"));
        Some(res)
    } else {
        None
    };

    Ok(json!({
        "path": path.display().to_string(),
        "sizeBytes": size_bytes,
        "pageSize": page_size,
        "pageCount": page_count,
        "journalMode": journal_mode,
        "integrityCheck": integrity,
        "tables": tables,
        "views": views,
        "indexes": indexes,
        "triggers": triggers,
    }))
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn read_table_columns(conn: &Connection, table: &str) -> Result<Vec<Value>, String> {
    let sql = format!("PRAGMA table_info({});", quote_ident(table));
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "cid": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "type": r.get::<_, String>(2)?,
                "notNull": r.get::<_, i64>(3)? != 0,
                "default": r.get::<_, Option<String>>(4)?,
                "primaryKey": r.get::<_, i64>(5)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

fn read_table_fks(conn: &Connection, table: &str) -> Result<Vec<Value>, String> {
    let sql = format!("PRAGMA foreign_key_list({});", quote_ident(table));
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "table": r.get::<_, String>(2)?,
                "from": r.get::<_, String>(3)?,
                "to": r.get::<_, String>(4)?,
                "onUpdate": r.get::<_, String>(5)?,
                "onDelete": r.get::<_, String>(6)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

fn count_table_rows(conn: &Connection, table: &str) -> Option<i64> {
    let sql = format!("SELECT COUNT(*) FROM {};", quote_ident(table));
    conn.query_row(&sql, [], |r| r.get(0)).ok()
}

/// 在任意连接上执行只读查询并返回带限行结果的表格结构。
pub fn run_select_query(
    conn: &Connection,
    sql: &str,
    params: &[Value],
    limit: usize,
) -> Result<QueryOutput, String> {
    ensure_readonly_sql(sql)?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("SQL 预编译失败: {e}"))?;
    let headers: Vec<String> = stmt.column_names().map(str::to_string).collect();
    let bound: Vec<rusqlite::types::Value> = params.iter().map(json_to_sql_value).collect();
    let mut rows_iter = stmt
        .query(rusqlite::params_from_iter(bound.iter()))
        .map_err(|e| format!("SQL 执行失败: {e}"))?;

    const MAX_CELL_BYTES: usize = 16 * 1024;
    const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;
    let mut rows = Vec::new();
    let mut truncated = false;
    let mut total_bytes = 0usize;
    while let Some(row) = rows_iter
        .next()
        .map_err(|e| format!("读取结果行失败: {e}"))?
    {
        if rows.len() >= limit || total_bytes >= MAX_TOTAL_BYTES {
            truncated = true;
            break;
        }
        let mut cells = Vec::with_capacity(headers.len());
        for idx in 0..headers.len() {
            let cell = match row.get_ref(idx) {
                Ok(ValueRef::Null) => String::new(),
                Ok(ValueRef::Integer(i)) => i.to_string(),
                Ok(ValueRef::Real(f)) => format_float(f),
                Ok(ValueRef::Text(bytes)) => {
                    if bytes.len() > MAX_CELL_BYTES {
                        // 修复原因/依据：单列超大 TEXT 会绕过行数上限撑爆内存与 MCP 响应体。
                        let mut end = MAX_CELL_BYTES;
                        // 修复原因：最多回退 3 个 UTF-8 续字节以避开截断多字节字符，且避免对异常非 UTF-8 数据做 O(N) 扫描。
                        let floor = end.saturating_sub(3);
                        while end > floor && (bytes[end] & 0b1100_0000) == 0b1000_0000 {
                            end -= 1;
                        }
                        let mut s = String::from_utf8_lossy(&bytes[..end]).into_owned();
                        s.push_str("…<已截断>");
                        s
                    } else {
                        String::from_utf8_lossy(bytes).into_owned()
                    }
                }
                Ok(ValueRef::Blob(bytes)) => format!("<blob {} bytes>", bytes.len()),
                Err(err) => format!("<err: {err}>"),
            };
            total_bytes = total_bytes.saturating_add(cell.len());
            cells.push(cell);
        }
        rows.push(cells);
    }

    Ok(QueryOutput {
        headers,
        rows,
        truncated,
    })
}

fn format_float(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{f:.1}")
    } else {
        let s = format!("{f:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn json_to_sql_value(val: &Value) -> rusqlite::types::Value {
    match val {
        Value::Null => rusqlite::types::Value::Null,
        Value::Bool(b) => rusqlite::types::Value::Integer(i64::from(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                rusqlite::types::Value::Integer(i)
            } else {
                rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => rusqlite::types::Value::Text(s.clone()),
        other => rusqlite::types::Value::Text(other.to_string()),
    }
}

/// 格式化查询结果（`markdown` / `json` / `csv`）。
pub fn format_query_output(out: &QueryOutput, format: &str) -> String {
    let mut text = match format.to_ascii_lowercase().as_str() {
        "json" => render_json_records(&out.headers, &out.rows, false),
        "csv" => render_delimited(&out.headers, &out.rows, ','),
        _ => format_markdown_table(&out.headers, &out.rows, out.rows.len().max(1)),
    };
    if out.truncated {
        text.push_str(&format!(
            "\n_提示：结果集已达行数上限（{} 行），可提高 limit 或加 WHERE/LIMIT 收窄。_\n",
            out.rows.len()
        ));
    }
    text
}

/// 在事务中执行 SQLite 写/DDL 脚本。
pub fn exec_sqlite_write(path: &Path, sql: &str) -> Result<Value, String> {
    let mut conn = open_readwrite(path)?;
    let before = conn.total_changes();
    let tx = conn
        .transaction()
        .map_err(|e| format!("开启事务失败: {e}"))?;
    tx.execute_batch(sql)
        .map_err(|e| format!("执行写 SQL 失败（已回滚）: {e}"))?;
    tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    let total_changes = conn.total_changes().saturating_sub(before);
    Ok(json!({
        "path": path.display().to_string(),
        "totalChanges": total_changes,
        "status": "committed"
    }))
}

/// 对比两个 SQLite 数据库的表结构与可选行数差异。
pub fn diff_sqlite_dbs(left: &Path, right: &Path, include_counts: bool) -> Result<Value, String> {
    let l_info = inspect_sqlite(left, false)?;
    let r_info = inspect_sqlite(right, false)?;

    let to_map = |v: &Value| -> BTreeMap<String, Value> {
        v["tables"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                t.get("name")
                    .and_then(Value::as_str)
                    .map(|n| (n.to_string(), t.clone()))
            })
            .collect()
    };
    let l_map = to_map(&l_info);
    let r_map = to_map(&r_info);
    let all_names: BTreeSet<String> = l_map.keys().chain(r_map.keys()).cloned().collect();

    let mut only_left = Vec::new();
    let mut only_right = Vec::new();
    let mut table_diffs = Vec::new();

    for name in all_names {
        match (l_map.get(&name), r_map.get(&name)) {
            (Some(_), None) => only_left.push(name),
            (None, Some(_)) => only_right.push(name),
            (Some(lt), Some(rt)) => {
                let l_cols = col_sig_map(&lt["columns"]);
                let r_cols = col_sig_map(&rt["columns"]);
                let added_cols: Vec<String> = r_cols
                    .keys()
                    .filter(|k| !l_cols.contains_key(*k))
                    .cloned()
                    .collect();
                let removed_cols: Vec<String> = l_cols
                    .keys()
                    .filter(|k| !r_cols.contains_key(*k))
                    .cloned()
                    .collect();
                let changed_cols: Vec<Value> = l_cols
                    .iter()
                    .filter_map(|(k, lv)| {
                        r_cols
                            .get(k)
                            .filter(|rv| *rv != lv)
                            .map(|rv| json!({ "column": k, "left": lv, "right": rv }))
                    })
                    .collect();
                let l_cnt = lt["rowCount"].as_i64();
                let r_cnt = rt["rowCount"].as_i64();
                let count_changed = include_counts && l_cnt != r_cnt;
                if !added_cols.is_empty()
                    || !removed_cols.is_empty()
                    || !changed_cols.is_empty()
                    || count_changed
                {
                    table_diffs.push(json!({
                        "table": name,
                        "addedColumns": added_cols,
                        "removedColumns": removed_cols,
                        "changedColumns": changed_cols,
                        "leftRows": l_cnt,
                        "rightRows": r_cnt,
                    }));
                }
            }
            (None, None) => {}
        }
    }

    Ok(json!({
        "left": left.display().to_string(),
        "right": right.display().to_string(),
        "onlyInLeft": only_left,
        "onlyInRight": only_right,
        "modifiedTables": table_diffs,
    }))
}

fn col_sig_map(cols: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for c in cols.as_array().into_iter().flatten() {
        if let Some(name) = c.get("name").and_then(Value::as_str) {
            let ty = c.get("type").and_then(Value::as_str).unwrap_or("");
            let nn = c.get("notNull").and_then(Value::as_bool).unwrap_or(false);
            map.insert(name.to_string(), format!("{ty} notNull={nn}"));
        }
    }
    map
}

/// 将 1..N 个数据文件导入内存 SQLite 表并执行 SQL。
pub fn query_tabular_files(
    sources: &[(String, &Path, Option<&str>)],
    sql: &str,
    limit: usize,
    max_file_mb: usize,
) -> Result<QueryOutput, String> {
    if sources.is_empty() {
        return Err("至少需要提供一个数据文件".to_string());
    }
    let mut conn =
        Connection::open_in_memory().map_err(|e| format!("创建内存 SQLite 失败: {e}"))?;
    for (table_name, path, fmt_hint) in sources {
        let data = load_tabular_file(path, *fmt_hint, max_file_mb)?;
        load_tabular_into_sqlite(&mut conn, table_name, &data)?;
    }
    conn.execute_batch("PRAGMA query_only = ON;")
        .map_err(|e| e.to_string())?;
    run_select_query(&conn, sql, &[], limit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InferredType {
    Integer,
    Real,
    Text,
}

fn infer_column_type(rows: &[Vec<String>], col_idx: usize) -> InferredType {
    let mut saw_non_empty = false;
    let mut all_int = true;
    let mut all_real = true;
    for row in rows {
        let cell = row.get(col_idx).map(|s| s.trim()).unwrap_or("");
        if cell.is_empty() {
            continue;
        }
        saw_non_empty = true;
        if all_int && cell.parse::<i64>().is_err() {
            all_int = false;
        }
        if all_real && cell.parse::<f64>().is_err() {
            all_real = false;
        }
        if !all_int && !all_real {
            return InferredType::Text;
        }
    }
    if !saw_non_empty {
        InferredType::Text
    } else if all_int {
        InferredType::Integer
    } else if all_real {
        InferredType::Real
    } else {
        InferredType::Text
    }
}

fn load_tabular_into_sqlite(
    conn: &mut Connection,
    table_name: &str,
    data: &TabularData,
) -> Result<(), String> {
    if data.headers.is_empty() {
        return Err(format!("表 `{table_name}` 没有表头或数据为空"));
    }
    let col_types: Vec<InferredType> = (0..data.headers.len())
        .map(|i| infer_column_type(&data.rows, i))
        .collect();
    let cols_ddl: Vec<String> = data
        .headers
        .iter()
        .zip(&col_types)
        .map(|(h, ty)| {
            let sql_ty = match ty {
                InferredType::Integer => "INTEGER",
                InferredType::Real => "REAL",
                InferredType::Text => "TEXT",
            };
            format!("{} {sql_ty}", quote_ident(h))
        })
        .collect();
    let create_sql = format!(
        "CREATE TABLE {} ({});",
        quote_ident(table_name),
        cols_ddl.join(", ")
    );
    conn.execute(&create_sql, [])
        .map_err(|e| format!("建表 `{table_name}` 失败: {e}"))?;

    let placeholders = vec!["?"; data.headers.len()].join(", ");
    let insert_sql = format!(
        "INSERT INTO {} VALUES ({placeholders});",
        quote_ident(table_name)
    );
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    {
        let mut stmt = tx.prepare(&insert_sql).map_err(|e| e.to_string())?;
        for row in &data.rows {
            let vals: Vec<rusqlite::types::Value> = col_types
                .iter()
                .enumerate()
                .map(|(i, ty)| {
                    let raw = row.get(i).map(|s| s.trim()).unwrap_or("");
                    if raw.is_empty() {
                        return rusqlite::types::Value::Null;
                    }
                    match ty {
                        InferredType::Integer => raw
                            .parse::<i64>()
                            .map(rusqlite::types::Value::Integer)
                            .unwrap_or_else(|_| rusqlite::types::Value::Text(raw.to_string())),
                        InferredType::Real => raw
                            .parse::<f64>()
                            .map(rusqlite::types::Value::Real)
                            .unwrap_or_else(|_| rusqlite::types::Value::Text(raw.to_string())),
                        InferredType::Text => {
                            rusqlite::types::Value::Text(row.get(i).cloned().unwrap_or_default())
                        }
                    }
                })
                .collect();
            stmt.execute(rusqlite::params_from_iter(vals.iter()))
                .map_err(|e| format!("插入数据行失败: {e}"))?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// 生成 CSV/TSV/JSONL/JSON 或 SQLite 表的列统计画像。
pub fn profile_tabular(data: &TabularData, top_k: usize) -> Value {
    let row_count = data.rows.len();
    let mut columns = Vec::with_capacity(data.headers.len());
    for (idx, name) in data.headers.iter().enumerate() {
        let ty = infer_column_type(&data.rows, idx);
        let mut nulls = 0usize;
        let mut freq: HashMap<String, usize> = HashMap::new();
        let mut nums: Vec<f64> = Vec::new();
        for row in &data.rows {
            let raw = row.get(idx).map(|s| s.trim()).unwrap_or("");
            if raw.is_empty() {
                nulls += 1;
                continue;
            }
            *freq.entry(raw.to_string()).or_insert(0) += 1;
            if matches!(ty, InferredType::Integer | InferredType::Real)
                && let Ok(v) = raw.parse::<f64>()
                && v.is_finite()
            {
                nums.push(v);
            }
        }
        let distinct_count = freq.len();
        let mut top_vals: Vec<(String, usize)> = freq.into_iter().collect();
        top_vals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top_vals.truncate(top_k);
        let numeric_stats = if !nums.is_empty() {
            nums.sort_by(|a, b| a.total_cmp(b));
            let sum: f64 = nums.iter().sum();
            let mean = sum / (nums.len() as f64);
            let median = if nums.len() % 2 == 1 {
                nums[nums.len() / 2]
            } else {
                (nums[nums.len() / 2 - 1] + nums[nums.len() / 2]) / 2.0
            };
            Some(json!({
                "min": nums.first().copied(),
                "max": nums.last().copied(),
                "mean": (mean * 10000.0).round() / 10000.0,
                "median": (median * 10000.0).round() / 10000.0,
            }))
        } else {
            None
        };
        columns.push(json!({
            "name": name,
            "inferredType": match ty {
                InferredType::Integer => "integer",
                InferredType::Real => "real",
                InferredType::Text => "text",
            },
            "nullCount": nulls,
            "nonNullCount": row_count.saturating_sub(nulls),
            "distinctCount": distinct_count,
            "numericStats": numeric_stats,
            "topValues": top_vals.into_iter().map(|(v, c)| json!({ "value": v, "count": c })).collect::<Vec<_>>(),
        }));
    }
    json!({
        "rowCount": row_count,
        "columnCount": data.headers.len(),
        "columns": columns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_readonly_sql_blocks_multi_statement_and_unsafe_pragma() {
        assert!(ensure_readonly_sql("SELECT 1;").is_ok());
        assert!(ensure_readonly_sql("SELECT 'a;b'").is_ok());
        assert!(ensure_readonly_sql("PRAGMA table_info(users)").is_ok());
        assert!(ensure_readonly_sql("SELECT 1; DROP TABLE users").is_err());
        assert!(ensure_readonly_sql("PRAGMA writable_schema = ON").is_err());
        assert!(ensure_readonly_sql("PRAGMA query_only = OFF").is_err());
        assert!(ensure_readonly_sql("PRAGMA unknown_mutator").is_err());
        assert!(ensure_readonly_sql("DELETE FROM users").is_err());
    }
}
