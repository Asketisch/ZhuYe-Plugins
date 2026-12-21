//! Mach-O 解析：负载命令、依赖 dylib、符号表、版本、代码签名与 entitlements；支持 fat 切片。
//!
//! 一切按不可信输入处理：头部与负载命令区越界即报错（视为截断文件），
//! 单条负载命令内容异常只记警告并跳过，任何位置都不 panic。

use serde::Serialize;
use serde_json::Value;

use crate::container::plist::parse_plist;
use crate::identify::hex_lower;
use crate::reader::{Bytes, Reader};

/// 一条链接的动态库。
#[derive(Debug, Clone, Serialize)]
pub struct MachoDylib {
    pub kind: String,
    pub name: String,
    pub version: Option<String>,
}

/// 段负载命令。
#[derive(Debug, Clone, Serialize)]
pub struct MachoSegment {
    pub name: String,
    pub vmaddr: String,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub prot: String,
    pub sections: usize,
}

/// 单架构 Mach-O 信息。
#[derive(Debug, Clone, Serialize)]
pub struct MachoInfo {
    pub arch: String,
    pub bits: u8,
    pub endian: String,
    pub filetype: String,
    pub flags: Vec<String>,
    pub entry: Option<String>,
    pub platform: Option<String>,
    pub min_os: Option<String>,
    pub sdk: Option<String>,
    pub uuid: Option<String>,
    pub segments: Vec<MachoSegment>,
    pub dylibs: Vec<MachoDylib>,
    pub rpaths: Vec<String>,
    pub imports: Vec<String>,
    pub exports: Vec<String>,
    pub local_symbols: usize,
    pub stripped: bool,
    pub code_signature: Option<u64>,
    pub entitlements: Option<Value>,
    pub encrypted: bool,
    pub warnings: Vec<String>,
}

/// fat 或单架构的汇总。
#[derive(Debug, Clone, Serialize)]
pub struct MachoReport {
    pub fat: bool,
    pub arches: Vec<MachoInfo>,
}

const MAX_COMMANDS: usize = 4096;
const MAX_SYMBOLS: usize = 200_000;
const MAX_LISTED_SYMBOLS: usize = 4000;
const MAX_SLICES: usize = 8;

const MH_MAGIC: u32 = 0xFEED_FACE;
const MH_MAGIC_64: u32 = 0xFEED_FACF;
const MH_CIGAM: u32 = 0xCEFA_EDFE;
const MH_CIGAM_64: u32 = 0xCFFA_EDFE;
const FAT_CIGAM: u32 = 0xBEBA_FECA;
const FAT_CIGAM_64: u32 = 0xBFBA_FECA;

const LC_SEGMENT: u32 = 0x01;
const LC_SYMTAB: u32 = 0x02;
const LC_LOAD_DYLIB: u32 = 0x0C;
const LC_ID_DYLIB: u32 = 0x0D;
const LC_UUID: u32 = 0x1B;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_ENCRYPTION_INFO: u32 = 0x21;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
const LC_ENCRYPTION_INFO_64: u32 = 0x2C;
const LC_VERSION_MIN_TVOS: u32 = 0x2F;
const LC_VERSION_MIN_WATCHOS: u32 = 0x30;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_SEGMENT_64: u32 = 0x19;
const LC_LOAD_WEAK_DYLIB: u32 = 0x8000_0018;
const LC_RPATH: u32 = 0x8000_001C;
const LC_REEXPORT_DYLIB: u32 = 0x8000_001F;
const LC_LAZY_LOAD_DYLIB: u32 = 0x20;
const LC_LOAD_UPWARD_DYLIB: u32 = 0x8000_0023;
const LC_MAIN: u32 = 0x8000_0028;

const N_EXT: u8 = 0x01;
const N_TYPE: u8 = 0x0E;
const N_UNDF: u8 = 0x00;
const N_SECT: u8 = 0x0E;

const SUPERBLOB_MAGIC: u32 = 0xFADE_0CC0;
const CSMAGIC_ENTITLEMENTS: u32 = 5;

fn hex(v: u64) -> String {
    format!("0x{v:x}")
}

/// `x.y.z` 版本号的压缩表示。
fn packed_version(v: u32) -> String {
    format!("{}.{}.{}", v >> 16, (v >> 8) & 0xFF, v & 0xFF)
}

fn cpu_name(cputype: u32) -> &'static str {
    let base = cputype & 0x00FF_FFFF;
    let bits64 = cputype & 0x0100_0000 != 0;
    match base {
        7 if bits64 => "x86_64",
        7 => "x86",
        12 if bits64 => "ARM64",
        12 => "ARM",
        18 if bits64 => "PowerPC64",
        18 => "PowerPC",
        8 => "MIPS",
        6 => "MC98000",
        1 => "VAX",
        10 => "MC680x0",
        11 => "HP-PA",
        14 => "i860",
        15 => "Alpha",
        16 => "RS6000",
        _ => "unknown",
    }
}

fn filetype_name(t: u32) -> &'static str {
    match t {
        1 => "object",
        2 => "execute",
        3 => "fvmlib",
        4 => "core",
        5 => "preload-execute",
        6 => "dylib",
        7 => "dylinker",
        8 => "bundle",
        9 => "dylib-stub",
        10 => "dsym-exec",
        11 => "kext-bundle",
        _ => "unknown",
    }
}

fn flag_names(flags: u32) -> Vec<String> {
    [
        (0x1, "NOUNDEFS"),
        (0x4, "DYLDLINK"),
        (0x8, "BINDATLOAD"),
        (0x20, "SPLIT_SEGS"),
        (0x80, "TWOLEVEL"),
        (0x200, "NO_HEAP_EXECUTION"),
        (0x2000, "HAS_TLV_DESCRIPTORS"),
        (0x8000, "WEAK_DEFINES"),
        (0x1_0000, "BINDS_TO_WEAK"),
        (0x20_0000, "PIE"),
        (0x8000_0000, "DYLIB_IN_CACHE"),
    ]
    .into_iter()
    .filter(|(bit, _)| flags & bit != 0)
    .map(|(_, name)| name.to_string())
    .collect()
}

fn dylib_kind(cmd: u32) -> &'static str {
    match cmd {
        LC_LOAD_DYLIB => "load",
        LC_ID_DYLIB => "id",
        LC_LOAD_WEAK_DYLIB => "weak",
        LC_REEXPORT_DYLIB => "reexport",
        LC_LAZY_LOAD_DYLIB => "lazy",
        LC_LOAD_UPWARD_DYLIB => "upward",
        _ => "load",
    }
}

fn platform_name(platform: u32) -> &'static str {
    match platform {
        1 => "macOS",
        2 => "iOS",
        3 => "tvOS",
        4 => "watchOS",
        5 => "bridgeOS",
        6 => "macCatalyst",
        7 => "iOS 模拟器",
        _ => "unknown",
    }
}

fn uuid_hex(b: &[u8]) -> String {
    format!(
        "{}-{}-{}-{}-{}",
        hex_lower(&b[0..4]),
        hex_lower(&b[4..6]),
        hex_lower(&b[6..8]),
        hex_lower(&b[8..10]),
        hex_lower(&b[10..16])
    )
}

/// 取命令体 `off` 之后的全部字节。
fn rest<'a>(b: Bytes<'a>, off: usize) -> Result<&'a [u8], String> {
    let len = b
        .len()
        .checked_sub(off)
        .ok_or_else(|| format!("偏移 {off} 越界"))?;
    b.slice(off, len)
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// 解析符号表：未定义外部符号为导入，已定义外部符号为导出，其余计为局部符号。
/// `LC_SYMTAB` 给出的表位置。
struct SymTab {
    symoff: u32,
    nsyms: u32,
    stroff: u32,
    strsize: u32,
}

fn read_symbols(r: &Reader, le: bool, is64: bool, tab: SymTab, m: &mut MachoInfo) {
    if tab.nsyms == 0 || tab.strsize == 0 {
        return;
    }
    let ent = if is64 { 16 } else { 12 };
    let count = tab.nsyms.min(MAX_SYMBOLS as u32) as usize;
    let Ok(table) = r.read_exact(u64::from(tab.symoff), count * ent) else {
        m.warnings.push("符号表越界，已跳过".into());
        return;
    };
    let Ok(strtab) = r.read_exact(u64::from(tab.stroff), tab.strsize.min(16 << 20) as usize) else {
        m.warnings.push("字符串表越界，已跳过".into());
        return;
    };
    let name_at = |off: u32| cstr(strtab.get(off as usize..).unwrap_or_default());
    for i in 0..count {
        let b = Bytes::with_endian(&table[i * ent..(i + 1) * ent], le);
        let (Ok(strx), Ok(n_type)) = (b.u32(0), b.u8(4)) else {
            break;
        };
        let name = name_at(strx);
        let is_ext = n_type & N_EXT != 0;
        match (n_type & N_TYPE, is_ext) {
            (N_UNDF, true) if !name.is_empty() && m.imports.len() < MAX_LISTED_SYMBOLS => {
                m.imports.push(name)
            }
            (N_SECT, true) if !name.is_empty() && m.exports.len() < MAX_LISTED_SYMBOLS => {
                m.exports.push(name)
            }
            (_, false) if n_type & N_TYPE != 0 => m.local_symbols += 1,
            _ => {}
        }
    }
}

/// 读取代码签名 superblob 里的 entitlements（XML plist）。
fn read_entitlements(r: &Reader, dataoff: u32, datasize: u32) -> Result<Value, String> {
    let blob = r.read_exact(u64::from(dataoff), datasize.min(4 << 20) as usize)?;
    let b = Bytes::be(&blob);
    if b.u32(0)? != SUPERBLOB_MAGIC {
        return Err("代码签名 superblob 魔数不符".into());
    }
    let count = b.u32(8)?.min(64);
    for i in 0..count {
        let (typ, off) = (b.u32(12 + i as usize * 8)?, b.u32(16 + i as usize * 8)?);
        if typ != CSMAGIC_ENTITLEMENTS || off as usize + 8 > blob.len() {
            continue;
        }
        let magic = Bytes::be(&blob[off as usize..]).u32(0)?;
        // 0xFade7171 = XML plist；DER 形式（0xFade7172）不做解析
        if magic != 0xFADE_7171 {
            return Err("entitlements 为 DER 编码，未解析".into());
        }
        let start = off as usize + 8;
        let text = blob.get(start..).ok_or("entitlements 负载越界")?;
        return parse_plist(text).map_err(|e| format!("entitlements plist 解析失败: {e}"));
    }
    Err("代码签名内无 entitlements".into())
}

/// 解析单个 Mach-O 切片；`be` 为大端文件。
fn parse_thin(r: &Reader, is64: bool, be: bool) -> Result<MachoInfo, String> {
    let le = !be;
    let hlen = if is64 { 32 } else { 28 };
    let head = r.read_exact(0, hlen)?;
    let h = Bytes::with_endian(&head, le);
    let cputype = h.u32(4)?;
    let filetype = h.u32(12)?;
    let ncmds = h.u32(16)?;
    let sizeofcmds = h.u32(20)?;
    let flags = h.u32(24)?;
    if ncmds as usize > MAX_COMMANDS {
        return Err(format!("负载命令数 {ncmds} 超出上限"));
    }
    let cmds = r.read_exact(hlen as u64, sizeofcmds as usize)?;
    let mut m = MachoInfo {
        arch: cpu_name(cputype).to_string(),
        bits: if is64 { 64 } else { 32 },
        endian: if be { "big" } else { "little" }.to_string(),
        filetype: filetype_name(filetype).to_string(),
        flags: flag_names(flags),
        entry: None,
        platform: None,
        min_os: None,
        sdk: None,
        uuid: None,
        segments: Vec::new(),
        dylibs: Vec::new(),
        rpaths: Vec::new(),
        imports: Vec::new(),
        exports: Vec::new(),
        local_symbols: 0,
        stripped: false,
        code_signature: None,
        entitlements: None,
        encrypted: false,
        warnings: Vec::new(),
    };
    let mut off = 0usize;
    while off + 8 <= cmds.len() {
        let ch = Bytes::with_endian(&cmds[off..], le);
        let (Ok(cmd), Ok(size)) = (ch.u32(0), ch.u32(4)) else {
            break;
        };
        let size = size as usize;
        if size < 8 || off + size > cmds.len() {
            m.warnings
                .push(format!("负载命令 offset={off} 长度 {size} 异常，已停止"));
            break;
        }
        let b = Bytes::with_endian(&cmds[off + 8..off + size], le);
        // 任意字段越界都只放弃这一条命令
        if let Err(e) = apply_command(r, cmd, b, is64, &mut m) {
            m.warnings
                .push(format!("负载命令 0x{cmd:x} 内容异常，已跳过: {e}"));
        }
        off += size;
    }
    m.stripped = m.local_symbols == 0;
    Ok(m)
}

/// 处理一条负载命令（`b` 为去掉 8 字节头的命令体，字段偏移均相对命令体）。
fn apply_command(
    r: &Reader,
    cmd: u32,
    b: Bytes,
    is64: bool,
    m: &mut MachoInfo,
) -> Result<(), String> {
    match cmd {
        LC_SEGMENT | LC_SEGMENT_64 => {
            let (vmaddr, vmsize, fileoff, filesize, initprot, nsects) = if is64 {
                (
                    b.u64(16)?,
                    b.u64(24)?,
                    b.u64(32)?,
                    b.u64(40)?,
                    b.u32(52)?,
                    b.u32(56)?,
                )
            } else {
                (
                    u64::from(b.u32(8)?),
                    u64::from(b.u32(12)?),
                    u64::from(b.u32(16)?),
                    u64::from(b.u32(20)?),
                    b.u32(28)?,
                    b.u32(32)?,
                )
            };
            let prot: String = [(1, 'r'), (2, 'w'), (4, 'x')]
                .iter()
                .filter(|(bit, _)| initprot & bit != 0)
                .map(|(_, c)| c)
                .collect();
            m.segments.push(MachoSegment {
                name: cstr(b.slice(0, 16)?),
                vmaddr: hex(vmaddr),
                vmsize,
                fileoff,
                filesize,
                prot,
                sections: nsects as usize,
            });
        }
        LC_LOAD_DYLIB | LC_ID_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB
        | LC_LAZY_LOAD_DYLIB | LC_LOAD_UPWARD_DYLIB => {
            m.dylibs.push(MachoDylib {
                kind: dylib_kind(cmd).to_string(),
                name: cstr(rest(b, 16)?),
                version: b.u32(8).ok().map(packed_version),
            });
        }
        LC_RPATH => m.rpaths.push(cstr(rest(b, 4)?)),
        LC_UUID => m.uuid = Some(uuid_hex(b.slice(0, 16)?)),
        LC_VERSION_MIN_MACOSX
        | LC_VERSION_MIN_IPHONEOS
        | LC_VERSION_MIN_TVOS
        | LC_VERSION_MIN_WATCHOS => {
            m.platform = Some(
                match cmd {
                    LC_VERSION_MIN_IPHONEOS => "iOS",
                    LC_VERSION_MIN_TVOS => "tvOS",
                    LC_VERSION_MIN_WATCHOS => "watchOS",
                    _ => "macOS",
                }
                .to_string(),
            );
            m.min_os = Some(packed_version(b.u32(0)?));
            m.sdk = Some(packed_version(b.u32(4)?));
        }
        LC_BUILD_VERSION => {
            m.platform = Some(platform_name(b.u32(0)?).to_string());
            m.min_os = Some(packed_version(b.u32(4)?));
            m.sdk = Some(packed_version(b.u32(8)?));
        }
        LC_MAIN => m.entry = Some(hex(b.u64(0)?)),
        LC_SYMTAB => {
            let tab = SymTab {
                symoff: b.u32(0)?,
                nsyms: b.u32(4)?,
                stroff: b.u32(8)?,
                strsize: b.u32(12)?,
            };
            read_symbols(r, b.is_le(), is64, tab, m);
        }
        LC_CODE_SIGNATURE => {
            let (dataoff, datasize) = (b.u32(0)?, b.u32(4)?);
            if datasize > 0 {
                m.code_signature = Some(u64::from(dataoff));
                match read_entitlements(r, dataoff, datasize) {
                    Ok(v) => m.entitlements = Some(v),
                    Err(e) => m.warnings.push(e),
                }
            }
        }
        LC_ENCRYPTION_INFO | LC_ENCRYPTION_INFO_64 => m.encrypted = b.u32(8)? != 0,
        _ => {}
    }
    Ok(())
}

/// 解析 Mach-O（含通用二进制的多个切片）。
pub fn parse(r: &Reader) -> Result<MachoReport, String> {
    let head = r.read_exact(0, 4)?;
    let magic = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let (is64, be) = match magic {
        MH_MAGIC => (false, false),
        MH_MAGIC_64 => (true, false),
        MH_CIGAM => (false, true),
        MH_CIGAM_64 => (true, true),
        FAT_CIGAM => return parse_fat(r, false),
        FAT_CIGAM_64 => return parse_fat(r, true),
        _ => return Err("不是 Mach-O 文件（魔数不匹配）".into()),
    };
    Ok(MachoReport {
        fat: false,
        arches: vec![parse_thin(r, is64, be)?],
    })
}

/// 解析通用二进制（fat）：大端头，每个切片给出 cpu 类型与文件内偏移。
fn parse_fat(r: &Reader, wide: bool) -> Result<MachoReport, String> {
    let head_bytes = r.read_exact(0, 8)?;
    let n = Bytes::be(&head_bytes).u32(4)?.min(MAX_SLICES as u32);
    if n == 0 {
        return Err("通用二进制不含切片".into());
    }
    let ent = if wide { 32 } else { 20 };
    let table = r.read_exact(8, n as usize * ent)?;
    let mut arches = Vec::new();
    for i in 0..n as usize {
        let e = Bytes::be(&table[i * ent..(i + 1) * ent]);
        let (off, size) = if wide {
            (e.u64(8)?, e.u64(16)?)
        } else {
            (u64::from(e.u32(8)?), u64::from(e.u32(12)?))
        };
        let slice = r.window(off, size)?;
        let magic = slice.read_exact(0, 4)?;
        let (is64, be) = match u32::from_le_bytes([magic[0], magic[1], magic[2], magic[3]]) {
            MH_MAGIC => (false, false),
            MH_MAGIC_64 => (true, false),
            MH_CIGAM => (false, true),
            MH_CIGAM_64 => (true, true),
            other => return Err(format!("fat 切片 {i} 的魔数 0x{other:x} 无效")),
        };
        arches.push(parse_thin(&slice, is64, be)?);
    }
    Ok(MachoReport { fat: true, arches })
}
