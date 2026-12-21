//! 纯 Rust ZIP 中央目录读取器：不解压即可列清单，按需解出单个条目（带体积与条目数守卫，支持 ZIP64）。
//!
//! 一切按不可信输入处理：中央目录 / 本地头越界即报错，解压输出按上限截断校验，任何位置都不 panic。

use std::io::Read;

use flate2::read::DeflateDecoder;
use serde::Serialize;

use crate::reader::{Bytes, Reader};

/// 中央目录条目。
#[derive(Debug, Clone, Serialize)]
pub struct ZipEntry {
    pub name: String,
    pub method: String,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub crc32: String,
    pub encrypted: bool,
    pub is_dir: bool,
    pub mtime: Option<String>,
    pub unix_mode: Option<u32>,
    pub is_symlink: bool,
    #[serde(skip)]
    pub method_id: u16,
    #[serde(skip)]
    pub flags: u16,
    #[serde(skip)]
    pub local_off: u64,
}

/// 清单级风险项。
#[derive(Debug, Clone, Serialize)]
pub struct Risk {
    pub name: String,
    pub risk: String,
}

/// 中央目录读取结果。
#[derive(Debug, Clone)]
pub struct ZipDir {
    pub entries: Vec<ZipEntry>,
    pub zip64: bool,
    pub warnings: Vec<String>,
}

const EOCD_SIG: u32 = 0x0605_4B50;
const EOCD64_SIG: u32 = 0x0606_4B50;
const LOC64_SIG: u32 = 0x0706_4B50;
const CDFH_SIG: u32 = 0x0201_4B50;
const LFH_SIG: u32 = 0x0403_4B50;
const MAX_CD_BYTES: u64 = 256 << 20;
/// 解出后超过该大小才考察压缩比。
const HIGH_RATIO_BYTES: u64 = 1 << 20;

fn method_name(m: u16) -> &'static str {
    match m {
        0 => "store",
        1 => "shrink",
        8 => "deflate",
        9 => "deflate64",
        12 => "bzip2",
        14 => "lzma",
        93 => "zstd",
        99 => "aes",
        _ => "unknown",
    }
}

/// DOS 日期时间 → `YYYY-MM-DD HH:MM:SS`（无时区）；日期为 0 或字段非法时返回 `None`。
fn dos_time(t: u16, d: u16) -> Option<String> {
    let (year, month, day) = (
        (d >> 9) as u32 + 1980,
        (d >> 5) as u32 & 0xF,
        d as u32 & 0x1F,
    );
    let (hour, minute, second) = (t as u32 >> 11, t as u32 >> 5 & 0x3F, (t as u32 & 0x1F) * 2);
    if d == 0
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
    ))
}

/// 条目名含 `..` 路径段、绝对路径或盘符即为穿越。
pub fn has_traversal(name: &str) -> bool {
    let drive = name.as_bytes().get(1) == Some(&b':');
    drive
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.split(['/', '\\']).any(|c| c == "..")
}

/// 读取 ZIP64 扩展字段，按基础字段为全 1 的顺序补回 64 位真实值。
fn apply_zip64_extra(extra: &[u8], e: &mut ZipEntry) {
    let b = Bytes::le(extra);
    let mut off = 0usize;
    while off + 4 <= extra.len() {
        let (Ok(id), Ok(len)) = (b.u16(off), b.u16(off + 2)) else {
            return;
        };
        let data = off + 4;
        if id == 0x0001 {
            let mut p = data;
            if e.uncomp_size == u64::from(u32::MAX) && p + 8 <= data + len as usize {
                e.uncomp_size = b.u64(p).unwrap_or(e.uncomp_size);
                p += 8;
            }
            if e.comp_size == u64::from(u32::MAX) && p + 8 <= data + len as usize {
                e.comp_size = b.u64(p).unwrap_or(e.comp_size);
                p += 8;
            }
            if e.local_off == u64::from(u32::MAX) && p + 8 <= data + len as usize {
                e.local_off = b.u64(p).unwrap_or(e.local_off);
            }
            return;
        }
        off = data + len as usize;
    }
}

/// 读取中央目录（不解压任何条目）。
pub fn read_dir(r: &Reader, max_entries: usize) -> Result<ZipDir, String> {
    let size = r.size();
    if size < 22 {
        return Err("文件过短，不包含 ZIP 中央目录".into());
    }
    // EOCD 位于文件尾部，其后最多跟 65535 字节注释：从后向前扫描并用注释长度校验
    let tail_len = size.min(22 + 65_535) as usize;
    let tail_base = size - tail_len as u64;
    let tail = r.read_exact(tail_base, tail_len)?;
    let sig = EOCD_SIG.to_le_bytes();
    let mut eocd = None;
    for pos in (0..=tail.len() - 22).rev() {
        if tail[pos..].starts_with(&sig)
            && pos + 22 + u16::from_le_bytes([tail[pos + 20], tail[pos + 21]]) as usize
                == tail.len()
        {
            eocd = Some(pos);
            break;
        }
    }
    let Some(pos) = eocd else {
        return Err("未找到 ZIP 中央目录（EOCD），文件可能被截断".into());
    };
    let e = Bytes::le(&tail[pos..pos + 22]);
    let (total16, cd_size32, cd_off32) = (
        e.u16(10)? as u64,
        u64::from(e.u32(12)?),
        u64::from(e.u32(16)?),
    );
    let zip64 =
        total16 == 0xFFFF || cd_size32 == u64::from(u32::MAX) || cd_off32 == u64::from(u32::MAX);
    let (mut total, mut cd_size, mut cd_off) = (total16, cd_size32, cd_off32);
    if zip64 {
        // ZIP64：EOCD 之前是 20 字节定位符，指向真正的 EOCD64 记录
        let eocd_abs = tail_base + pos as u64;
        if eocd_abs < 20 {
            return Err("ZIP64 定位符越界".into());
        }
        let loc_bytes = r.read_exact(eocd_abs - 20, 20)?;
        let loc = Bytes::le(&loc_bytes);
        if loc.u32(0)? != LOC64_SIG {
            return Err("ZIP64 定位符签名不符".into());
        }
        let rec_bytes = r.read_exact(loc.u64(8)?, 56)?;
        let rec = Bytes::le(&rec_bytes);
        if rec.u32(0)? != EOCD64_SIG {
            return Err("ZIP64 EOCD 记录签名不符".into());
        }
        total = rec.u64(32)?;
        cd_size = rec.u64(40)?;
        cd_off = rec.u64(48)?;
    }
    if total > max_entries as u64 {
        return Err(format!("条目数 {total} 超过上限 {max_entries}"));
    }
    if cd_size > MAX_CD_BYTES {
        return Err(format!("中央目录大小 {cd_size} 超过上限 {MAX_CD_BYTES}"));
    }
    let cd = r.read_exact(cd_off, cd_size as usize)?;
    let mut warnings = Vec::new();
    let mut entries = Vec::new();
    let mut off = 0usize;
    while entries.len() < total as usize && off + 46 <= cd.len() {
        let b = Bytes::le(&cd[off..]);
        if b.u32(0)? != CDFH_SIG {
            warnings.push(format!("中央目录 offset={off} 签名不符，已停止"));
            break;
        }
        let (flags, method) = (b.u16(8)?, b.u16(10)?);
        let (name_len, extra_len, comment_len) = (
            b.u16(28)? as usize,
            b.u16(30)? as usize,
            b.u16(32)? as usize,
        );
        let name = String::from_utf8_lossy(b.slice(46, name_len)?).into_owned();
        let mode = b.u32(38)? >> 16;
        let mut entry = ZipEntry {
            is_dir: name.ends_with('/'),
            name,
            method: method_name(method).to_string(),
            comp_size: u64::from(b.u32(20)?),
            uncomp_size: u64::from(b.u32(24)?),
            crc32: format!("{:08x}", b.u32(16)?),
            encrypted: flags & 1 != 0,
            mtime: dos_time(b.u16(12)?, b.u16(14)?),
            unix_mode: (mode != 0).then_some(mode & 0xFFFF),
            is_symlink: mode & 0o170_000 == 0o120_000,
            method_id: method,
            flags,
            local_off: u64::from(b.u32(42)?),
        };
        apply_zip64_extra(b.slice(46 + name_len, extra_len)?, &mut entry);
        entries.push(entry);
        off += 46 + name_len + extra_len + comment_len;
    }
    if entries.len() < total as usize {
        warnings.push(format!("中央目录只读到 {} / {total} 个条目", entries.len()));
    }
    Ok(ZipDir {
        entries,
        zip64,
        warnings,
    })
}

/// 标准 CRC-32（IEEE 802.3 多项式）。
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn inflate_limited(raw: &[u8], max_out: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    DeflateDecoder::new(raw)
        .take(max_out.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("deflate 解压失败: {e}"))?;
    if out.len() as u64 > max_out {
        return Err(format!("解出结果超过上限 {max_out} 字节"));
    }
    Ok(out)
}

/// 解出单个条目，超过 `max_out` 字节即报错。
pub fn read_entry(r: &Reader, e: &ZipEntry, max_out: u64) -> Result<Vec<u8>, String> {
    if e.encrypted {
        return Err(format!("条目 {} 已加密，无法解出", e.name));
    }
    if e.is_dir {
        return Ok(Vec::new());
    }
    if e.uncomp_size > max_out {
        return Err(format!(
            "条目 {} 解出大小 {} 超过上限 {max_out}",
            e.name, e.uncomp_size
        ));
    }
    let hdr_bytes = r.read_exact(e.local_off, 30)?;
    let hdr = Bytes::le(&hdr_bytes);
    if hdr.u32(0)? != LFH_SIG {
        return Err(format!("条目 {} 的本地文件头签名不符", e.name));
    }
    let data_off = e.local_off + 30 + u64::from(hdr.u16(26)?) + u64::from(hdr.u16(28)?);
    let raw = r.read_exact(data_off, e.comp_size as usize)?;
    let out = match e.method_id {
        0 => raw,
        8 => inflate_limited(&raw, max_out)?,
        m => return Err(format!("条目 {} 使用不支持的压缩方法 {m}", e.name)),
    };
    if out.len() as u64 != e.uncomp_size {
        return Err(format!("条目 {} 解出大小与清单不符", e.name));
    }
    if format!("{:08x}", crc32(&out)) != e.crc32 {
        return Err(format!("条目 {} 的 CRC 不匹配", e.name));
    }
    Ok(out)
}

/// 汇总条目级风险（路径穿越、加密、符号链接、异常压缩比）。
pub fn entry_risks(entries: &[ZipEntry]) -> Vec<Risk> {
    let mut out = Vec::new();
    for e in entries.iter().filter(|e| !e.is_dir) {
        let risk = if has_traversal(&e.name) {
            Some("路径穿越条目名".to_string())
        } else if e.encrypted {
            Some("加密条目".to_string())
        } else if e.is_symlink {
            Some("符号链接条目".to_string())
        } else if e.comp_size > 0
            && e.uncomp_size > HIGH_RATIO_BYTES
            && e.uncomp_size / e.comp_size > 100
        {
            Some(format!("异常压缩比 {}:1", e.uncomp_size / e.comp_size))
        } else {
            None
        };
        if let Some(risk) = risk {
            out.push(Risk {
                name: e.name.clone(),
                risk,
            });
        }
    }
    out
}
