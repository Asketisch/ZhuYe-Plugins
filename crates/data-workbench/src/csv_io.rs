//! 纯 Rust RFC 4180 CSV/TSV 解析写入与 JSON/JSONL 表格标准化引擎。

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

/// 解析后的结构化二维表。
#[derive(Debug, Clone)]
pub struct TabularData {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// 根据文件扩展名或显式格式名读取结构化二维表（支持 CSV/TSV/JSONL/JSON 数组）。
pub fn load_tabular_file(
    path: &Path,
    format_hint: Option<&str>,
    max_file_mb: usize,
) -> Result<TabularData, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("无法读取文件元信息 {}: {e}", path.display()))?;
    let max_bytes = (max_file_mb as u64).saturating_mul(1024 * 1024);
    if meta.len() > max_bytes {
        return Err(format!(
            "文件 {} 大小 {} 字节超过上限 {} MiB",
            path.display(),
            meta.len(),
            max_file_mb
        ));
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("读取文件 {} 失败（仅支持 UTF-8 文本）: {e}", path.display()))?;
    let fmt = format_hint
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| infer_format_from_path(path));

    match fmt.as_str() {
        "csv" => Ok(parse_delimited(&raw, ',')),
        "tsv" => Ok(parse_delimited(&raw, '\t')),
        "jsonl" | "ndjson" => parse_jsonl(&raw),
        "json" => parse_json_array(&raw),
        other => Err(format!(
            "不支持的数据格式 `{other}`（支持 csv / tsv / jsonl / json）"
        )),
    }
}

pub fn infer_format_from_path(path: &Path) -> String {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("tsv") | Some("tab") => "tsv".to_string(),
        Some("jsonl") | Some("ndjson") => "jsonl".to_string(),
        Some("json") => "json".to_string(),
        _ => "csv".to_string(),
    }
}

/// 兼容 RFC 4180（引号内逗号/换行与双引号转义 `""`）的 CSV/TSV 解析器。
pub fn parse_delimited(input: &str, delimiter: char) -> TabularData {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            in_quotes = true;
        } else if ch == delimiter {
            row.push(std::mem::take(&mut field));
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                records.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else if ch == '\n' {
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                records.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            field.push(ch);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
    }

    if records.is_empty() {
        return TabularData {
            headers: Vec::new(),
            rows: Vec::new(),
        };
    }

    let raw_headers = records.remove(0);
    let headers = dedup_headers(&raw_headers);
    let col_count = headers.len();
    let rows = records
        .into_iter()
        .map(|mut r| {
            r.resize(col_count, String::new());
            r
        })
        .collect();

    TabularData { headers, rows }
}

fn dedup_headers(raw: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for (idx, h) in raw.iter().enumerate() {
        let base = if h.trim().is_empty() {
            format!("col_{}", idx + 1)
        } else {
            h.trim().to_string()
        };
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while !seen.insert(candidate.clone()) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        out.push(candidate);
    }
    out
}

fn parse_jsonl(input: &str) -> Result<TabularData, String> {
    let mut objs = Vec::new();
    for (idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(line)
            .map_err(|e| format!("JSONL 第 {} 行解析失败: {e}", idx + 1))?;
        objs.push(val);
    }
    values_to_tabular(&objs)
}

fn parse_json_array(input: &str) -> Result<TabularData, String> {
    let val: Value =
        serde_json::from_str(input.trim()).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let items = match val {
        Value::Array(arr) => arr,
        Value::Object(map) => vec![Value::Object(map)],
        _ => return Err("JSON 顶层必须是对象或对象数组".to_string()),
    };
    values_to_tabular(&items)
}

fn values_to_tabular(items: &[Value]) -> Result<TabularData, String> {
    if items.is_empty() {
        return Ok(TabularData {
            headers: Vec::new(),
            rows: Vec::new(),
        });
    }
    let mut header_set = Vec::new();
    let mut seen = BTreeSet::new();
    for item in items {
        if let Some(obj) = item.as_object() {
            for k in obj.keys() {
                if seen.insert(k.clone()) {
                    header_set.push(k.clone());
                }
            }
        } else if seen.insert("value".to_string()) {
            header_set.push("value".to_string());
        }
    }
    let headers = dedup_headers(&header_set);
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let mut r = Vec::with_capacity(headers.len());
        match item {
            Value::Object(obj) => {
                for h in &headers {
                    r.push(json_cell_to_string(obj.get(h)));
                }
            }
            other => {
                for h in &headers {
                    if h == "value" {
                        r.push(json_cell_to_string(Some(other)));
                    } else {
                        r.push(String::new());
                    }
                }
            }
        }
        rows.push(r);
    }
    Ok(TabularData { headers, rows })
}

fn json_cell_to_string(val: Option<&Value>) -> String {
    match val {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// 将二维表渲染为 CSV 或 TSV。
pub fn render_delimited(headers: &[String], rows: &[Vec<String>], delimiter: char) -> String {
    let mut out = String::new();
    write_delimited_row(&mut out, headers, delimiter);
    for row in rows {
        write_delimited_row(&mut out, row, delimiter);
    }
    out
}

fn write_delimited_row(out: &mut String, cells: &[String], delimiter: char) {
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            out.push(delimiter);
        }
        if cell.contains(delimiter)
            || cell.contains('"')
            || cell.contains('\n')
            || cell.contains('\r')
        {
            out.push('"');
            for ch in cell.chars() {
                if ch == '"' {
                    out.push_str("\"\"");
                } else {
                    out.push(ch);
                }
            }
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push('\n');
}

/// 将二维表渲染为 JSON 数组或 JSONL 字符串。
pub fn render_json_records(headers: &[String], rows: &[Vec<String>], jsonl: bool) -> String {
    let mut out = String::new();
    if !jsonl {
        let mut objs = Vec::with_capacity(rows.len());
        for row in rows {
            objs.push(Value::Object(row_to_map(headers, row)));
        }
        return serde_json::to_string_pretty(&objs).unwrap_or_else(|_| "[]".to_string());
    }
    for row in rows {
        let obj = Value::Object(row_to_map(headers, row));
        if let Ok(line) = serde_json::to_string(&obj) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

fn row_to_map(headers: &[String], row: &[String]) -> Map<String, Value> {
    let mut map = Map::new();
    for (idx, h) in headers.iter().enumerate() {
        let raw = row.get(idx).map(String::as_str).unwrap_or("");
        let val = if raw.is_empty() {
            Value::Null
        } else if let Ok(i) = raw.parse::<i64>() {
            Value::Number(i.into())
        } else if let Ok(f) = raw.parse::<f64>() {
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(raw.to_string()))
        } else if raw.eq_ignore_ascii_case("true") {
            Value::Bool(true)
        } else if raw.eq_ignore_ascii_case("false") {
            Value::Bool(false)
        } else {
            Value::String(raw.to_string())
        };
        map.insert(h.clone(), val);
    }
    map
}
