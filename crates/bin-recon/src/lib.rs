//! `zhuye_bin_recon` —— 对标 morluto/rea 的二进制 / 安装包只读静态侦查插件。
//!
//! 设计约束：目标一律按不可信输入处理——只读、不执行、不反编译；越界即错；大文件按需 seek 读取；
//! 外部反汇编工具桥接默认关闭，开启后也只以固定 argv（不经 shell）调用。

pub mod app;
pub mod bridge;
pub mod config;
pub mod container;
pub mod har;
pub mod identify;
pub mod ledger;
pub mod native;
pub mod reader;
pub mod strings;

use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, mutating_tool, opt_str, opt_str_vec, opt_u64, readonly_tool, req_str, resolve_path,
    tool_json_result,
};

use crate::config::ReconConfig;

const PAGE_DEFAULT: u64 = 100;
const PAGE_MAX: u64 = 2000;
/// `summary` 视图里每个列表最多保留的条数。
const SUMMARY_LIST_CAP: usize = 30;
const NOTE_KINDS: [&str; 3] = ["unknown", "annotation", "finding"];
const NOTE_STATUSES: [&str; 4] = ["open", "resolved", "accepted", "rejected"];

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    let path_prop = json!({ "type": "string", "description": "目标文件或应用目录的绝对路径" });
    json!({
        "tools": [
            readonly_tool(
                "recon_identify",
                "识别二进制/安装包类型（magic 判型、框架归属）、计算 SHA-256、分块熵与内嵌签名偏移。逆向分析的第一步。",
                json!({ "type": "object", "properties": { "path": path_prop }, "required": ["path"] })
            ),
            readonly_tool(
                "recon_native",
                "静态解析 ELF/PE/Mach-O/WASM：段节、依赖库、导入导出符号、build-id、签名与加固标志（PIE/RELRO/NX/ASLR）。不反汇编。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_prop,
                        "detail": { "type": "string", "description": "summary（默认）或列表键：sections / segments / imports / exports / needed / dylibs / custom_sections 等", "default": "summary" },
                        "filter": { "type": "string", "description": "对列表项做子串过滤（不区分大小写）" },
                        "arch": { "type": "integer", "description": "通用二进制（fat）的切片序号，默认 0", "minimum": 0, "default": 0 },
                        "offset": { "type": "integer", "minimum": 0, "default": 0 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 2000, "default": 100 }
                    },
                    "required": ["path"]
                })
            ),
            readonly_tool(
                "recon_strings",
                "流式提取字符串（ASCII / UTF-16LE / UTF-8）并按内容归类（url / email / ip / path / registry / key），支持正则过滤与分页。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_prop,
                        "enc": { "type": "string", "enum": ["all", "ascii", "utf16", "utf8"], "default": "all" },
                        "min_len": { "type": "integer", "minimum": 4, "maximum": 64 },
                        "grep": { "type": "string", "description": "可选正则，仅保留匹配的字符串" },
                        "offset": { "type": "integer", "minimum": 0, "default": 0 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 2000, "default": 100 }
                    },
                    "required": ["path"]
                })
            ),
            readonly_tool(
                "recon_container",
                "列出 ZIP 族（APK/IPA/JAR/…）或 Electron ASAR 的条目清单（不解压），给出目录占比、框架指纹、原生 ABI 与风险标记。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_prop,
                        "filter": { "type": "string", "description": "条目名子串过滤（不区分大小写）" },
                        "offset": { "type": "integer", "minimum": 0, "default": 0 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 2000, "default": 100 }
                    },
                    "required": ["path"]
                })
            ),
            readonly_tool(
                "recon_manifest",
                "统一应用清单：Android（包名/版本/SDK/权限/导出组件/深链）、Apple（bundle id/版本/URL scheme/权限用途）、.NET（程序集与目标框架）、Java、Electron。",
                json!({ "type": "object", "properties": { "path": path_prop }, "required": ["path"] })
            ),
            readonly_tool(
                "recon_js_app",
                "分析 JS/Electron 应用：package.json、bundle 体积、source map 是否随包、端点字符串、Electron 安全姿态线索与疑似密钥（脱敏）。",
                json!({ "type": "object", "properties": { "path": path_prop }, "required": ["path"] })
            ),
            readonly_tool(
                "recon_har",
                "解析 HAR 抓包为 API 面：host、端点模板、状态码分布、查询参数、鉴权方式与第三方域。",
                json!({ "type": "object", "properties": { "path": path_prop }, "required": ["path"] })
            ),
            mutating_tool(
                "recon_extract",
                "把 ZIP/ASAR 中选定的少量条目解出到工作区沙箱目录以供细看。条目名消毒，拒绝路径穿越、加密与符号链接条目，带体积上限。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_prop,
                        "entries": { "type": "array", "items": { "type": "string" }, "description": "条目名或 glob（如 `AndroidManifest.xml`、`lib/arm64-v8a/*.so`）" },
                        "dest": { "type": "string", "description": "可选输出目录（必须在当前工作区内）；默认 `.zhuye/recon/extract/<hash>`" }
                    },
                    "required": ["path", "entries"]
                }),
                false
            ),
            mutating_tool(
                "recon_note_add",
                "向证据账本追加一条记录（unknown 未知项 / annotation 标注 / finding 发现）；给出 id 时更新既有记录（如改状态）。",
                json!({
                    "type": "object",
                    "properties": {
                        "artifact": { "type": "string", "description": "所分析的工件路径" },
                        "sha256": { "type": "string" },
                        "kind": { "type": "string", "enum": ["unknown", "annotation", "finding"], "default": "unknown" },
                        "title": { "type": "string" },
                        "text": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "id": { "type": "string", "description": "要更新的记录 id" },
                        "status": { "type": "string", "enum": ["open", "resolved", "accepted", "rejected"], "default": "open" }
                    },
                    "required": ["artifact", "title"]
                }),
                false
            ),
            readonly_tool(
                "recon_note_list",
                "查询证据账本，可按工件、类型与状态过滤。",
                json!({
                    "type": "object",
                    "properties": {
                        "artifact": { "type": "string" },
                        "kind": { "type": "string", "enum": ["unknown", "annotation", "finding"] },
                        "status": { "type": "string", "enum": ["open", "resolved", "accepted", "rejected"] },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 50 }
                    }
                })
            ),
            readonly_tool(
                "recon_providers",
                "探测本机已有的反汇编工具（radare2 / rizin / llvm-objdump / objdump / gdb）及桥接开关状态。",
                json!({ "type": "object", "properties": {} })
            ),
            readonly_tool(
                "recon_disasm",
                "反汇编一小段代码（需插件配置 allow_external_tools=true，且本机装有可桥接的反汇编工具）。固定参数、不经 shell、带超时与输出上限。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_prop,
                        "target": { "type": "string", "description": "符号名或地址（如 `0x401000`）" },
                        "count": { "type": "integer", "minimum": 1, "maximum": 500, "default": 40 },
                        "max_bytes": { "type": "integer", "minimum": 16, "maximum": 16384, "default": 4096, "description": "最多反汇编的字节窗口" }
                    },
                    "required": ["path", "target"]
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &ReconConfig) -> Value {
    match name {
        "recon_identify" => with_target(args, |p| identify_report(p, cfg)),
        "recon_native" => with_target(args, |p| native_report(p, args)),
        "recon_strings" => with_target(args, |p| strings_report(p, cfg, args)),
        "recon_container" => with_target(args, |p| container_dispatch(p, cfg, args)),
        "recon_manifest" => with_target(args, |p| manifest_dispatch(p, cfg)),
        "recon_js_app" => with_target(args, |p| app::js_app_report(p, cfg)),
        "recon_har" => with_target(args, |p| har_report(p, cfg)),
        "recon_extract" => with_target(args, |p| extract_report(p, cfg, args)),
        "recon_note_add" => note_add(args),
        "recon_note_list" => note_list(args),
        "recon_providers" => tool_json_result(bridge::providers(cfg).map(|v| json!(v))),
        "recon_disasm" => with_target(args, |p| disasm_report(p, cfg, args)),
        other => err_text(format!("未知工具: {other}")),
    }
}

fn with_target(args: &Value, f: impl FnOnce(&Path) -> Result<Value, String>) -> Value {
    let raw = match req_str(args, "path") {
        Ok(v) => v,
        Err(e) => return err_text(e),
    };
    let path = match resolve_path(raw, false) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    tool_json_result(f(&path))
}

/// 工作区内的证据账本路径。
pub fn ledger_path() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".zhuye/recon/ledger.jsonl")
}

fn identify_report(path: &Path, cfg: &ReconConfig) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法访问 {}: {e}", path.display()))?;
    let is_dir = meta.is_dir();
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut identified = if is_dir {
        app::classify_dir(path)?
    } else {
        let r = reader::Reader::open(path)?;
        let head = r.read_up_to(0, identify::HEAD_BYTES)?;
        let mut id = identify::classify(&head, &file_name);
        if id.kind == identify::Kind::Zip
            && let Some(family) = app::refine_zip_family(&r, cfg)?
        {
            id.kind = family;
            id.label = identify::kind_label(family).to_string();
            id.confidence = "内容特征";
        }
        id
    };

    let size = meta.len();
    let cap = cfg.max_file_mb * 1024 * 1024;
    let mut out = json!({
        "path": path.display().to_string(),
        "name": file_name,
        "is_dir": is_dir,
        "size": size,
        "kind": identified.kind,
        "label": std::mem::take(&mut identified.label),
        "confidence": identified.confidence,
    });
    if is_dir {
        out["detail"] =
            json!({ "hint": "目录型工件：用 recon_container 列清单，用 recon_manifest 读清单" });
        return Ok(out);
    }
    if size > cap {
        out["skipped"] = json!(format!(
            "文件超过 max_file_mb={}，已跳过哈希 / 熵 / 内嵌签名扫描",
            cfg.max_file_mb
        ));
        return Ok(out);
    }
    let r = reader::Reader::open(path)?;
    out["sha256"] = json!(identify::sha256_hex(&r)?);
    out["entropy"] = json!(identify::entropy_report(&r, 16 * 1024)?);
    let hits = identify::scan_embedded(&r, 200)?;
    out["embedded_total"] = json!(hits.len());
    out["embedded"] = json!(hits);
    Ok(out)
}

/// `summary` 视图：超长列表截断并标注原始长度（fat 的每个切片递归处理）。
pub fn summarize(info: &Value) -> Value {
    let mut out = info.clone();
    let Some(obj) = out.as_object_mut() else {
        return out;
    };
    let keys: Vec<String> = obj.keys().cloned().collect();
    let mut totals = Vec::new();
    for key in keys {
        let Some(slot) = obj.get_mut(&key) else {
            continue;
        };
        let Value::Array(items) = slot else {
            continue;
        };
        if key == "arches" {
            for arch in items.iter_mut().filter(|a| a.is_object()) {
                *arch = summarize(arch);
            }
        } else if items.len() > SUMMARY_LIST_CAP {
            totals.push((key, items.len()));
            items.truncate(SUMMARY_LIST_CAP);
        }
    }
    for (key, total) in totals {
        obj.insert(format!("{key}_total"), json!(total));
    }
    out
}

fn native_report(path: &Path, args: &Value) -> Result<Value, String> {
    let r = reader::Reader::open(path)?;
    let (kind, info) = native::parse_native(&r)?;
    let detail = opt_str(args, "detail").unwrap_or("summary");
    if detail == "summary" {
        return Ok(json!({ "kind": kind, "detail": "summary", "info": summarize(&info) }));
    }
    let arch = opt_u64(args, "arch", 0) as usize;
    let owner = if kind == identify::Kind::MachoFat {
        info.get("arches")
            .and_then(Value::as_array)
            .and_then(|a| a.get(arch))
            .ok_or_else(|| format!("通用二进制没有第 {arch} 个切片"))?
    } else {
        &info
    };
    let items = owner.get(detail).and_then(Value::as_array).ok_or_else(|| {
        format!("`{kind:?}` 没有列表 `{detail}`；可用键见 summary 视图里除 warnings 外的数组字段")
    })?;
    let filter = opt_str(args, "filter");
    let offset = opt_u64(args, "offset", 0);
    let limit = opt_u64(args, "limit", PAGE_DEFAULT).clamp(1, PAGE_MAX);
    Ok(page(items, filter, offset, limit))
}

/// 过滤 + 分页，返回 `next_offset` 便于续取。
fn page(items: &[Value], filter: Option<&str>, offset: u64, limit: u64) -> Value {
    let needle = filter.map(|f| f.to_ascii_lowercase());
    let matched: Vec<&Value> = items
        .iter()
        .filter(|v| {
            needle
                .as_ref()
                .is_none_or(|n| v.to_string().to_ascii_lowercase().contains(n))
        })
        .collect();
    let start = (offset as usize).min(matched.len());
    let end = (start + limit as usize).min(matched.len());
    let next = if end < matched.len() {
        json!(end as u64)
    } else {
        Value::Null
    };
    json!({
        "total": matched.len(),
        "offset": offset,
        "returned": end - start,
        "next_offset": next,
        "items": matched[start..end],
    })
}

fn container_dispatch(path: &Path, cfg: &ReconConfig, args: &Value) -> Result<Value, String> {
    let filter = opt_str(args, "filter");
    let offset = opt_u64(args, "offset", 0);
    let limit = opt_u64(args, "limit", PAGE_DEFAULT).clamp(1, PAGE_MAX);
    if path.is_dir() {
        return app::dir_report(path, cfg, filter, offset, limit);
    }
    let r = reader::Reader::open(path)?;
    let kind = identify::sniff(&r.read_up_to(0, identify::HEAD_BYTES)?);
    match kind {
        identify::Kind::Zip | identify::Kind::Asar => {
            app::container_report(&r, kind, cfg, filter, offset, limit)
        }
        _ => Err(format!(
            "{} 不是 ZIP 族或 ASAR 容器（识别为 `{}`）",
            path.display(),
            identify::kind_label(kind)
        )),
    }
}

fn manifest_dispatch(path: &Path, cfg: &ReconConfig) -> Result<Value, String> {
    if path.is_dir() {
        return app::manifest_report_dir(path, cfg);
    }
    let r = reader::Reader::open(path)?;
    let kind = identify::classify(
        &r.read_up_to(0, identify::HEAD_BYTES)?,
        &path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    )
    .kind;
    app::manifest_report(&r, path, kind, cfg)
}

fn parse_encs(raw: &str) -> Vec<strings::Enc> {
    match raw {
        "ascii" => vec![strings::Enc::Ascii],
        "utf16" => vec![strings::Enc::Utf16],
        "utf8" => vec![strings::Enc::Utf8],
        _ => vec![strings::Enc::Utf8, strings::Enc::Utf16],
    }
}

fn strings_report(path: &Path, cfg: &ReconConfig, args: &Value) -> Result<Value, String> {
    let r = reader::Reader::open(path)?;
    let encs = parse_encs(opt_str(args, "enc").unwrap_or("all"));
    let min_len = opt_u64(args, "min_len", cfg.strings_min_len as u64).clamp(4, 64) as usize;
    let grep = match opt_str(args, "grep") {
        Some(g) => Some(Regex::new(g).map_err(|e| format!("无效 grep 正则 `{g}`: {e}"))?),
        None => None,
    };
    let offset = opt_u64(args, "offset", 0);
    let limit = opt_u64(args, "limit", PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let scan = strings::extract(
        &r,
        &encs,
        min_len,
        grep.as_ref(),
        offset,
        limit + 1,
        cfg.max_file_mb * 1024 * 1024,
    )?;
    let has_more = scan.hits.len() as u64 > limit;
    let mut hits = scan.hits;
    hits.truncate(limit as usize);
    let next = if has_more {
        json!(offset + hits.len() as u64)
    } else {
        Value::Null
    };
    Ok(json!({
        "matched": scan.matched,
        "scanned_bytes": scan.scanned,
        "complete": scan.complete,
        "offset": offset,
        "returned": hits.len(),
        "next_offset": next,
        "hits": hits,
    }))
}

fn har_report(path: &Path, cfg: &ReconConfig) -> Result<Value, String> {
    let cap = cfg.max_entry_mb * 1024 * 1024;
    let r = reader::Reader::open(path)?;
    if r.size() > cap {
        return Err(format!(
            "HAR 文件超过 max_entry_mb={}，请先拆分",
            cfg.max_entry_mb
        ));
    }
    let bytes = r.read_exact(0, r.size() as usize)?;
    har::parse_har(&bytes, 200_000)
}

fn extract_report(path: &Path, cfg: &ReconConfig, args: &Value) -> Result<Value, String> {
    let patterns = opt_str_vec(args, "entries");
    if patterns.is_empty() {
        return Err("缺少必需参数 `entries`".to_string());
    }
    let r = reader::Reader::open(path)?;
    let kind = identify::sniff(&r.read_up_to(0, identify::HEAD_BYTES)?);
    if !matches!(kind, identify::Kind::Zip | identify::Kind::Asar) {
        return Err(format!(
            "{} 不是 ZIP 族或 ASAR 容器（识别为 `{}`）",
            path.display(),
            identify::kind_label(kind)
        ));
    }
    let dest = match opt_str(args, "dest") {
        Some(raw) => resolve_path(raw, true).map_err(|e| {
            format!(
                "{e}；recon_extract 只允许解出到当前工作区内的目录（默认 {}）",
                cfg.extract_dir
            )
        })?,
        None => {
            let stamp = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .map(|t| {
                    t.duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            // 默认目录同样经 workspace 校验：配置里的 extract_dir 指向工作区外时拒绝，而不是悄悄写出工作区
            let rel = format!(
                "{}/{:016x}",
                cfg.extract_dir.trim_end_matches(['/', '\\']),
                stamp ^ r.size()
            );
            resolve_path(&rel, true).map_err(|e| {
                format!(
                    "{e}；recon_extract 的默认输出目录 `{}` 必须位于当前工作区内（请调整 extract_dir）",
                    cfg.extract_dir
                )
            })?
        }
    };
    let limits = container::extract::ExtractLimits {
        max_entry_bytes: cfg.max_entry_mb * 1024 * 1024,
        max_total_bytes: cfg.max_entry_mb * 1024 * 1024 * 4,
        max_files: 500,
    };
    let mut report = container::extract::extract(&r, kind, &patterns, &dest, &limits)?;
    report["dest"] = json!(dest.display().to_string());
    Ok(report)
}

fn pick_enum(
    raw: Option<&str>,
    allowed: &[&str],
    default: &str,
    label: &str,
) -> Result<String, String> {
    match raw {
        None => Ok(default.to_string()),
        Some(v) if allowed.contains(&v) => Ok(v.to_string()),
        Some(v) => Err(format!(
            "`{label}` 仅支持 {}，收到 `{v}`",
            allowed.join(" / ")
        )),
    }
}

fn note_add(args: &Value) -> Value {
    let res = (|| -> Result<Value, String> {
        let artifact = req_str(args, "artifact")?.to_string();
        let title = req_str(args, "title")?.to_string();
        let kind = pick_enum(opt_str(args, "kind"), &NOTE_KINDS, "unknown", "kind")?;
        let status = pick_enum(opt_str(args, "status"), &NOTE_STATUSES, "open", "status")?;
        let input = ledger::NoteInput {
            artifact,
            sha256: opt_str(args, "sha256").map(str::to_string),
            kind,
            title,
            text: opt_str(args, "text").unwrap_or("").to_string(),
            tags: opt_str_vec(args, "tags"),
        };
        ledger::Ledger::new(ledger_path()).add(
            input,
            opt_str(args, "id").map(str::to_string),
            Some(status),
        )
    })();
    tool_json_result(res)
}

fn note_list(args: &Value) -> Value {
    let limit = opt_u64(args, "limit", 50).clamp(1, 500) as usize;
    tool_json_result(ledger::Ledger::new(ledger_path()).list(
        opt_str(args, "artifact"),
        opt_str(args, "kind"),
        opt_str(args, "status"),
        limit,
    ))
}

fn disasm_report(path: &Path, cfg: &ReconConfig, args: &Value) -> Result<Value, String> {
    let target = req_str(args, "target")?;
    let count = opt_u64(args, "count", 40).clamp(1, 500);
    let max_bytes = opt_u64(args, "max_bytes", 4096).clamp(16, 16_384);
    let out = bridge::disasm(cfg, path, target, count, max_bytes)?;
    Ok(json!({ "tool_output": out }))
}
