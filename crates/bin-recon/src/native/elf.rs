//! ELF 解析：头部 / 节 / 段、动态依赖、dynsym、GNU build-id 与加固标志。
//!
//! 一切按不可信输入处理：头部、节头表、程序头表越界即报错（视为截断文件），
//! 节数据越界只记警告并跳过，任何位置都不 panic。

use serde::Serialize;

use crate::identify::hex_lower;
use crate::reader::{Bytes, Reader};

/// 节表项。
#[derive(Debug, Clone, Serialize)]
pub struct ElfSection {
    pub name: String,
    pub typ: String,
    pub addr: String,
    pub offset: u64,
    pub size: u64,
    pub flags: String,
}

/// 程序头。
#[derive(Debug, Clone, Serialize)]
pub struct ElfSegment {
    pub typ: String,
    pub flags: String,
    pub offset: u64,
    pub vaddr: String,
    pub filesz: u64,
}

/// 动态符号。
#[derive(Debug, Clone, Serialize)]
pub struct ElfSymbol {
    pub name: String,
    pub value: String,
    pub typ: String,
    pub bind: String,
}

/// 加固标志。
#[derive(Debug, Clone, Serialize)]
pub struct Hardening {
    pub pie: bool,
    pub nx: bool,
    pub relro: String,
    pub canary: bool,
    pub stripped: bool,
}

/// ELF 文件信息。
#[derive(Debug, Clone, Serialize)]
pub struct ElfInfo {
    pub class: String,
    pub endian: String,
    pub osabi: String,
    pub typ: String,
    pub machine: String,
    pub entry: String,
    pub interpreter: Option<String>,
    pub sections: Vec<ElfSection>,
    pub segments: Vec<ElfSegment>,
    pub needed: Vec<String>,
    pub soname: Option<String>,
    pub rpath: Option<String>,
    pub runpath: Option<String>,
    pub imports: Vec<ElfSymbol>,
    pub exports: Vec<ElfSymbol>,
    pub build_id: Option<String>,
    pub go_build_id: Option<String>,
    pub notes: Vec<String>,
    pub hardening: Hardening,
    pub language_hints: Vec<String>,
    pub warnings: Vec<String>,
}

const MAX_SECTIONS: usize = 4096;
const MAX_SEGMENTS: usize = 128;
const MAX_SYMBOLS: u64 = 200_000;
const MAX_LISTED_SYMBOLS: usize = 2000;
const MAX_NOTES: usize = 128;
const SHN_XINDEX: u16 = 0xFFFF;
const PN_XNUM: u16 = 0xFFFF;

const DT_NULL: i64 = 0;
const DT_NEEDED: i64 = 1;
const DT_STRTAB: i64 = 5;
const DT_SYMTAB: i64 = 6;
const DT_STRSZ: i64 = 10;
const DT_SYMENT: i64 = 11;
const DT_SONAME: i64 = 14;
const DT_RPATH: i64 = 15;
const DT_HASH: i64 = 4;
const DT_RUNPATH: i64 = 29;
const DT_FLAGS: i64 = 30;
const DT_BIND_NOW: i64 = 24;
const DT_FLAGS_1: i64 = 0x6FFF_FFFB;
const DF_BIND_NOW: u64 = 0x8;
const DF_1_NOW: u64 = 0x1;
const DF_1_PIE: u64 = 0x0800_0000;

const SHT_SYMTAB: u32 = 2;
const SHT_DYNAMIC: u32 = 6;
const SHT_NOTE: u32 = 7;
const SHT_NOBITS: u32 = 8;
const SHT_DYNSYM: u32 = 11;

const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_LOAD: u32 = 1;
const PT_GNU_STACK: u32 = 0x6474_E551;
const PT_GNU_RELRO: u32 = 0x6474_E552;

const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;

/// 节头（已按类别归一为 64 位数值）。
#[derive(Default)]
struct Sh {
    name_off: u32,
    typ: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    entsize: u64,
}

/// 类别与字节序。
#[derive(Clone, Copy)]
struct Arch {
    is64: bool,
    le: bool,
}

/// 程序头。
struct Ph {
    typ: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
}

/// 符号消费端：收集导入 / 导出并顺带识别栈保护与语言线索。
#[derive(Default)]
struct SymSink {
    imports: Vec<ElfSymbol>,
    exports: Vec<ElfSymbol>,
    canary: bool,
    rust_mangled: bool,
    cpp_mangled: bool,
}

impl SymSink {
    fn feed(&mut self, name: String, shndx: u16, info: u8, value: u64) {
        if name.is_empty() {
            return;
        }
        let (bind, typ) = (info >> 4, info & 0x0F);
        if matches!(
            name.as_str(),
            "__stack_chk_fail"
                | "__stack_chk_fail_local"
                | "__stack_chk_guard"
                | "__intel_security_cookie"
        ) {
            self.canary = true;
        }
        if name.starts_with("_ZN4core")
            || name.starts_with("_ZN3std")
            || name.starts_with("_ZN5alloc")
            || name.starts_with("_RN")
        {
            self.rust_mangled = true;
        } else if name.starts_with("_ZN") || name.starts_with("__Z") {
            self.cpp_mangled = true;
        }
        let listed = if shndx == 0 {
            self.imports.len() < MAX_LISTED_SYMBOLS
        } else if (bind == 1 || bind == 2) && typ != 3 {
            self.exports.len() < MAX_LISTED_SYMBOLS
        } else {
            return;
        };
        if !listed {
            return;
        }
        let sym = ElfSymbol {
            name,
            value: format!("0x{value:x}"),
            typ: sym_type_name(typ).to_string(),
            bind: sym_bind_name(bind).to_string(),
        };
        if shndx == 0 {
            self.imports.push(sym);
        } else {
            self.exports.push(sym);
        }
    }
}

fn hex(v: u64) -> String {
    format!("0x{v:x}")
}

fn machine_name(m: u16) -> &'static str {
    match m {
        0 => "none",
        2 => "SPARC",
        3 => "x86",
        4 => "m68k",
        8 => "MIPS",
        20 => "PowerPC",
        21 => "PowerPC64",
        22 => "S390",
        40 => "ARM",
        42 => "SuperH",
        43 => "SPARCv9",
        50 => "IA-64",
        62 => "x86-64",
        83 => "AVR",
        94 => "Xtensa",
        105 => "MSP430",
        183 => "AArch64",
        243 => "RISC-V",
        247 => "BPF",
        258 => "LoongArch",
        _ => "unknown",
    }
}

fn osabi_name(b: u8) -> &'static str {
    match b {
        0 => "System V",
        1 => "HP-UX",
        2 => "NetBSD",
        3 => "Linux",
        6 => "Solaris",
        9 => "FreeBSD",
        12 => "OpenBSD",
        _ => "other",
    }
}

fn type_name(t: u16) -> String {
    match t {
        1 => "REL (可重定位目标文件)".to_string(),
        2 => "EXEC (可执行文件)".to_string(),
        3 => "DYN (位置无关可执行文件或共享库)".to_string(),
        4 => "CORE (核心转储)".to_string(),
        other => format!("未知类型 {other}"),
    }
}

fn sh_type_name(t: u32) -> &'static str {
    match t {
        0 => "NULL",
        1 => "PROGBITS",
        2 => "SYMTAB",
        3 => "STRTAB",
        4 => "RELA",
        5 => "HASH",
        6 => "DYNAMIC",
        7 => "NOTE",
        8 => "NOBITS",
        9 => "REL",
        10 => "SHLIB",
        11 => "DYNSYM",
        14 => "INIT_ARRAY",
        15 => "FINI_ARRAY",
        16 => "PREINIT_ARRAY",
        17 => "GROUP",
        18 => "SYMTAB_SHNDX",
        0x6FFF_FFF5 => "GNU_ATTRIBUTES",
        0x6FFF_FFF6 => "GNU_HASH",
        0x6FFF_FFFD => "VERDEF",
        0x6FFF_FFFE => "VERNEED",
        0x6FFF_FFFF => "VERSYM",
        _ => "UNKNOWN",
    }
}

fn ph_type_name(t: u32) -> &'static str {
    match t {
        0 => "NULL",
        1 => "LOAD",
        2 => "DYNAMIC",
        3 => "INTERP",
        4 => "NOTE",
        5 => "SHLIB",
        6 => "PHDR",
        7 => "TLS",
        0x6474_E550 => "GNU_EH_FRAME",
        0x6474_E551 => "GNU_STACK",
        0x6474_E552 => "GNU_RELRO",
        0x6474_E553 => "GNU_PROPERTY",
        _ => "UNKNOWN",
    }
}

fn sh_flags_name(f: u64) -> String {
    let mut s = String::new();
    for (bit, ch) in [
        (0x1, 'W'),
        (0x2, 'A'),
        (0x4, 'X'),
        (0x10, 'M'),
        (0x20, 'S'),
        (0x40, 'I'),
        (0x80, 'L'),
    ] {
        if f & bit != 0 {
            s.push(ch);
        }
    }
    s
}

fn p_flags_name(f: u32) -> String {
    let mut s = String::new();
    for (bit, ch) in [(4, 'R'), (2, 'W'), (1, 'X')] {
        if f & bit != 0 {
            s.push(ch);
        }
    }
    s
}

fn sym_type_name(t: u8) -> &'static str {
    match t {
        0 => "NOTYPE",
        1 => "OBJECT",
        2 => "FUNC",
        3 => "SECTION",
        4 => "FILE",
        5 => "COMMON",
        6 => "TLS",
        _ => "UNKNOWN",
    }
}

fn sym_bind_name(b: u8) -> &'static str {
    match b {
        0 => "LOCAL",
        1 => "GLOBAL",
        2 => "WEAK",
        10 => "GNU_UNIQUE",
        _ => "UNKNOWN",
    }
}

fn parse_sh(b: Bytes, is64: bool) -> Result<Sh, String> {
    Ok(if is64 {
        Sh {
            name_off: b.u32(0)?,
            typ: b.u32(4)?,
            flags: b.u64(8)?,
            addr: b.u64(16)?,
            offset: b.u64(24)?,
            size: b.u64(32)?,
            link: b.u32(40)?,
            info: b.u32(44)?,
            entsize: b.u64(56)?,
        }
    } else {
        Sh {
            name_off: b.u32(0)?,
            typ: b.u32(4)?,
            flags: b.u32(8)? as u64,
            addr: b.u32(12)? as u64,
            offset: b.u32(16)? as u64,
            size: b.u32(20)? as u64,
            link: b.u32(24)?,
            info: b.u32(28)?,
            entsize: b.u32(36)? as u64,
        }
    })
}

/// 读取一段数据；越界不报错，只记警告并返回空（节内容缺失不应让整个文件判读失败）。
fn read_data(r: &Reader, off: u64, size: u64, warnings: &mut Vec<String>, what: &str) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    match r.read_exact(off, size as usize) {
        Ok(d) => d,
        Err(e) => {
            warnings.push(format!("{what}读取失败，已跳过: {e}"));
            Vec::new()
        }
    }
}

fn cstr(tab: &[u8], off: u64) -> String {
    let Some(rest) = tab.get(off as usize..) else {
        return String::new();
    };
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    String::from_utf8_lossy(&rest[..end]).into_owned()
}

/// 虚拟地址 → 文件偏移：按 PT_LOAD 段映射；无匹配时仅对非位置无关文件按原值回退。
fn vaddr_to_off(addr: u64, ph: &[Ph], size: u64, e_type: u16) -> Option<u64> {
    for p in ph.iter().filter(|p| p.typ == PT_LOAD) {
        if addr >= p.vaddr && addr - p.vaddr < p.filesz {
            return Some(p.offset + (addr - p.vaddr));
        }
    }
    (e_type == ET_EXEC && addr < size).then_some(addr)
}

/// 取表中的一段定长项。
fn part<'a>(table: &'a [u8], le: bool, off: usize, len: usize) -> Result<Bytes<'a>, String> {
    Ok(Bytes::with_endian(
        Bytes::with_endian(table, le).slice(off, len)?,
        le,
    ))
}

/// 解析一条符号表项：`(name_off, info, shndx, value)`。
fn sym_entry(b: Bytes, is64: bool) -> Option<(u32, u8, u16, u64)> {
    if is64 {
        Some((
            b.u32(0).ok()?,
            b.u8(4).ok()?,
            b.u16(6).ok()?,
            b.u64(8).ok()?,
        ))
    } else {
        Some((
            b.u32(0).ok()?,
            b.u8(12).ok()?,
            b.u16(14).ok()?,
            b.u32(4).ok()? as u64,
        ))
    }
}

/// 读取一张符号表，喂给消费端。
fn read_symbols(
    r: &Reader,
    a: Arch,
    s: &Sh,
    strtab: &[u8],
    sink: &mut SymSink,
    warnings: &mut Vec<String>,
) {
    let min = if a.is64 { 24 } else { 16 };
    let entsize = (s.entsize as usize).max(min);
    let count = (s.size / entsize as u64).min(MAX_SYMBOLS);
    let data = read_data(r, s.offset, count * entsize as u64, warnings, "符号表");
    for i in 0..count as usize {
        let Some(e) = data.get(i * entsize..).and_then(|x| x.get(..min)) else {
            break;
        };
        let Some((name_off, info, shndx, value)) = sym_entry(Bytes::with_endian(e, a.le), a.is64)
        else {
            break;
        };
        sink.feed(cstr(strtab, name_off as u64), shndx, info, value);
    }
}

/// 解析 ELF（32/64 位、大小端）。
pub fn parse(r: &Reader) -> Result<ElfInfo, String> {
    let head = r.read_up_to(0, 64)?;
    if head.len() < 52 || head.get(..4) != Some(&[0x7F, b'E', b'L', b'F'][..]) {
        return Err("不是 ELF 文件：魔数不匹配或头部不足 52 字节".into());
    }
    let is64 = match head[4] {
        1 => false,
        2 => true,
        other => return Err(format!("未知 ELF 类别 EI_CLASS={other}")),
    };
    let le = match head[5] {
        1 => true,
        2 => false,
        other => return Err(format!("未知 ELF 字节序 EI_DATA={other}")),
    };
    if head.len() < if is64 { 64 } else { 52 } {
        return Err("ELF 头被截断".into());
    }
    let h = Bytes::with_endian(&head, le);
    let e_type = h.u16(16)?;
    let e_machine = h.u16(18)?;
    let entry = if is64 { h.u64(24)? } else { h.u32(24)? as u64 };
    let (e_phoff, e_shoff) = if is64 {
        (h.u64(32)?, h.u64(40)?)
    } else {
        (h.u32(28)? as u64, h.u32(32)? as u64)
    };
    let (e_phentsize, e_phnum, e_shentsize, e_shnum, e_shstrndx) = if is64 {
        (h.u16(54)?, h.u16(56)?, h.u16(58)?, h.u16(60)?, h.u16(62)?)
    } else {
        (h.u16(42)?, h.u16(44)?, h.u16(46)?, h.u16(48)?, h.u16(50)?)
    };
    let mut warnings = Vec::new();
    let arch = Arch { is64, le };

    // 节头表（含扩展编号：真实数量 / 索引存放在节头 0）
    let sh_ent = if is64 { 64 } else { 40 };
    let mut sh: Vec<Sh> = Vec::new();
    let mut shstrndx = e_shstrndx as usize;
    let mut phnum = e_phnum as usize;
    if e_shoff != 0 {
        if (e_shentsize as usize) < sh_ent {
            return Err(format!("节头项大小 {e_shentsize} 小于 {sh_ent}"));
        }
        let ent = e_shentsize as usize;
        let mut count = e_shnum as usize;
        if count == 0 || shstrndx == SHN_XINDEX as usize || phnum == PN_XNUM as usize {
            let first = parse_sh(Bytes::with_endian(&r.read_exact(e_shoff, ent)?, le), is64)?;
            if count == 0 {
                count = first.size as usize;
            }
            if shstrndx == SHN_XINDEX as usize {
                shstrndx = first.link as usize;
            }
            if phnum == PN_XNUM as usize {
                phnum = first.info as usize;
            }
        }
        if count > MAX_SECTIONS {
            return Err(format!("节数量 {count} 超出上限 {MAX_SECTIONS}"));
        }
        let len = count.checked_mul(ent).ok_or("节头表长度溢出")?;
        let table = r.read_exact(e_shoff, len)?;
        for i in 0..count {
            sh.push(parse_sh(part(&table, le, i * ent, ent)?, is64)?);
        }
    }

    // 程序头表
    let ph_ent = if is64 { 56 } else { 32 };
    let mut ph: Vec<Ph> = Vec::new();
    if e_phoff != 0 && phnum > 0 {
        if (e_phentsize as usize) < ph_ent {
            return Err(format!("程序头项大小 {e_phentsize} 小于 {ph_ent}"));
        }
        if phnum > MAX_SEGMENTS {
            return Err(format!("段数量 {phnum} 超出上限 {MAX_SEGMENTS}"));
        }
        let len = phnum
            .checked_mul(e_phentsize as usize)
            .ok_or("程序头表长度溢出")?;
        let table = r.read_exact(e_phoff, len)?;
        for i in 0..phnum {
            let b = part(&table, le, i * e_phentsize as usize, ph_ent)?;
            let (typ, flags, offset, vaddr, filesz) = if is64 {
                (b.u32(0)?, b.u32(4)?, b.u64(8)?, b.u64(16)?, b.u64(32)?)
            } else {
                (
                    b.u32(0)?,
                    b.u32(24)?,
                    b.u32(4)? as u64,
                    b.u32(8)? as u64,
                    b.u32(16)? as u64,
                )
            };
            ph.push(Ph {
                typ,
                flags,
                offset,
                vaddr,
                filesz,
            });
        }
    }
    let segments: Vec<ElfSegment> = ph
        .iter()
        .map(|p| ElfSegment {
            typ: ph_type_name(p.typ).to_string(),
            flags: p_flags_name(p.flags),
            offset: p.offset,
            vaddr: hex(p.vaddr),
            filesz: p.filesz,
        })
        .collect();

    // 节名
    let shstr = match sh.get(shstrndx) {
        Some(s) if shstrndx != 0 && s.typ != SHT_NOBITS => {
            read_data(r, s.offset, s.size, &mut warnings, ".shstrtab")
        }
        _ => Vec::new(),
    };
    let sections: Vec<ElfSection> = sh
        .iter()
        .map(|s| ElfSection {
            name: cstr(&shstr, s.name_off as u64),
            typ: sh_type_name(s.typ).to_string(),
            addr: hex(s.addr),
            offset: s.offset,
            size: s.size,
            flags: sh_flags_name(s.flags),
        })
        .collect();

    // 解释器
    let interpreter = ph
        .iter()
        .find(|p| p.typ == PT_INTERP)
        .and_then(|p| {
            let data = read_data(r, p.offset, p.filesz.min(4096), &mut warnings, "PT_INTERP");
            (!data.is_empty()).then(|| cstr(&data, 0))
        })
        .filter(|s| !s.is_empty());

    // 动态段
    let dyn_range = ph
        .iter()
        .find(|p| p.typ == PT_DYNAMIC)
        .map(|p| (p.offset, p.filesz))
        .or_else(|| {
            sh.iter()
                .find(|s| s.typ == SHT_DYNAMIC)
                .map(|s| (s.offset, s.size))
        });
    let dynamic = dyn_range
        .map(|(o, s)| read_data(r, o, s, &mut warnings, "动态段"))
        .unwrap_or_default();
    let dyn_ent = if is64 { 16 } else { 8 };
    let mut needed = Vec::new();
    let (mut soname, mut rpath, mut runpath) = (None, None, None);
    let (mut strtab_addr, mut symtab_addr, mut hash_addr, mut strsz) = (None, None, None, 0u64);
    let (mut flags, mut flags1, mut syment) = (0u64, 0u64, 0u64);
    let mut bind_now = false;
    for chunk in dynamic.chunks_exact(dyn_ent) {
        let b = Bytes::with_endian(chunk, le);
        let (tag, val) = if is64 {
            (b.u64(0)? as i64, b.u64(8)?)
        } else {
            (b.u32(0)? as i32 as i64, b.u32(4)? as u64)
        };
        match tag {
            DT_NULL => break,
            DT_NEEDED => needed.push(val),
            DT_SONAME => soname = Some(val),
            DT_RPATH => rpath = Some(val),
            DT_RUNPATH => runpath = Some(val),
            DT_STRTAB => strtab_addr = Some(val),
            DT_SYMTAB => symtab_addr = Some(val),
            DT_STRSZ => strsz = val,
            DT_SYMENT => syment = val,
            DT_HASH => hash_addr = Some(val),
            DT_FLAGS => flags = val,
            DT_BIND_NOW => bind_now = true,
            DT_FLAGS_1 => flags1 = val,
            _ => {}
        }
    }

    // 字符串表：优先按虚拟地址映射，其次取动态节的 sh_link
    let strtab_off = strtab_addr
        .and_then(|a| vaddr_to_off(a, &ph, r.size(), e_type))
        .or_else(|| {
            sh.iter()
                .find(|s| s.typ == SHT_DYNAMIC)
                .and_then(|d| sh.get(d.link as usize))
                .map(|t| t.offset)
        });
    let strtab = strtab_off
        .map(|off| {
            let size = if strsz > 0 {
                strsz.min(16 << 20)
            } else {
                1 << 20
            };
            read_data(r, off, size, &mut warnings, ".dynstr")
        })
        .unwrap_or_default();
    let named = |off: u64| cstr(&strtab, off);
    let needed: Vec<String> = needed
        .iter()
        .map(|o| named(*o))
        .filter(|s| !s.is_empty())
        .collect();

    // 符号
    let mut sink = SymSink::default();
    let dynsym = sh.iter().find(|s| s.typ == SHT_DYNSYM);
    if let Some(s) = dynsym {
        let strings = sh
            .get(s.link as usize)
            .map(|t| read_data(r, t.offset, t.size, &mut warnings, "符号字符串表"))
            .unwrap_or_default();
        read_symbols(r, arch, s, &strings, &mut sink, &mut warnings);
    } else if let (Some(sym_off), Some(hash_off)) = (
        symtab_addr.and_then(|a| vaddr_to_off(a, &ph, r.size(), e_type)),
        hash_addr.and_then(|a| vaddr_to_off(a, &ph, r.size(), e_type)),
    ) {
        let hash = read_data(r, hash_off, 8, &mut warnings, "DT_HASH");
        let count = Bytes::with_endian(&hash, le).u32(4).unwrap_or(0) as u64;
        read_symbols(
            r,
            arch,
            &Sh {
                offset: sym_off,
                size: count.saturating_mul(if syment > 0 {
                    syment
                } else if is64 {
                    24
                } else {
                    16
                }),
                entsize: syment,
                ..Default::default()
            },
            &strtab,
            &mut sink,
            &mut warnings,
        );
    }
    let has_symtab = sh.iter().any(|s| s.typ == SHT_SYMTAB || s.typ == 18);
    for s in sh.iter().filter(|s| s.typ == SHT_SYMTAB) {
        let strings = sh
            .get(s.link as usize)
            .map(|t| read_data(r, t.offset, t.size, &mut warnings, ".strtab"))
            .unwrap_or_default();
        read_symbols(r, arch, s, &strings, &mut sink, &mut warnings);
    }

    // 注释节：GNU ABI / build-id / Go build-id
    let mut notes = Vec::new();
    let (mut build_id, mut go_build_id) = (None, None);
    for s in sh.iter().filter(|s| s.typ == SHT_NOTE) {
        let data = read_data(r, s.offset, s.size, &mut warnings, "注释节");
        let b = Bytes::with_endian(&data, le);
        let mut off = 0usize;
        while off + 12 <= data.len() && notes.len() < MAX_NOTES {
            let (Ok(namesz), Ok(descsz), Ok(ntype)) = (b.u32(off), b.u32(off + 4), b.u32(off + 8))
            else {
                break;
            };
            let padded = |v: u32| (v as usize).div_ceil(4) * 4;
            let (Some(name), Some(desc)) = (
                data.get(off + 12..).and_then(|x| x.get(..namesz as usize)),
                data.get(off + 12 + padded(namesz)..)
                    .and_then(|x| x.get(..descsz as usize)),
            ) else {
                break;
            };
            let name = String::from_utf8_lossy(
                &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())],
            )
            .into_owned();
            let text = match (name.as_str(), ntype) {
                ("GNU", 1) if desc.len() >= 16 => {
                    let os = match b.u32(off + 12 + padded(namesz)) {
                        Ok(0) => "Linux",
                        Ok(1) => "Hurd",
                        Ok(2) => "Solaris",
                        _ => "unknown",
                    };
                    let d = Bytes::with_endian(desc, le);
                    format!(
                        "GNU ABI: {os} {}.{}.{}",
                        d.u32(4).unwrap_or(0),
                        d.u32(8).unwrap_or(0),
                        d.u32(12).unwrap_or(0)
                    )
                }
                ("GNU", 3) => {
                    build_id = Some(hex_lower(desc));
                    format!("GNU build-id: {}", hex_lower(desc))
                }
                ("GNU", 5) => format!(
                    "GNU gold: {}",
                    String::from_utf8_lossy(desc).trim_end_matches('\0')
                ),
                ("Go", 4) => {
                    go_build_id = Some(
                        String::from_utf8_lossy(desc)
                            .trim_end_matches('\0')
                            .to_string(),
                    );
                    format!(
                        "Go build-id: {}",
                        String::from_utf8_lossy(desc).trim_end_matches('\0')
                    )
                }
                _ => format!(
                    "note {} type={ntype}",
                    if name.is_empty() { "(匿名)" } else { &name }
                ),
            };
            notes.push(text);
            off += 12 + padded(namesz) + padded(descsz);
        }
    }

    // 语言线索：.comment、Go 节、修饰符号名
    let mut language_hints = Vec::new();
    fn hint(hints: &mut Vec<String>, s: &str) {
        if !hints.iter().any(|h| h == s) {
            hints.push(s.to_string());
        }
    }
    for s in sh.iter().filter(|s| s.name_off != 0) {
        if s.typ != 1 {
            continue;
        }
        let name = cstr(&shstr, s.name_off as u64);
        if name == ".go.buildinfo" || name == ".note.go.buildid" {
            hint(&mut language_hints, "go");
        }
        if name == ".comment" {
            let text =
                String::from_utf8_lossy(&read_data(r, s.offset, s.size, &mut warnings, ".comment"))
                    .into_owned();
            if text.contains("rustc") {
                hint(&mut language_hints, "rust");
            }
            if text.contains("clang version") {
                hint(&mut language_hints, "c/c++ (clang)");
            }
            if text.contains("GCC:") || text.to_ascii_lowercase().contains("gcc") {
                hint(&mut language_hints, "c/c++ (gcc)");
            }
            if text.contains("Go cmd/compile") || text.contains("go1.") {
                hint(&mut language_hints, "go");
            }
            if text.contains("zig") {
                hint(&mut language_hints, "zig");
            }
        }
    }
    if go_build_id.is_some() {
        hint(&mut language_hints, "go");
    }
    if sink.rust_mangled {
        hint(&mut language_hints, "rust");
    }
    if sink.cpp_mangled {
        hint(&mut language_hints, "c++");
    }

    // 加固标志
    let stack = ph.iter().find(|p| p.typ == PT_GNU_STACK);
    let has_relro = ph.iter().any(|p| p.typ == PT_GNU_RELRO);
    let now = bind_now || flags & DF_BIND_NOW != 0 || flags1 & DF_1_NOW != 0;
    let hardening = Hardening {
        pie: e_type == ET_DYN && (ph.iter().any(|p| p.typ == PT_INTERP) || flags1 & DF_1_PIE != 0),
        nx: stack.is_some_and(|p| p.flags & 1 == 0),
        relro: if has_relro && now {
            "full"
        } else if has_relro {
            "partial"
        } else {
            "none"
        }
        .to_string(),
        canary: sink.canary,
        stripped: !has_symtab,
    };

    Ok(ElfInfo {
        class: if is64 { "64-bit" } else { "32-bit" }.to_string(),
        endian: if le { "little" } else { "big" }.to_string(),
        osabi: osabi_name(head[7]).to_string(),
        typ: type_name(e_type),
        machine: machine_name(e_machine).to_string(),
        entry: hex(entry),
        interpreter,
        sections,
        segments,
        needed,
        soname: soname.map(named).filter(|s| !s.is_empty()),
        rpath: rpath.map(named).filter(|s| !s.is_empty()),
        runpath: runpath.map(named).filter(|s| !s.is_empty()),
        imports: sink.imports,
        exports: sink.exports,
        build_id,
        go_build_id,
        notes,
        hardening,
        language_hints,
        warnings,
    })
}
