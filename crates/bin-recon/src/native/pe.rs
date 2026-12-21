//! PE 解析：COFF / 可选头、节、导入 / 导出、调试目录（PDB 路径）、版本资源、Rich 头、加固标志与 CLR 头。
//!
//! 一切按不可信输入处理：DOS / PE / COFF / 可选头与节表越界即报错（视为截断文件），
//! 数据目录内容异常只记警告并跳过，任何位置都不 panic。

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::container::dotnet::DotnetInfo;
use crate::identify::hex_lower;
use crate::reader::{Bytes, Reader};

/// 节表项。
#[derive(Debug, Clone, Serialize)]
pub struct PeSection {
    pub name: String,
    pub va: String,
    pub vsize: u64,
    pub raw_size: u64,
    pub raw_ptr: u64,
    pub flags: String,
}

/// 一个 DLL 的导入。
#[derive(Debug, Clone, Serialize)]
pub struct PeImport {
    pub dll: String,
    pub functions: Vec<String>,
    pub count: usize,
}

/// Rich 头条目。
#[derive(Debug, Clone, Serialize)]
pub struct RichEntry {
    pub id: u32,
    pub build: u32,
    pub count: u32,
}

/// 加固标志。
#[derive(Debug, Clone, Serialize)]
pub struct PeHardening {
    pub aslr: bool,
    pub high_entropy_va: bool,
    pub dep_nx: bool,
    pub cfg: bool,
    pub no_seh: bool,
    pub wx_sections: Vec<String>,
}

/// PE 文件信息。
#[derive(Debug, Clone, Serialize)]
pub struct PeInfo {
    pub machine: String,
    pub timestamp: Option<String>,
    pub timestamp_note: Option<String>,
    pub is_dll: bool,
    pub subsystem: String,
    pub entry_point_rva: String,
    pub image_base: String,
    pub linker: String,
    pub toolchain_hints: Vec<String>,
    pub rich_header: Option<Vec<RichEntry>>,
    pub sections: Vec<PeSection>,
    pub imports: Vec<PeImport>,
    pub export_dll_name: Option<String>,
    pub exports: Vec<String>,
    pub signed: bool,
    pub pdb_path: Option<String>,
    pub pdb_guid: Option<String>,
    pub version_info: Value,
    pub hardening: PeHardening,
    pub packed_suspect: bool,
    pub dotnet: Option<DotnetInfo>,
    pub warnings: Vec<String>,
}

const MAX_SECTIONS: usize = 96;
const MAX_IMPORTS: usize = 512;
const MAX_FUNCS: usize = 4096;
const MAX_EXPORTS: usize = 4096;
const MAX_RICH: usize = 256;
const MAX_RESOURCE_DEPTH: u8 = 4;

const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
const IMAGE_SCN_CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;
const IMAGE_SCN_MEM_DISCARDABLE: u32 = 0x0200_0000;
const IMAGE_SCN_MEM_SHARED: u32 = 0x1000_0000;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

const IMAGE_FILE_DLL: u16 = 0x2000;
const DLLCHARACTERISTICS_HIGH_ENTROPY_VA: u16 = 0x0020;
const DLLCHARACTERISTICS_DYNAMIC_BASE: u16 = 0x0040;
const DLLCHARACTERISTICS_NX_COMPAT: u16 = 0x0100;
const DLLCHARACTERISTICS_NO_SEH: u16 = 0x0400;
const DLLCHARACTERISTICS_GUARD_CF: u16 = 0x4000;

// 数据目录下标
const DIR_EXPORT: usize = 0;
const DIR_IMPORT: usize = 1;
const DIR_RESOURCE: usize = 2;
const DIR_SECURITY: usize = 4;
const DIR_DEBUG: usize = 6;
const DIR_CLR: usize = 14;

/// 资源类型 ID：RT_VERSION。
const RT_VERSION: u32 = 16;

const PACKED_SECTIONS: &[&str] = &[
    "UPX0", "UPX1", "UPX2", ".aspack", ".adata", ".themida", ".vmp0", ".vmp1",
];

struct Sec {
    name: String,
    va: u32,
    vsize: u32,
    rsize: u32,
    raw: u32,
    chars: u32,
}

/// 解析上下文：RVA → 文件偏移与带边界的读取。
struct Ctx<'a> {
    r: &'a Reader<'a>,
    secs: Vec<Sec>,
    headers_size: u32,
    is64: bool,
    warnings: Vec<String>,
}

impl Ctx<'_> {
    fn to_off(&self, rva: u32) -> Option<u64> {
        if rva < self.headers_size {
            return Some(u64::from(rva));
        }
        self.secs
            .iter()
            .find(|s| rva >= s.va && rva - s.va < s.vsize.max(s.rsize))
            .map(|s| u64::from(s.raw) + u64::from(rva - s.va))
    }

    fn read(&self, rva: u32, len: usize) -> Result<Vec<u8>, String> {
        let off = self
            .to_off(rva)
            .ok_or_else(|| format!("RVA 0x{rva:x} 不落在任何节内"))?;
        self.r.read_exact(off, len)
    }

    /// 读取 RVA 处的 C 字符串（最长 1024 字节）；任何异常返回 `None`。
    fn cstr(&self, rva: u32) -> Option<String> {
        let data = self.r.read_up_to(self.to_off(rva)?, 1024).ok()?;
        let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        Some(String::from_utf8_lossy(&data[..end]).into_owned())
    }

    fn note(&mut self, what: &str, e: String) {
        self.warnings.push(format!("{what}解析失败，已跳过: {e}"));
    }
}

fn hex(v: u64) -> String {
    format!("0x{v:x}")
}

fn machine_name(m: u16) -> &'static str {
    match m {
        0x014C => "x86",
        0x8664 => "x86-64",
        0x01C0 => "ARM",
        0x01C4 => "ARMNT",
        0xAA64 => "ARM64",
        0x0200 => "Itanium",
        0x5032 => "RISC-V32",
        0x5064 => "RISC-V64",
        0x6264 => "LoongArch64",
        0x01F0 => "PowerPC",
        0x01F1 => "PowerPC BE",
        0xEBC => "EFI 字节码",
        _ => "unknown",
    }
}

fn subsystem_name(s: u16) -> &'static str {
    match s {
        1 => "native",
        2 => "windows-gui",
        3 => "console",
        5 => "os2",
        7 => "posix",
        9 => "windows-ce",
        10 => "efi-application",
        11 => "efi-boot-driver",
        12 => "efi-runtime-driver",
        13 => "efi-rom",
        14 => "xbox",
        16 => "windows-boot-application",
        _ => "unknown",
    }
}

fn sec_flags(c: u32) -> String {
    [
        (IMAGE_SCN_CNT_CODE, "code"),
        (IMAGE_SCN_CNT_INITIALIZED_DATA, "initialized-data"),
        (IMAGE_SCN_CNT_UNINITIALIZED_DATA, "uninitialized-data"),
        (IMAGE_SCN_MEM_DISCARDABLE, "discardable"),
        (IMAGE_SCN_MEM_SHARED, "shared"),
        (IMAGE_SCN_MEM_EXECUTE, "execute"),
        (IMAGE_SCN_MEM_READ, "read"),
        (IMAGE_SCN_MEM_WRITE, "write"),
    ]
    .into_iter()
    .filter(|(bit, _)| c & bit != 0)
    .map(|(_, name)| name)
    .collect::<Vec<_>>()
    .join(" ")
}

/// 节名：定长 8 字节，`/N` 形式指向 COFF 字符串表。
fn section_name(r: &Reader, raw: &[u8], strtab: u32) -> Result<String, String> {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let bytes = &raw[..end];
    if bytes.first() == Some(&b'/') && strtab != 0 {
        if let Ok(off) = std::str::from_utf8(&bytes[1..])
            .unwrap_or_default()
            .parse::<u32>()
        {
            // 字符串表以 4 字节长度开头，`/N` 指向的条目再存一个相对偏移
            if let Ok(rel) = r
                .read_exact(u64::from(strtab) + u64::from(off), 4)
                .and_then(|p| Bytes::le(&p).u32(0))
            {
                if let Ok(data) = r.read_up_to(u64::from(strtab) + u64::from(rel), 256) {
                    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                    return Ok(String::from_utf8_lossy(&data[..end]).into_owned());
                }
            }
        }
    }
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn read_thunks(ctx: &Ctx, rva: u32) -> Result<(Vec<String>, usize), String> {
    let (mut funcs, mut count) = (Vec::new(), 0usize);
    if rva == 0 {
        return Ok((funcs, count));
    }
    let ent = if ctx.is64 { 8 } else { 4 };
    for i in 0..MAX_FUNCS as u32 {
        let Ok(d) = ctx.read(rva + i * ent as u32, ent) else {
            break;
        };
        let b = Bytes::le(&d);
        let (v, ord_flag) = if ctx.is64 {
            (b.u64(0)?, 1u64 << 63)
        } else {
            (u64::from(b.u32(0)?), 1u64 << 31)
        };
        if v == 0 {
            break;
        }
        count += 1;
        funcs.push(if v & ord_flag != 0 {
            format!("#{}", v & 0xFFFF)
        } else {
            ctx.cstr((v & 0x7FFF_FFFF) as u32 + 2).unwrap_or_default()
        });
    }
    Ok((funcs, count))
}

fn read_imports(ctx: &Ctx, dir: (u32, u32)) -> Result<Vec<PeImport>, String> {
    let (mut out, mut pos) = (Vec::new(), 0u32);
    if dir.0 == 0 || dir.1 == 0 {
        return Ok(out);
    }
    while pos + 20 <= dir.1 && out.len() < MAX_IMPORTS {
        let d = ctx.read(dir.0 + pos, 20)?;
        if d.iter().all(|&b| b == 0) {
            break;
        }
        let b = Bytes::le(&d);
        let (oft, name_rva, ft) = (b.u32(0)?, b.u32(12)?, b.u32(16)?);
        let (functions, count) = read_thunks(ctx, if oft != 0 { oft } else { ft })?;
        out.push(PeImport {
            dll: ctx.cstr(name_rva).unwrap_or_default(),
            count,
            functions,
        });
        pos += 20;
    }
    Ok(out)
}

fn read_exports(ctx: &Ctx, dir: (u32, u32)) -> Result<(Option<String>, Vec<String>), String> {
    if dir.0 == 0 || dir.1 == 0 {
        return Ok((None, Vec::new()));
    }
    let dir_bytes = ctx.read(dir.0, 40)?;
    let b = Bytes::le(&dir_bytes);
    let (name_rva, n_names, names_rva) = (b.u32(12)?, b.u32(24)?, b.u32(32)?);
    let mut names = Vec::new();
    if names_rva != 0 {
        for i in 0..n_names.min(MAX_EXPORTS as u32) {
            let Ok(ptr) = ctx.read(names_rva + i * 4, 4) else {
                break;
            };
            match Bytes::le(&ptr).u32(0).ok().and_then(|nr| ctx.cstr(nr)) {
                Some(s) => names.push(s),
                None => break,
            }
        }
    }
    Ok((ctx.cstr(name_rva), names))
}

/// 在调试目录里找 CodeView（RSDS）条目，返回 `(PDB 路径, GUID)`。
fn read_debug(ctx: &Ctx, dir: (u32, u32)) -> (Option<String>, Option<String>) {
    if dir.0 == 0 || dir.1 == 0 {
        return (None, None);
    }
    for i in 0..(dir.1 / 28).min(64) {
        let Ok(d) = ctx.read(dir.0 + i * 28, 28) else {
            break;
        };
        let b = Bytes::le(&d);
        let (Ok(typ), Ok(size), Ok(ptr)) = (b.u32(12), b.u32(16), b.u32(24)) else {
            continue;
        };
        if typ != 2 || size == 0 {
            continue;
        }
        let Ok(data) = ctx.r.read_up_to(u64::from(ptr), size.min(4096) as usize) else {
            continue;
        };
        if !data.starts_with(b"RSDS") || data.len() < 24 {
            continue;
        }
        let g = Bytes::le(&data[4..20]);
        let guid = (|| {
            Some(format!(
                "{:08x}-{:04x}-{:04x}-{}",
                g.u32(0).ok()?,
                g.u16(4).ok()?,
                g.u16(6).ok()?,
                hex_lower(&data[12..20])
            ))
        })();
        let path = data[24..]
            .iter()
            .position(|&c| c == 0)
            .map_or(String::new(), |end| {
                String::from_utf8_lossy(&data[24..24 + end]).into_owned()
            });
        return (Some(path), guid);
    }
    (None, None)
}

/// 在资源树里找 `RT_VERSION` 的所有数据条目 `(RVA, 大小)`。
fn find_version_resources(ctx: &Ctx, base: u32) -> Result<Vec<(u32, u32)>, String> {
    fn walk(
        ctx: &Ctx,
        base: u32,
        off: u32,
        level: u8,
        want_type: Option<u32>,
        out: &mut Vec<(u32, u32)>,
    ) -> Result<(), String> {
        if level > MAX_RESOURCE_DEPTH || out.len() >= 16 {
            return Ok(());
        }
        let hdr_bytes = ctx.read(base + off, 16)?;
        let hdr = Bytes::le(&hdr_bytes);
        let n = hdr.u16(12)? + hdr.u16(14)?;
        for i in 0..n.min(512) {
            let e_bytes = ctx.read(base + off + 16 + u32::from(i) * 8, 8)?;
            let e = Bytes::le(&e_bytes);
            let (name, data) = (e.u32(0)?, e.u32(4)?);
            if data & 0x8000_0000 != 0 {
                // 根层只跟进类型 ID 为 RT_VERSION 的目录
                if want_type.is_none_or(|t| name == t) {
                    walk(ctx, base, data & 0x7FFF_FFFF, level + 1, None, out)?;
                }
            } else {
                let d_bytes = ctx.read(base + data, 16)?;
                let d = Bytes::le(&d_bytes);
                out.push((d.u32(0)?, d.u32(4)?));
            }
        }
        Ok(())
    }

    let mut found = Vec::new();
    walk(ctx, base, 0, 0, Some(RT_VERSION), &mut found)?;
    Ok(found)
}

fn snake_case(key: &str) -> String {
    let mut out = String::new();
    for (i, ch) in key.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 && !out.ends_with('_') {
            out.push('_');
        }
        out.extend(ch.to_lowercase());
    }
    out
}

fn utf16_lossy(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .to_string()
}

/// 宽容解析 VS_VERSIONINFO：任何越界或异常只停止当前节点，不报错。
fn parse_version_node(
    d: &[u8],
    start: usize,
    end: usize,
    strings: bool,
    map: &mut Map<String, Value>,
) -> Option<usize> {
    if start >= end || end - start < 6 {
        return None;
    }
    let h = Bytes::le(d.get(start..end)?);
    let (w_len, w_val_len, w_type) = (h.u16(0).ok()?, h.u16(2).ok()?, h.u16(4).ok()?);
    if w_len < 6 {
        return None;
    }
    let node_end = end.min(start + w_len as usize);
    let mut key = String::new();
    let mut off = start + 6;
    while off + 2 <= node_end {
        let unit = h.u16(off - start).ok()?;
        off += 2;
        if unit == 0 {
            break;
        }
        key.push(char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}'));
    }
    if key.is_empty() {
        return None;
    }
    // 根节点的值是定长 VS_FIXEDFILEINFO（按字节计），其余字符串节点按 UTF-16 码元计
    let val_len = if key == "VS_VERSION_INFO" || w_type != 1 {
        w_val_len as usize
    } else {
        w_val_len as usize * 2
    };
    let val_off = start + (off - start).div_ceil(4) * 4;
    let val = d.get(val_off..node_end)?.get(..val_len.min(4096))?;
    if key == "VS_VERSION_INFO" && val.len() >= 24 && Bytes::le(val).u32(0) == Ok(0xFEEF_04BD) {
        let v = Bytes::le(val);
        let part = |off: usize| v.u32(off).unwrap_or(0);
        let ver = |ms: usize, ls: usize| {
            format!(
                "{}.{}.{}.{}",
                part(ms) >> 16,
                part(ms) & 0xFFFF,
                part(ls) >> 16,
                part(ls) & 0xFFFF
            )
        };
        map.insert("file_version_fixed".into(), json!(ver(8, 12)));
        map.insert("product_version_fixed".into(), json!(ver(16, 20)));
    } else if key == "Translation" {
        let langs: Vec<String> = val
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| {
                format!(
                    "{:04x} {:04x}",
                    u16::from_le_bytes([c[0], c[1]]),
                    u16::from_le_bytes([c[2], c[3]])
                )
            })
            .collect();
        map.insert("translations".into(), json!(langs));
    } else if strings && w_type == 1 && w_val_len > 0 {
        map.insert(snake_case(&key), json!(utf16_lossy(val)));
    }
    let strings = strings || key == "StringFileInfo";
    let mut child = start + (val_off + val.len() - start).div_ceil(4) * 4;
    while child < node_end {
        match parse_version_node(d, child, node_end, strings, map) {
            Some(next) if next > child => child = next,
            _ => break,
        }
    }
    Some(node_end)
}

fn read_version(ctx: &Ctx, dir: (u32, u32)) -> Value {
    if dir.0 == 0 || dir.1 == 0 {
        return Value::Null;
    }
    let mut map = Map::new();
    if let Ok(items) = find_version_resources(ctx, dir.0) {
        for (rva, size) in items {
            if let Ok(data) = ctx.read(rva, size.min(64 * 1024) as usize) {
                parse_version_node(&data, 0, data.len(), false, &mut map);
            }
        }
    }
    Value::Object(map)
}

/// 解析 DOS 区里的 Rich 头：`[DanS^key][(prod^key)(count^key)]…["Rich"][key]`。
fn parse_rich(dos_area: &[u8]) -> Option<Vec<RichEntry>> {
    let mut off = dos_area.len().saturating_sub(8);
    off -= off % 4;
    while off >= 4 && !dos_area[off..].starts_with(b"Rich") {
        off -= 4;
    }
    if off < 4 {
        return None;
    }
    let key = Bytes::le(&dos_area[off + 4..off + 8]).u32(0).ok()?;
    let mut words = Vec::new();
    let mut p = off - 4;
    loop {
        let raw = u32::from_le_bytes(dos_area.get(p..p + 4)?.try_into().ok()?);
        words.push(raw ^ key);
        if raw ^ key == 0x536E_6144 || p == 0 {
            break;
        }
        p -= 4;
    }
    // 上面的收集顺序是从 "Rich" 倒着走到 "DanS"，翻转后才是文件里的先后顺序
    words.reverse();
    let first_dans = words.iter().position(|w| *w == 0x536E_6144);
    let mut entries = Vec::new();
    for pair in words[first_dans? + 1..].chunks(2) {
        if pair.len() == 2 && entries.len() < MAX_RICH {
            entries.push(RichEntry {
                id: pair[0] >> 16,
                build: pair[0] & 0xFFFF,
                count: pair[1],
            });
        }
    }
    (!entries.is_empty()).then_some(entries)
}

fn fmt_timestamp(ts: u32) -> Option<String> {
    DateTime::from_timestamp(i64::from(ts), 0)
        .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
}

/// 解析 PE32 / PE32+。
pub fn parse(r: &Reader) -> Result<PeInfo, String> {
    let dos = r.read_up_to(0, 0x40)?;
    if dos.get(..2) != Some(b"MZ") {
        return Err("不是 MZ / PE 文件".into());
    }
    if dos.len() < 0x40 {
        return Err("DOS 头被截断".into());
    }
    let lfanew = u64::from(Bytes::le(&dos).u32(0x3C)?);
    if lfanew < 0x40 || lfanew > r.size() {
        return Err(format!("e_lfanew=0x{lfanew:x} 越界"));
    }
    if r.read_exact(lfanew, 4)? != b"PE\0\0" {
        return Err("PE 签名缺失（仅 DOS 头？）".into());
    }
    let coff_bytes = r.read_exact(lfanew + 4, 20)?;
    let coff = Bytes::le(&coff_bytes);
    let machine = coff.u16(0)?;
    let n_sections = coff.u16(2)? as usize;
    let timestamp = coff.u32(4)?;
    let strtab = coff.u32(8)?;
    let opt_size = coff.u16(16)? as usize;
    let chars = coff.u16(18)?;
    if !(1..=MAX_SECTIONS).contains(&n_sections) {
        return Err(format!("节数量 {n_sections} 异常"));
    }
    if opt_size < 96 {
        return Err("可选头过小".into());
    }
    let opt_bytes = r.read_exact(lfanew + 24, opt_size)?;
    let opt = Bytes::le(&opt_bytes);
    let is64 = match opt.u16(0)? {
        0x10B => false,
        0x20B => true,
        m => return Err(format!("未知可选头魔数 0x{m:x}")),
    };
    let dirs_at = if is64 { 112 } else { 96 };
    let n_dirs = opt.u32(if is64 { 108 } else { 92 })?.min(16) as usize;
    let mut dirs = [(0u32, 0u32); 16];
    for (i, d) in dirs.iter_mut().enumerate().take(n_dirs) {
        *d = (opt.u32(dirs_at + i * 8)?, opt.u32(dirs_at + i * 8 + 4)?);
    }
    let entry = opt.u32(16)?;
    let image_base = if is64 {
        opt.u64(24)?
    } else {
        u64::from(opt.u32(28)?)
    };
    let subsystem = opt.u16(68)?;
    let dll_chars = opt.u16(70)?;
    let headers_size = opt.u32(60)?;
    let linker = format!("{}.{}", opt.u8(2)?, opt.u8(3)?);

    // 节表：原始数据越界即视为截断文件
    let table = r.read_exact(lfanew + 24 + opt_size as u64, n_sections * 40)?;
    let mut secs = Vec::new();
    for i in 0..n_sections {
        let s = Bytes::le(&table[i * 40..(i + 1) * 40]);
        let (vsize, va, rsize, raw, schars) =
            (s.u32(8)?, s.u32(12)?, s.u32(16)?, s.u32(20)?, s.u32(36)?);
        let name = section_name(r, s.slice(0, 8)?, strtab)?;
        if rsize > 0 && u64::from(raw) + u64::from(rsize) > r.size() {
            return Err(format!("节 {name} 的原始数据越界（文件可能被截断）"));
        }
        secs.push(Sec {
            name,
            va,
            vsize,
            rsize,
            raw,
            chars: schars,
        });
    }
    let mut ctx = Ctx {
        r,
        secs,
        headers_size,
        is64,
        warnings: Vec::new(),
    };

    let (mut imports, mut export_dll_name, mut exports) = (Vec::new(), None, Vec::new());
    match read_imports(&ctx, dirs[DIR_IMPORT]) {
        Ok(v) => imports = v,
        Err(e) => ctx.note("导入表", e),
    }
    match read_exports(&ctx, dirs[DIR_EXPORT]) {
        Ok((d, n)) => (export_dll_name, exports) = (d, n),
        Err(e) => ctx.note("导出表", e),
    }
    let (pdb_path, pdb_guid) = read_debug(&ctx, dirs[DIR_DEBUG]);
    let version_info = read_version(&ctx, dirs[DIR_RESOURCE]);

    let rich_header = parse_rich(&r.read_up_to(0x40, (lfanew - 0x40) as usize)?);
    let mut toolchain_hints = Vec::new();
    if rich_header.is_some() {
        toolchain_hints.push("MSVC (Rich 头)".to_string());
    }
    if dirs[DIR_CLR].0 != 0 {
        toolchain_hints.push(".NET".to_string());
    }
    let packed_section = ctx
        .secs
        .iter()
        .any(|s| PACKED_SECTIONS.contains(&s.name.as_str()));
    if packed_section {
        toolchain_hints.push("压缩壳节（UPX / ASPack 类）".to_string());
    }

    let wx_sections = ctx
        .secs
        .iter()
        .filter(|s| s.chars & IMAGE_SCN_MEM_WRITE != 0 && s.chars & IMAGE_SCN_MEM_EXECUTE != 0)
        .map(|s| s.name.clone())
        .collect();
    // 入口点落在不可执行节、或节名带壳特征 → 疑似加壳
    let entry_executable = ctx.secs.iter().any(|s| {
        entry >= s.va && entry - s.va < s.vsize.max(s.rsize) && s.chars & IMAGE_SCN_MEM_EXECUTE != 0
    });

    let dotnet = if dirs[DIR_CLR].0 != 0 {
        match crate::container::dotnet::parse(r, dirs[DIR_CLR].0, &|rva| ctx.to_off(rva)) {
            Ok(info) => Some(info),
            Err(e) => {
                ctx.note(".NET 元数据", e);
                None
            }
        }
    } else {
        None
    };

    let sections: Vec<PeSection> = ctx
        .secs
        .iter()
        .map(|s| PeSection {
            name: s.name.clone(),
            va: hex(u64::from(s.va)),
            vsize: u64::from(s.vsize),
            raw_size: u64::from(s.rsize),
            raw_ptr: u64::from(s.raw),
            flags: sec_flags(s.chars),
        })
        .collect();

    Ok(PeInfo {
        machine: machine_name(machine).to_string(),
        timestamp: fmt_timestamp(timestamp),
        timestamp_note: if timestamp == 0 {
            Some("时间戳为 0：可复现构建或未设置".to_string())
        } else if i64::from(timestamp) > Utc::now().timestamp() + 86_400 {
            Some("时间戳在未来：可能被伪造或为哈希值".to_string())
        } else {
            None
        },
        is_dll: chars & IMAGE_FILE_DLL != 0,
        subsystem: subsystem_name(subsystem).to_string(),
        entry_point_rva: hex(u64::from(entry)),
        image_base: hex(image_base),
        linker,
        toolchain_hints,
        rich_header,
        sections,
        imports,
        export_dll_name,
        exports,
        signed: dirs[DIR_SECURITY].1 != 0,
        pdb_path: pdb_path.filter(|p| !p.is_empty()),
        pdb_guid,
        version_info,
        hardening: PeHardening {
            aslr: dll_chars & DLLCHARACTERISTICS_DYNAMIC_BASE != 0,
            high_entropy_va: dll_chars & DLLCHARACTERISTICS_HIGH_ENTROPY_VA != 0,
            dep_nx: dll_chars & DLLCHARACTERISTICS_NX_COMPAT != 0,
            cfg: dll_chars & DLLCHARACTERISTICS_GUARD_CF != 0,
            no_seh: dll_chars & DLLCHARACTERISTICS_NO_SEH != 0,
            wx_sections,
        },
        packed_suspect: packed_section || !entry_executable,
        dotnet,
        warnings: ctx.warnings,
    })
}
