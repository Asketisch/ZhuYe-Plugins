//! Electron ASAR 归档读取器：解析 pickle 封装的 JSON 头，按偏移按需读取文件内容。
//!
//! 一切按不可信输入处理：头部与 JSON 越界即报错，任何位置都不 panic。

use serde::Serialize;
use serde_json::{Map, Value};

use crate::reader::{Bytes, Reader};

/// ASAR 内的单个文件。
#[derive(Debug, Clone, Serialize)]
pub struct AsarEntry {
    pub path: String,
    pub size: u64,
    pub offset: u64,
    /// 未打包在归档内（存放在同目录的 `*.unpacked` 下）。
    pub unpacked: bool,
    /// 即 `package.json` 的 `main` 入口。
    pub executable: bool,
}

/// ASAR 归档。
#[derive(Debug, Clone)]
pub struct Asar {
    pub entries: Vec<AsarEntry>,
    pub data_base: u64,
    pub header_size: u64,
}

const MAX_HEADER_BYTES: u64 = 64 << 20;
const MAX_DEPTH: u32 = 32;

fn walk(
    dir: &Map<String, Value>,
    prefix: &str,
    out: &mut Vec<AsarEntry>,
    max_entries: usize,
    depth: u32,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("ASAR 目录嵌套过深".into());
    }
    for (name, node) in dir {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if let Some(inner) = node.get("files").and_then(Value::as_object) {
            walk(inner, &path, out, max_entries, depth + 1)?;
            continue;
        }
        if out.len() >= max_entries {
            return Err(format!("ASAR 条目数超过上限 {max_entries}"));
        }
        out.push(AsarEntry {
            path,
            size: node.get("size").and_then(Value::as_u64).unwrap_or(0),
            offset: node
                .get("offset")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0),
            unpacked: node
                .get("unpacked")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            executable: false,
        });
    }
    Ok(())
}

/// 把 `package.json` 的 `main` 入口对应的文件标记为可执行入口。
fn mark_entry_point(r: &Reader, entries: &mut [AsarEntry], data_base: u64) {
    let Some(pkg) = entries
        .iter()
        .find(|e| e.path == "package.json" && !e.unpacked && e.size <= 64 * 1024)
    else {
        return;
    };
    let Ok(bytes) = r.read_exact(data_base + pkg.offset, pkg.size as usize) else {
        return;
    };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return;
    };
    let Some(main) = v.get("main").and_then(Value::as_str) else {
        return;
    };
    let m = main.trim_start_matches("./").trim_end_matches('/');
    for cand in [
        m.to_string(),
        format!("{m}.js"),
        format!("{m}.html"),
        format!("{m}/index.js"),
        format!("{m}/index.html"),
    ] {
        if let Some(e) = entries.iter_mut().find(|e| e.path == cand) {
            e.executable = true;
            break;
        }
    }
}

/// 解析 ASAR 头并把嵌套目录展平为文件列表。
pub fn parse(r: &Reader, max_entries: usize) -> Result<Asar, String> {
    let head_bytes = r.read_exact(0, 12)?;
    let head = Bytes::le(&head_bytes);
    let (pickle_len, header_size, json_len) = (
        head.u32(0)?,
        u64::from(head.u32(4)?),
        u64::from(head.u32(8)?),
    );
    // 头部布局：[4][header_size][json_len][json][对齐]，header_size 覆盖后三段
    if pickle_len != 4
        || json_len == 0
        || json_len + 4 > header_size
        || header_size > MAX_HEADER_BYTES
    {
        return Err("不是 ASAR 归档（头部长度异常）".into());
    }
    let json = r.read_exact(12, json_len as usize)?;
    let root: Value =
        serde_json::from_slice(&json).map_err(|e| format!("ASAR 头不是合法 JSON: {e}"))?;
    let files = root
        .get("files")
        .and_then(Value::as_object)
        .ok_or("ASAR 头缺少 files 节点")?;
    let mut entries = Vec::new();
    walk(files, "", &mut entries, max_entries, 0)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let data_base = 8 + header_size;
    mark_entry_point(r, &mut entries, data_base);
    Ok(Asar {
        entries,
        data_base,
        header_size,
    })
}

/// 读取归档内文件内容，超过 `max_out` 字节即报错。
pub fn read_entry(r: &Reader, a: &Asar, e: &AsarEntry, max_out: u64) -> Result<Vec<u8>, String> {
    if e.unpacked {
        return Err(format!("{} 未打包在归档内", e.path));
    }
    if e.size > max_out {
        return Err(format!("{} 大小 {} 超过上限 {max_out}", e.path, e.size));
    }
    r.read_exact(a.data_base + e.offset, e.size as usize)
}
