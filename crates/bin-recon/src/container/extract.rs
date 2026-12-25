//! 按需解出：从 ZIP / ASAR 中把选定条目安全写入沙箱目录（条目名消毒、体积与数量上限）。
//!
//! 条目名一律按不可信输入处理：路径穿越、绝对路径、盘符与反斜杠直接拒绝，任何位置都不 panic。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::container::{asar, zip_dir};
use crate::identify::{Kind, kind_label};
use crate::reader::Reader;

/// 解出上限。
#[derive(Debug, Clone, Copy)]
pub struct ExtractLimits {
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_files: usize,
}

const MAX_LISTED: usize = 20_000;

/// 把条目名转换为安全的工作区相对路径；任一路径段为空、`.`、`..`，或含盘符 / 反斜杠即拒绝。
fn safe_rel(name: &str) -> Option<PathBuf> {
    if name.contains('\\') || name.contains('\0') {
        return None;
    }
    let mut rel = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return None;
        }
        rel.push(part);
    }
    (!rel.as_os_str().is_empty()).then_some(rel)
}

/// 写出一个条目并更新累计值；失败原因直接作为拒绝理由。
fn write_one(
    dest_root: &Path,
    name: &str,
    data: &[u8],
    total: &mut u64,
    written: usize,
    limits: &ExtractLimits,
) -> Result<Value, String> {
    let rel = safe_rel(name).ok_or_else(|| format!("路径穿越或非法条目名: {name}"))?;
    if written >= limits.max_files {
        return Err(format!("超过文件数上限 {}", limits.max_files));
    }
    if total.saturating_add(data.len() as u64) > limits.max_total_bytes {
        return Err(format!("超过总量上限 {} 字节", limits.max_total_bytes));
    }
    let path = dest_root.join(&rel);
    if !path.starts_with(dest_root) {
        return Err(format!("路径穿越条目名: {name}"));
    }
    let mut cur = dest_root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "安全限制：拒绝通过符号链接路径写入 ({})",
                    cur.display()
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("检查目标路径属性失败: {e}")),
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(&path)
        && meta.file_type().is_symlink()
    {
        return Err(format!("安全限制：目标文件是符号链接，拒绝写入: {name}"));
    }
    zhuye_plugin_mcp::atomic_write_bytes(&path, data).map_err(|e| format!("写入失败: {e}"))?;
    *total += data.len() as u64;
    Ok(json!({ "name": name, "size": data.len(), "path": path }))
}

/// 条目解出前的固定拒绝理由（穿越 / 加密 / 符号链接 / 单条目上限）。
fn precheck(
    name: &str,
    encrypted: bool,
    symlink: bool,
    size: u64,
    max_entry: u64,
) -> Option<String> {
    if safe_rel(name).is_none() {
        Some(format!("路径穿越或非法条目名: {name}"))
    } else if encrypted {
        Some("加密条目，无法解出".to_string())
    } else if symlink {
        Some("符号链接条目，不解出".to_string())
    } else if size > max_entry {
        Some(format!("超过单条目上限 {max_entry} 字节（{size} 字节）"))
    } else {
        None
    }
}

/// 按 glob 精确匹配条目并解出到 `dest_root`，返回写入与拒绝清单。
pub fn extract(
    r: &Reader,
    kind: Kind,
    patterns: &[String],
    dest_root: &Path,
    limits: &ExtractLimits,
) -> Result<Value, String> {
    if patterns.is_empty() {
        return Err("patterns 不能为空：请给出要解出的条目 glob".into());
    }
    let mut builder = globset::GlobSetBuilder::new();
    for p in patterns {
        builder.add(globset::Glob::new(p).map_err(|e| format!("glob {p:?} 无效: {e}"))?);
    }
    let globs = builder.build().map_err(|e| format!("glob 构建失败: {e}"))?;
    let (mut written, mut rejected, mut total) = (Vec::new(), Vec::new(), 0u64);

    let zip_family = matches!(kind, Kind::Zip | Kind::Apk | Kind::Ipa | Kind::Jar);
    if zip_family || kind == Kind::Asar {
        let mut handle = |name: &str,
                          encrypted: bool,
                          symlink: bool,
                          extra: Option<String>,
                          size: u64,
                          read: &dyn Fn() -> Result<Vec<u8>, String>| {
            let reason = precheck(name, encrypted, symlink, size, limits.max_entry_bytes).or(extra);
            if let Some(reason) = reason {
                rejected.push(json!({ "name": name, "reason": reason }));
                return;
            }
            match read().and_then(|data| {
                write_one(dest_root, name, &data, &mut total, written.len(), limits)
            }) {
                Ok(item) => written.push(item),
                Err(reason) => rejected.push(json!({ "name": name, "reason": reason })),
            }
        };
        if zip_family {
            let dir = zip_dir::read_dir(r, MAX_LISTED)?;
            for e in dir
                .entries
                .iter()
                .filter(|e| !e.is_dir && globs.is_match(&e.name))
            {
                handle(
                    &e.name,
                    e.encrypted,
                    e.is_symlink,
                    None,
                    e.uncomp_size,
                    &|| zip_dir::read_entry(r, e, limits.max_entry_bytes),
                );
            }
        } else {
            let archive = asar::parse(r, MAX_LISTED)?;
            for e in archive.entries.iter().filter(|e| globs.is_match(&e.path)) {
                let unpacked = e.unpacked.then(|| format!("{} 未打包在归档内", e.path));
                handle(&e.path, false, false, unpacked, e.size, &|| {
                    asar::read_entry(r, &archive, e, limits.max_entry_bytes)
                });
            }
        }
    } else {
        return Err(format!("{} 不支持解出", kind_label(kind)));
    }
    Ok(json!({
        "kind": kind,
        "dest": dest_root,
        "written": written,
        "rejected": rejected,
        "written_count": written.len(),
        "rejected_count": rejected.len(),
        "total_bytes": total,
    }))
}
