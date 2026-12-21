#![allow(dead_code)]

//! 测试夹具：在测试内手工拼装各格式的最小合法样本
//! （ELF64 / PE32+ / Mach-O / WASM / ZIP / ASAR / 二进制 AndroidManifest / bplist / .NET 元数据 / HAR）。

use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use zhuye_bin_recon::reader::Reader;

pub fn u16le(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}
pub fn u32le(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}
pub fn u64le(v: u64) -> [u8; 8] {
    v.to_le_bytes()
}
pub fn u16be(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}
pub fn u32be(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}
pub fn u64be(v: u64) -> [u8; 8] {
    v.to_be_bytes()
}

pub fn put(d: &mut [u8], off: usize, bytes: &[u8]) {
    d[off..off + bytes.len()].copy_from_slice(bytes);
}
pub fn put_u16le(d: &mut [u8], off: usize, v: u16) {
    put(d, off, &u16le(v));
}
pub fn put_u32le(d: &mut [u8], off: usize, v: u32) {
    put(d, off, &u32le(v));
}
pub fn put_u64le(d: &mut [u8], off: usize, v: u64) {
    put(d, off, &u64le(v));
}

pub fn pad_to(v: &mut Vec<u8>, align: usize) {
    while !v.len().is_multiple_of(align) {
        v.push(0);
    }
}

pub fn reader(b: &[u8]) -> Reader<'_> {
    Reader::new(b)
}

/// 拼接多个字节片段。
pub fn cat(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

#[derive(Default)]
pub struct StrTab {
    pub buf: Vec<u8>,
}

impl StrTab {
    pub fn new() -> Self {
        Self { buf: vec![0] }
    }

    pub fn add(&mut self, s: &str) -> u32 {
        let off = self.buf.len() as u32;
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
        off
    }

    pub fn pos(&self, s: &str) -> u32 {
        self.buf
            .windows(s.len() + 2)
            .position(|w| w[0] == 0 && w[w.len() - 1] == 0 && &w[1..w.len() - 1] == s.as_bytes())
            .map(|p| p as u32 + 1)
            .unwrap_or(u32::MAX)
    }
}

// ───────────────────────── ELF ─────────────────────────

pub const ELF_BUILD_ID: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

fn elf_sym64(name: u32, info: u8, shndx: u16, value: u64) -> [u8; 24] {
    let mut s = [0u8; 24];
    put_u32le(&mut s, 0, name);
    s[4] = info;
    put_u16le(&mut s, 6, shndx);
    put_u64le(&mut s, 8, value);
    s
}

#[allow(clippy::too_many_arguments)]
fn elf_shdr64(
    name: u32,
    typ: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    entsize: u64,
) -> [u8; 64] {
    let mut s = [0u8; 64];
    put_u32le(&mut s, 0, name);
    put_u32le(&mut s, 4, typ);
    put_u64le(&mut s, 8, flags);
    put_u64le(&mut s, 16, addr);
    put_u64le(&mut s, 24, offset);
    put_u64le(&mut s, 32, size);
    put_u32le(&mut s, 40, link);
    put_u64le(&mut s, 56, entsize);
    s
}

fn elf_phdr64(typ: u32, flags: u32, offset: u64, vaddr: u64, filesz: u64) -> [u8; 56] {
    let mut s = [0u8; 56];
    put_u32le(&mut s, 0, typ);
    put_u32le(&mut s, 4, flags);
    put_u64le(&mut s, 8, offset);
    put_u64le(&mut s, 16, vaddr);
    put_u64le(&mut s, 24, vaddr);
    put_u64le(&mut s, 32, filesz);
    put_u64le(&mut s, 40, filesz);
    put_u64le(&mut s, 48, 0x1000);
    s
}

/// 带解释器、动态段、dynsym、GNU build-id 与 symtab 的最小 ELF64 PIE 可执行文件。
pub fn build_elf64() -> Vec<u8> {
    const BASE: u64 = 0x400_000;
    let mut d = vec![0u8; 64 + 4 * 56];
    let mut off = d.len();
    let mut shstr = StrTab::new();
    let mut dynstr = StrTab::new();
    let mut strtab = StrTab::new();

    let interp_off = off;
    let interp: &[u8] = b"/lib/ld.so\0";
    d.extend_from_slice(interp);
    off += interp.len();

    let note_off = off;
    let mut note = Vec::new();
    note.extend_from_slice(&u32le(4));
    note.extend_from_slice(&u32le(ELF_BUILD_ID.len() as u32));
    note.extend_from_slice(&u32le(3));
    note.extend_from_slice(b"GNU\0");
    note.extend_from_slice(&ELF_BUILD_ID);
    d.extend_from_slice(&note);
    off += note.len();

    let text_off = off;
    d.extend_from_slice(&[0xC3; 8]);

    let o_libc = dynstr.add("libc.so.6");
    let o_libm = dynstr.add("libm.so.6");
    let o_soname = dynstr.add("demo.so");
    let o_runpath = dynstr.add("/usr/lib");
    let o_chk = dynstr.add("__stack_chk_fail");
    let o_main = dynstr.add("main");
    let dynstr_off = d.len();
    d.extend_from_slice(&dynstr.buf);

    let dynsym_off = d.len();
    for sym in [
        elf_sym64(0, 0, 0, 0),
        elf_sym64(o_chk, 0x12, 0, 0),
        elf_sym64(o_main, 0x12, 3, BASE + text_off as u64),
    ] {
        d.extend_from_slice(&sym);
    }

    let dynamic_off = d.len();
    let entries: [(i64, u64); 10] = [
        (1, o_libc as u64),
        (1, o_libm as u64),
        (14, o_soname as u64),
        (29, o_runpath as u64),
        (5, BASE + dynstr_off as u64),
        (10, dynstr.buf.len() as u64),
        (6, BASE + dynsym_off as u64),
        (30, 0x8),
        (0x6ffffffb, 0x0800_0001),
        (0, 0),
    ];
    for (tag, val) in entries {
        d.extend_from_slice(&tag.to_le_bytes());
        d.extend_from_slice(&u64le(val));
    }
    let dynamic_len = d.len() - dynamic_off;

    let comment_off = d.len();
    let comment: &[u8] = b"rustc version 1.100.0\nGCC: (Ubuntu 11.4.0) 11.4.0\0";
    d.extend_from_slice(comment);

    let o_local = strtab.add("local_fn");
    let symtab_off = d.len();
    d.extend_from_slice(&elf_sym64(0, 0, 0, 0));
    d.extend_from_slice(&elf_sym64(o_local, 0x02, 3, BASE + text_off as u64 + 4));
    let strtab_off = d.len();
    d.extend_from_slice(&strtab.buf);

    let names = [
        ".interp",
        ".note.gnu.build-id",
        ".text",
        ".dynstr",
        ".dynsym",
        ".dynamic",
        ".comment",
        ".symtab",
        ".strtab",
        ".shstrtab",
    ];
    let n: Vec<u32> = names.iter().map(|s| shstr.add(s)).collect();
    let shstrtab_off = d.len();
    d.extend_from_slice(&shstr.buf);
    pad_to(&mut d, 8);
    let shoff = d.len();

    let addr = |o: usize| BASE + o as u64;
    let sections = [
        elf_shdr64(
            n[0],
            1,
            2,
            addr(interp_off),
            interp_off as u64,
            interp.len() as u64,
            0,
            0,
        ),
        elf_shdr64(
            n[1],
            7,
            2,
            addr(note_off),
            note_off as u64,
            note.len() as u64,
            0,
            0,
        ),
        elf_shdr64(n[2], 1, 6, addr(text_off), text_off as u64, 8, 0, 0),
        elf_shdr64(
            n[3],
            3,
            2,
            addr(dynstr_off),
            dynstr_off as u64,
            dynstr.buf.len() as u64,
            0,
            0,
        ),
        elf_shdr64(n[4], 11, 2, addr(dynsym_off), dynsym_off as u64, 72, 4, 24),
        elf_shdr64(
            n[5],
            6,
            3,
            addr(dynamic_off),
            dynamic_off as u64,
            dynamic_len as u64,
            4,
            16,
        ),
        elf_shdr64(
            n[6],
            1,
            0x30,
            0,
            comment_off as u64,
            comment.len() as u64,
            0,
            0,
        ),
        elf_shdr64(n[7], 2, 0, 0, symtab_off as u64, 48, 9, 24),
        elf_shdr64(
            n[8],
            3,
            0,
            0,
            strtab_off as u64,
            strtab.buf.len() as u64,
            0,
            0,
        ),
        elf_shdr64(
            n[9],
            3,
            0,
            0,
            shstrtab_off as u64,
            shstr.buf.len() as u64,
            0,
            0,
        ),
    ];
    d.extend_from_slice(&[0u8; 64]);
    for s in sections {
        d.extend_from_slice(&s);
    }

    let total = d.len() as u64;
    let ph = [
        elf_phdr64(1, 5, 0, BASE, total),
        elf_phdr64(
            3,
            4,
            interp_off as u64,
            BASE + interp_off as u64,
            interp.len() as u64,
        ),
        elf_phdr64(0x6474e551, 6, 0, 0, 0),
        elf_phdr64(
            0x6474e552,
            4,
            dynamic_off as u64,
            BASE + dynamic_off as u64,
            dynamic_len as u64,
        ),
    ];
    for (i, p) in ph.iter().enumerate() {
        put(&mut d, 64 + i * 56, p);
    }

    put(&mut d, 0, b"\x7fELF");
    d[4] = 2;
    d[5] = 1;
    d[6] = 1;
    put_u16le(&mut d, 16, 3);
    put_u16le(&mut d, 18, 62);
    put_u32le(&mut d, 20, 1);
    put_u64le(&mut d, 24, BASE + text_off as u64);
    put_u64le(&mut d, 32, 64);
    put_u64le(&mut d, 40, shoff as u64);
    put_u16le(&mut d, 52, 64);
    put_u16le(&mut d, 54, 56);
    put_u16le(&mut d, 56, 4);
    put_u16le(&mut d, 58, 64);
    put_u16le(&mut d, 60, 11);
    put_u16le(&mut d, 62, 10);
    d
}

/// 仅 52 字节头、无节无段的 ELF32 大端共享库。
pub fn build_elf32_be_header() -> Vec<u8> {
    let mut d = vec![0u8; 52];
    put(&mut d, 0, b"\x7fELF");
    d[4] = 1;
    d[5] = 2;
    d[6] = 1;
    put(&mut d, 16, &u16be(3));
    put(&mut d, 18, &u16be(20));
    put(&mut d, 20, &u32be(1));
    d
}

// ───────────────────────── PE32+ ─────────────────────────

pub struct PeOpts {
    pub pdb: bool,
    pub version: bool,
    /// .NET 元数据根（放到 .text 内），`Some` 时带 CLR 头。
    pub clr: Option<Vec<u8>>,
}

impl Default for PeOpts {
    fn default() -> Self {
        Self {
            pdb: true,
            version: true,
            clr: None,
        }
    }
}

struct Arena {
    buf: Vec<u8>,
    base: u32,
}

impl Arena {
    fn alloc(&mut self, bytes: &[u8]) -> u32 {
        let rva = self.base + self.buf.len() as u32;
        self.buf.extend_from_slice(bytes);
        rva
    }

    fn alloc_u32(&mut self, vals: &[u32]) -> u32 {
        let mut b = Vec::new();
        for v in vals {
            b.extend_from_slice(&u32le(*v));
        }
        self.alloc(&b)
    }

    fn alloc_u64(&mut self, vals: &[u64]) -> u32 {
        let mut b = Vec::new();
        for v in vals {
            b.extend_from_slice(&u64le(*v));
        }
        self.alloc(&b)
    }
}

/// 节表项规格：`(名称, 虚拟地址, 虚拟大小, 原始大小, 原始偏移, 属性)`。
type SecSpec = (&'static [u8; 8], u32, u32, u32, u32, u32);

/// `e_lfanew`：PE 签名所在文件偏移。
const PE_OFF: usize = 0x58;
const PE_RDATA_RVA: u32 = 0x2000;
const PE_TEXT_RAW: usize = 0x200;
const PE_RDATA_RAW: usize = 0x600;
const PE_RSRC_RVA: u32 = 0x4000;
const PE_RSRC_RAW: usize = 0x1000;

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16le).collect()
}

fn vs_node(wtype: u16, key: &str, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&u16le(0));
    let value_length = if wtype == 1 {
        (value.len() / 2) as u16
    } else {
        value.len() as u16
    };
    v.extend_from_slice(&u16le(value_length));
    v.extend_from_slice(&u16le(wtype));
    v.extend_from_slice(&utf16z(key));
    pad_to(&mut v, 4);
    v.extend_from_slice(value);
    if !value.is_empty() {
        pad_to(&mut v, 4);
    }
    for c in children {
        v.extend_from_slice(c);
    }
    let len = v.len() as u16;
    put_u16le(&mut v, 0, len);
    v
}

fn build_vs_versioninfo() -> Vec<u8> {
    let mut fixed = Vec::new();
    fixed.extend_from_slice(&u32le(0xFEEF_04BD));
    fixed.extend_from_slice(&u32le(0x1_0000));
    for _ in 0..2 {
        fixed.extend_from_slice(&u32le(0x0001_0002));
        fixed.extend_from_slice(&u32le(0x0003_0004));
    }
    fixed.resize(52, 0);
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Demo Inc"),
        ("FileDescription", "Demo app"),
        ("FileVersion", "1.2.3.4"),
        ("InternalName", "demo"),
        ("OriginalFilename", "demo.exe"),
        ("ProductName", "Demo"),
        ("ProductVersion", "1.2.3.4"),
    ]
    .iter()
    .map(|(k, val)| vs_node(1, k, &utf16z(val), &[]))
    .collect();
    let table = vs_node(1, "040904b0", &[], &strings);
    let sfi = vs_node(1, "StringFileInfo", &[], &[table]);
    vs_node(0, "VS_VERSION_INFO", &fixed, &[sfi])
}

fn build_rsrc() -> Vec<u8> {
    let mut r = vec![0u8; 0x60];
    put_u16le(&mut r, 12, 0);
    put_u16le(&mut r, 14, 1);
    put_u32le(&mut r, 16, 16);
    put_u32le(&mut r, 20, 0x8000_0018);
    put_u16le(&mut r, 0x18 + 12, 0);
    put_u16le(&mut r, 0x18 + 14, 1);
    put_u32le(&mut r, 0x18 + 16, 1);
    put_u32le(&mut r, 0x18 + 20, 0x8000_0030);
    put_u16le(&mut r, 0x30 + 12, 0);
    put_u16le(&mut r, 0x30 + 14, 1);
    put_u32le(&mut r, 0x30 + 16, 0x409);
    put_u32le(&mut r, 0x30 + 20, 0x48);
    let blob = build_vs_versioninfo();
    put_u32le(&mut r, 0x48, PE_RSRC_RVA + 0x60);
    put_u32le(&mut r, 0x4C, blob.len() as u32);
    r.extend_from_slice(&blob);
    r.resize(0x400, 0);
    r
}

/// 带 Rich 头、导入 / 导出 / 调试 / 版本资源目录的最小 PE32+ 控制台可执行文件。
///
/// 布局：DOS 头与 Rich 头（0x40）、PE 头（0x58）、节表（0x160）、`.text`（0x200，含 CLR 头与元数据）、
/// `.rdata`（0x600）、`.pdata`（0xE00）、`.rsrc`（0x1000，0x400 字节，仅 `version` 为真时存在）。
pub fn build_pe(opts: &PeOpts) -> Vec<u8> {
    let mut a = Arena {
        buf: vec![0; 64],
        base: PE_RDATA_RVA,
    };
    let name_k32 = a.alloc(b"KERNEL32.dll\0");
    let name_crt = a.alloc(b"MSVCRT.dll\0");
    let hn_exit = a.alloc(&[
        0, 0, b'E', b'x', b'i', b't', b'P', b'r', b'o', b'c', b'e', b's', b's', 0,
    ]);
    let hn_printf = a.alloc(&[0, 0, b'p', b'r', b'i', b'n', b't', b'f', 0]);
    let ilt_k32 = a.alloc_u64(&[hn_exit as u64, 0]);
    let ilt_crt = a.alloc_u64(&[hn_printf as u64, 0]);
    let iat_k32 = a.alloc_u64(&[hn_exit as u64, 0]);
    let iat_crt = a.alloc_u64(&[hn_printf as u64, 0]);
    put_u32le(&mut a.buf, 0, ilt_k32);
    put_u32le(&mut a.buf, 12, name_k32);
    put_u32le(&mut a.buf, 16, iat_k32);
    put_u32le(&mut a.buf, 20, ilt_crt);
    put_u32le(&mut a.buf, 32, name_crt);
    put_u32le(&mut a.buf, 36, iat_crt);

    let exp_dir = a.alloc(&[0; 40]);
    let exp_name = a.alloc(b"DEMO.DLL\0");
    let exp_sym = a.alloc(b"DemoExport\0");
    let exp_funcs = a.alloc_u32(&[0x1000]);
    let exp_names = a.alloc_u32(&[exp_sym]);
    let exp_ords = a.alloc_u32(&[0]);
    let o = (exp_dir - PE_RDATA_RVA) as usize;
    put_u32le(&mut a.buf, o + 12, exp_name);
    put_u32le(&mut a.buf, o + 20, 1);
    put_u32le(&mut a.buf, o + 24, 1);
    put_u32le(&mut a.buf, o + 28, exp_funcs);
    put_u32le(&mut a.buf, o + 32, exp_names);
    put_u32le(&mut a.buf, o + 36, exp_ords);

    let pdb = opts.pdb.then(|| {
        let dbg = a.alloc(&[0; 28]);
        let mut blob = Vec::new();
        blob.extend_from_slice(b"RSDS");
        blob.extend_from_slice(&[
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
            0xFF, 0x01,
        ]);
        blob.extend_from_slice(&u32le(1));
        blob.extend_from_slice(b"C:\\build\\demo.pdb\0");
        let data_rva = a.alloc(&blob);
        let o = (dbg - PE_RDATA_RVA) as usize;
        put_u32le(&mut a.buf, o + 12, 2);
        put_u32le(&mut a.buf, o + 16, blob.len() as u32);
        put_u32le(&mut a.buf, o + 20, data_rva);
        put_u32le(
            &mut a.buf,
            o + 24,
            (PE_RDATA_RAW + (data_rva - PE_RDATA_RVA) as usize) as u32,
        );
        (dbg, blob.len())
    });

    let n_secs = if opts.version { 4 } else { 3 };
    let mut d = vec![0u8; 0x200];
    put(&mut d, 0, b"MZ");
    put_u32le(&mut d, 0x3C, PE_OFF as u32);
    let key: u32 = 0x1F3C_5A7B;
    let dans = u32::from_le_bytes(*b"DanS");
    let rich = u32::from_le_bytes(*b"Rich");
    for (i, v) in [
        dans ^ key,
        (0x0104u32 << 16 | 0x7661) ^ key,
        5 ^ key,
        rich,
        key,
    ]
    .iter()
    .enumerate()
    {
        put_u32le(&mut d, 0x40 + i * 4, *v);
    }

    put(&mut d, PE_OFF, b"PE\0\0");
    put_u16le(&mut d, PE_OFF + 4, 0x8664);
    put_u16le(&mut d, PE_OFF + 6, n_secs as u16);
    put_u32le(&mut d, PE_OFF + 8, 0x6500_0000);
    put_u16le(&mut d, PE_OFF + 20, 240);
    put_u16le(&mut d, PE_OFF + 22, 0x0022);

    let opt = PE_OFF + 24;
    put_u16le(&mut d, opt, 0x20B);
    d[opt + 2] = 14;
    d[opt + 3] = 30;
    put_u32le(&mut d, opt + 4, 0x400);
    put_u32le(&mut d, opt + 8, 0xA00);
    put_u32le(&mut d, opt + 16, 0x1000);
    put_u32le(&mut d, opt + 20, 0x1000);
    put_u64le(&mut d, opt + 24, 0x1_4000_0000);
    put_u32le(&mut d, opt + 32, 0x1000);
    put_u32le(&mut d, opt + 36, 0x200);
    put(&mut d, opt + 40, &[6, 0, 0, 0, 0, 0, 6, 0, 0, 0]);
    put_u32le(&mut d, opt + 56, 0x5000);
    put_u32le(&mut d, opt + 60, 0x200);
    put_u16le(&mut d, opt + 68, 3);
    // DYNAMIC_BASE | HIGH_ENTROPY_VA | NX_COMPAT | GUARD_CF | TERMINAL_SERVER_AWARE
    put_u16le(&mut d, opt + 70, 0xC160);
    put_u64le(&mut d, opt + 72, 0x100000);
    put_u64le(&mut d, opt + 80, 0x1000);
    put_u64le(&mut d, opt + 88, 0x100000);
    put_u64le(&mut d, opt + 96, 0x1000);
    put_u32le(&mut d, opt + 108, 16);

    let mut dirs = [(0u32, 0u32); 16];
    dirs[0] = (exp_dir, 40);
    dirs[1] = (PE_RDATA_RVA, 60);
    if opts.version {
        dirs[2] = (PE_RSRC_RVA, 0x400);
    }
    if let Some((dbg, _)) = pdb {
        dirs[6] = (dbg, 28);
    }
    if opts.clr.is_some() {
        dirs[14] = (0x1000, 72);
    }
    for (i, (rva, size)) in dirs.iter().enumerate() {
        put_u32le(&mut d, opt + 112 + i * 8, *rva);
        put_u32le(&mut d, opt + 116 + i * 8, *size);
    }

    let mut secs: Vec<SecSpec> = vec![
        (
            b".text\0\0\0",
            0x1000,
            0x400,
            0x400,
            PE_TEXT_RAW as u32,
            0x6000_0020,
        ),
        (
            b".rdata\0\0",
            0x2000,
            0x800,
            0x800,
            PE_RDATA_RAW as u32,
            0x4000_0040,
        ),
        (b".pdata\0\0", 0x3000, 0x200, 0x200, 0xE00, 0x4000_0040),
    ];
    if opts.version {
        secs.push((
            b".rsrc\0\0\0",
            PE_RSRC_RVA,
            0x400,
            0x400,
            PE_RSRC_RAW as u32,
            0x4000_0040,
        ));
    }
    for (i, (name, va, vsize, rsize, raw, ch)) in secs.iter().enumerate() {
        let o = opt + 240 + i * 40;
        put(&mut d, o, *name);
        put_u32le(&mut d, o + 8, *vsize);
        put_u32le(&mut d, o + 12, *va);
        put_u32le(&mut d, o + 16, *rsize);
        put_u32le(&mut d, o + 20, *raw);
        put_u32le(&mut d, o + 36, *ch);
    }

    d.resize(if opts.version { 0x1400 } else { 0x1000 }, 0);
    if let Some(meta) = &opts.clr {
        let mut cli = vec![0u8; 72];
        put_u32le(&mut cli, 0, 72);
        put_u16le(&mut cli, 4, 2);
        put_u16le(&mut cli, 6, 5);
        put_u32le(&mut cli, 8, 0x1100);
        put_u32le(&mut cli, 12, meta.len() as u32);
        put_u32le(&mut cli, 16, 0x1);
        put(&mut d, PE_TEXT_RAW, &cli);
        put(&mut d, PE_TEXT_RAW + 0x100, meta);
    }
    put(&mut d, PE_RDATA_RAW, &a.buf);
    if opts.version {
        put(&mut d, PE_RSRC_RAW, &build_rsrc());
    }
    d
}

/// 仅 DOS 头、无 PE 签名的 MZ 文件。
pub fn build_dos_only() -> Vec<u8> {
    let mut d = vec![0u8; 64];
    put(&mut d, 0, b"MZ");
    d
}

// ───────────────────────── Mach-O ─────────────────────────

fn lc(cmd: u32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&u32le(cmd));
    v.extend_from_slice(&u32le(8 + body.len() as u32));
    v.extend_from_slice(body);
    v
}

fn dylib_lc(cmd: u32, name: &str) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&u32le(24));
    body.extend_from_slice(&u32le(2));
    body.extend_from_slice(&u32le(0x051F_0000));
    body.extend_from_slice(&u32le(0x051F_0000));
    body.extend_from_slice(name.as_bytes());
    body.push(0);
    pad_to(&mut body, 4);
    lc(cmd, &body)
}

pub const MACHO_ENTITLEMENTS_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>com.apple.security.network.client</key><true/><key>com.apple.developer.team-identifier</key><string>ABCDE12345</string></dict></plist>"#;

/// 带两条依赖、符号表、版本负载命令与代码签名（含 entitlements）的最小 Mach-O 64 位可执行文件。
pub fn build_macho64(uuid: u8) -> Vec<u8> {
    let mut cmd = Vec::new();
    let mut ncmds = 0u32;
    let mut seg = vec![0u8; 64];
    put(&mut seg, 0, b"__TEXT\0\0\0\0\0\0\0\0\0\0");
    put_u64le(&mut seg, 16, 0x1_0000_0000);
    put_u64le(&mut seg, 24, 0x4000);
    put_u64le(&mut seg, 40, 0x4000);
    put_u32le(&mut seg, 48, 5);
    put_u32le(&mut seg, 52, 5);
    put_u32le(&mut seg, 56, 1);
    for c in [
        lc(0x19, &seg),
        lc(0x1B, &[uuid; 16]),
        dylib_lc(0x0C, "/usr/lib/libSystem.B.dylib"),
        dylib_lc(0x8000_0018, "/usr/lib/libz.1.dylib"),
    ] {
        cmd.extend(c);
        ncmds += 1;
    }
    let mut rpath = vec![12, 0, 0, 0];
    rpath.extend_from_slice(b"@executable_path/../Frameworks\0");
    pad_to(&mut rpath, 4);
    for c in [
        lc(0x8000_001C, &rpath),
        lc(0x24, &[u32le(0x000A_0F07), u32le(0x000B_0000)].concat()),
        lc(0x8000_0028, &[u64le(0x1000), u64le(0)].concat()),
    ] {
        cmd.extend(c);
        ncmds += 1;
    }

    // 符号表之前还要放符号表（24 字节）与代码签名（16 字节）两条负载命令
    let symoff = (32 + cmd.len() + 24 + 16 + 7) / 8 * 8;
    let stroff = symoff + 3 * 16;
    let strtab: &[u8] = b"\0_printf\0_foo\0_hidden\0";
    cmd.extend(lc(
        0x2,
        &[
            u32le(symoff as u32),
            u32le(3),
            u32le(stroff as u32),
            u32le(strtab.len() as u32),
        ]
        .concat(),
    ));
    ncmds += 1;

    let ent_len = 8 + MACHO_ENTITLEMENTS_XML.len();
    let sb_len = 12 + 8 + ent_len;
    let mut sig = Vec::new();
    for v in [
        0xFADE_0CC0,
        sb_len as u32,
        1,
        5,
        20,
        0xFADE_7171,
        ent_len as u32,
    ] {
        sig.extend_from_slice(&u32be(v));
    }
    sig.extend_from_slice(MACHO_ENTITLEMENTS_XML);

    let dataoff = (stroff + strtab.len() + 15) / 16 * 16;
    cmd.extend(lc(
        0x1D,
        &[u32le(dataoff as u32), u32le(sig.len() as u32)].concat(),
    ));
    ncmds += 1;

    let mut d = Vec::new();
    d.extend_from_slice(&u32le(0xFEED_FACF));
    d.extend_from_slice(&u32le(0x0100_0007));
    d.extend_from_slice(&u32le(3));
    d.extend_from_slice(&u32le(2));
    d.extend_from_slice(&u32le(ncmds));
    d.extend_from_slice(&u32le(cmd.len() as u32));
    d.extend_from_slice(&u32le(0x0020_0085));
    d.extend_from_slice(&u32le(0));
    d.extend_from_slice(&cmd);
    d.resize(symoff, 0);
    for (name, typ, sect, value) in [
        (1u32, 0x01u8, 0u8, 0u64),
        (9, 0x0F, 1, 0x1000),
        (14, 0x0E, 1, 0x1100),
    ] {
        let mut n = Vec::new();
        n.extend_from_slice(&u32le(name));
        n.push(typ);
        n.push(sect);
        n.extend_from_slice(&u16le(0));
        n.extend_from_slice(&u64le(value));
        d.extend_from_slice(&n);
    }
    d.extend_from_slice(strtab);
    d.resize(dataoff, 0);
    d.extend_from_slice(&sig);
    d
}

/// 含 x86_64 与 arm64 两个切片的通用二进制（Mach-O fat）。
pub fn build_fat() -> Vec<u8> {
    let a = build_macho64(1);
    let b = build_macho64(2);
    let off_a = 0x100usize;
    let off_b = (off_a + a.len() + 0xFF) / 0x100 * 0x100;
    let mut d = Vec::new();
    d.extend_from_slice(&u32be(0xCAFE_BABE));
    d.extend_from_slice(&u32be(2));
    for (cpu, off, sz) in [
        (0x0100_0007u32, off_a, a.len()),
        (0x0100_000Cu32, off_b, b.len()),
    ] {
        d.extend_from_slice(&u32be(cpu));
        d.extend_from_slice(&u32be(3));
        d.extend_from_slice(&u32be(off as u32));
        d.extend_from_slice(&u32be(sz as u32));
        d.extend_from_slice(&u32be(8));
    }
    d.resize(off_a, 0);
    d.extend_from_slice(&a);
    d.resize(off_b, 0);
    d.extend_from_slice(&b);
    d
}

/// 仅 28 字节头、无负载命令的 Mach-O 32 位大端文件。
pub fn build_macho32_be_header() -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(&[0xFE, 0xED, 0xFA, 0xCE]);
    d.extend_from_slice(&u32be(18));
    d.extend_from_slice(&u32be(0));
    d.extend_from_slice(&u32be(7));
    d.extend_from_slice(&u32be(0));
    d.extend_from_slice(&u32be(0));
    d.extend_from_slice(&u32be(0));
    d
}

// ───────────────────────── WASM ─────────────────────────

fn uleb(mut v: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
    out
}

fn wstr(s: &str) -> Vec<u8> {
    let mut v = uleb(s.len() as u32);
    v.extend_from_slice(s.as_bytes());
    v
}

fn section(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![id];
    v.extend(uleb(payload.len() as u32));
    v.extend_from_slice(payload);
    v
}

pub fn build_wasm() -> Vec<u8> {
    let mut w = b"\0asm\x01\0\0\0".to_vec();
    w.extend(section(1, &[0x01, 0x60, 0x00, 0x00]));
    let mut imp = uleb(2);
    imp.extend(wstr("env"));
    imp.extend(wstr("memory"));
    imp.extend([2, 0]);
    imp.extend(uleb(1));
    imp.extend(wstr("wasi_snapshot_preview1"));
    imp.extend(wstr("fd_write"));
    imp.extend([0]);
    imp.extend(uleb(0));
    w.extend(section(2, &imp));
    w.extend(section(3, &[0x01, 0x00]));
    let mut exp = uleb(1);
    exp.extend(wstr("run"));
    exp.extend([0]);
    exp.extend(uleb(1));
    w.extend(section(7, &exp));
    w.extend(section(0, &wstr("name")));
    let mut prod = wstr("producers");
    prod.extend(uleb(2));
    for (group, name) in [("language", "Rust"), ("processed-by", "rustc")] {
        prod.extend(wstr(group));
        prod.extend(uleb(1));
        prod.extend(wstr(name));
        prod.extend(wstr("1.75.0"));
    }
    w.extend(section(0, &prod));
    w
}

// ───────────────────────── ZIP ─────────────────────────

pub struct ZipSpec {
    pub name: String,
    pub data: Vec<u8>,
    pub deflate: bool,
    pub encrypted: bool,
    pub is_dir: bool,
    /// 写入外部属性的 Unix 权限位；`0o120777` 表示符号链接。
    pub mode: u32,
}

pub fn zip_spec(name: &str, data: &[u8]) -> ZipSpec {
    ZipSpec {
        name: name.to_string(),
        data: data.to_vec(),
        deflate: false,
        encrypted: false,
        is_dir: false,
        mode: 0o100644,
    }
}

pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::fast());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn build_zip(specs: &[ZipSpec]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for s in specs {
        let flags = if s.encrypted { 1u16 } else { 0 };
        let (method, stored) = if s.deflate {
            (8, deflate(&s.data))
        } else {
            (0, s.data.clone())
        };
        let crc = crc32(&s.data);
        let local_off = out.len() as u32;
        let name = s.name.as_bytes();
        let mut h = Vec::new();
        h.extend_from_slice(&u32le(0x0403_4B50));
        h.extend_from_slice(&u16le(20));
        h.extend_from_slice(&u16le(flags));
        h.extend_from_slice(&u16le(method));
        h.extend_from_slice(&u16le(0));
        h.extend_from_slice(&u16le(0x21));
        h.extend_from_slice(&u32le(crc));
        h.extend_from_slice(&u32le(stored.len() as u32));
        h.extend_from_slice(&u32le(s.data.len() as u32));
        h.extend_from_slice(&u16le(name.len() as u16));
        h.extend_from_slice(&u16le(0));
        out.extend_from_slice(&h);
        out.extend_from_slice(name);
        out.extend_from_slice(&stored);

        let mut attrs = s.mode << 16;
        if s.is_dir {
            attrs |= 0x10;
        }
        let mut c = Vec::new();
        c.extend_from_slice(&u32le(0x0201_4B50));
        c.extend_from_slice(&u16le(0x031E));
        c.extend_from_slice(&u16le(20));
        c.extend_from_slice(&u16le(flags));
        c.extend_from_slice(&u16le(method));
        c.extend_from_slice(&u16le(0));
        c.extend_from_slice(&u16le(0x21));
        c.extend_from_slice(&u32le(crc));
        c.extend_from_slice(&u32le(stored.len() as u32));
        c.extend_from_slice(&u32le(s.data.len() as u32));
        c.extend_from_slice(&u16le(name.len() as u16));
        c.extend_from_slice(&u16le(0));
        c.extend_from_slice(&u16le(0));
        c.extend_from_slice(&u16le(0));
        c.extend_from_slice(&u16le(0));
        c.extend_from_slice(&u32le(attrs));
        c.extend_from_slice(&u32le(local_off));
        c.extend_from_slice(name);
        central.extend_from_slice(&c);
    }
    let cd_off = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&u32le(0x0605_4B50));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u16le(specs.len() as u16));
    out.extend_from_slice(&u16le(specs.len() as u16));
    out.extend_from_slice(&u32le(central.len() as u32));
    out.extend_from_slice(&u32le(cd_off));
    out.extend_from_slice(&u16le(0));
    out
}

// ───────────────────────── ASAR ─────────────────────────

/// 返回 (asar 文件, JSON 头长度)。数据区从 `8 + header_len` 开始。
pub fn build_asar() -> (Vec<u8>, u32) {
    let pkg: &[u8] = br#"{"name":"demo-app","version":"1.2.3","main":"main.js"}"#;
    let main: &[u8] = br#"fetch("/api/v1/users").then(() => console.log("https://api.example.com/v2/items"));//# sourceMappingURL=main.js.map"#;
    let secret: &[u8] = b"const AWS = \"AKIAIOSFODNN7EXAMPLE\";\n";
    let mut data = Vec::new();
    let mut offs = Vec::new();
    for part in [pkg, main, secret] {
        offs.push(data.len());
        data.extend_from_slice(part);
    }
    let header = format!(
        r#"{{"files":{{"package.json":{{"size":{},"offset":"0"}},"main.js":{{"size":{},"offset":"{}"}},"node_modules":{{"files":{{"dep":{{"size":{},"offset":"{}"}}}}}}}}}}"#,
        pkg.len(),
        main.len(),
        offs[1],
        secret.len(),
        offs[2]
    );
    let json = header.as_bytes();
    let header_size = (4 + json.len() + 3) / 4 * 4;
    let mut out = Vec::new();
    out.extend_from_slice(&u32le(4));
    out.extend_from_slice(&u32le(header_size as u32));
    out.extend_from_slice(&u32le(json.len() as u32));
    out.extend_from_slice(json);
    out.resize(8 + header_size, 0);
    out.extend_from_slice(&data);
    (out, header_size as u32)
}

// ───────────────────────── 二进制 AndroidManifest ─────────────────────────

pub enum AttrVal {
    Str(&'static str),
    Int(u32),
    Bool(bool),
}

pub struct XmlAttr {
    pub name: &'static str,
    pub value: AttrVal,
}

pub struct XmlElem {
    pub name: &'static str,
    pub attrs: Vec<XmlAttr>,
    pub children: Vec<XmlElem>,
}

pub fn el(name: &'static str, attrs: Vec<XmlAttr>, children: Vec<XmlElem>) -> XmlElem {
    XmlElem {
        name,
        attrs,
        children,
    }
}

pub const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

pub fn manifest_doc() -> XmlElem {
    let a = |name: &'static str, v: &'static str| XmlAttr {
        name,
        value: AttrVal::Str(v),
    };
    el(
        "manifest",
        vec![
            a("package", "com.example.app"),
            XmlAttr {
                name: "versionCode",
                value: AttrVal::Int(123),
            },
            a("versionName", "1.2.3"),
        ],
        vec![
            el(
                "uses-sdk",
                vec![
                    XmlAttr {
                        name: "minSdkVersion",
                        value: AttrVal::Int(21),
                    },
                    XmlAttr {
                        name: "targetSdkVersion",
                        value: AttrVal::Int(34),
                    },
                ],
                vec![],
            ),
            el(
                "uses-permission",
                vec![a("name", "android.permission.INTERNET")],
                vec![],
            ),
            el(
                "uses-permission",
                vec![a("name", "android.permission.CAMERA")],
                vec![],
            ),
            el(
                "application",
                vec![
                    XmlAttr {
                        name: "debuggable",
                        value: AttrVal::Bool(true),
                    },
                    a("label", "@string/app_name"),
                ],
                vec![el(
                    "activity",
                    vec![
                        a("name", "com.example.MainActivity"),
                        XmlAttr {
                            name: "exported",
                            value: AttrVal::Bool(false),
                        },
                    ],
                    vec![el(
                        "intent-filter",
                        vec![],
                        vec![
                            el(
                                "action",
                                vec![a("name", "android.intent.action.VIEW")],
                                vec![],
                            ),
                            el(
                                "data",
                                vec![a("scheme", "myapp"), a("host", "open")],
                                vec![],
                            ),
                        ],
                    )],
                )],
            ),
        ],
    )
}

fn collect_strings(e: &XmlElem, pool: &mut Vec<&'static str>) {
    fn push(pool: &mut Vec<&'static str>, s: &'static str) {
        if !pool.contains(&s) {
            pool.push(s);
        }
    }
    push(pool, e.name);
    for a in &e.attrs {
        push(pool, a.name);
        if let AttrVal::Str(v) = a.value {
            push(pool, v);
        }
    }
    for c in &e.children {
        collect_strings(c, pool);
    }
}

/// 构造二进制 AndroidManifest.xml（ResXML）；`utf8` 选择字符串池编码。
pub fn build_axml(utf8: bool) -> Vec<u8> {
    let doc = manifest_doc();
    let mut pool: Vec<&'static str> = vec!["android", ANDROID_NS];
    collect_strings(&doc, &mut pool);
    let idx = |s: &'static str| pool.iter().position(|p| *p == s).unwrap() as u32;

    let mut data = Vec::new();
    let mut offsets = Vec::new();
    for s in &pool {
        offsets.push(data.len() as u32);
        let units = s.chars().count();
        if utf8 {
            data.push(units as u8);
            data.push(s.len() as u8);
            data.extend_from_slice(s.as_bytes());
            data.push(0);
        } else {
            data.extend_from_slice(&u16le(units as u16));
            for u in s.encode_utf16() {
                data.extend_from_slice(&u16le(u));
            }
            data.extend_from_slice(&u16le(0));
        }
    }
    let mut sp = vec![0u8; 28];
    put_u16le(&mut sp, 0, 0x0001);
    put_u16le(&mut sp, 2, 28);
    put_u32le(&mut sp, 8, pool.len() as u32);
    put_u32le(&mut sp, 16, if utf8 { 0x100 } else { 0 });
    put_u32le(&mut sp, 20, 28 + 4 * pool.len() as u32);
    for o in &offsets {
        sp.extend_from_slice(&u32le(*o));
    }
    sp.extend_from_slice(&data);
    pad_to(&mut sp, 4);
    let sp_len = sp.len() as u32;
    put_u32le(&mut sp, 4, sp_len);

    let mut out = Vec::new();
    out.extend_from_slice(&[0x03, 0x00, 8, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&sp);
    out.extend_from_slice(&[0x80, 0x01, 8, 0, 8, 0, 0, 0]);
    out.extend_from_slice(&cat(&[
        &u16le(0x0100),
        &u16le(16),
        &u32le(24),
        &u32le(0xFFFF_FFFF),
        &u32le(0xFFFF_FFFF),
        &u32le(idx("android")),
        &u32le(idx(ANDROID_NS)),
    ]));

    fn write_elem(e: &XmlElem, out: &mut Vec<u8>, idx: &dyn Fn(&'static str) -> u32) {
        let mut attrs = Vec::new();
        for a in &e.attrs {
            let (raw, typ, val) = match a.value {
                AttrVal::Str(v) => (idx(v), 0x03, idx(v)),
                AttrVal::Int(v) => (0xFFFF_FFFF, 0x10, v),
                AttrVal::Bool(v) => (0xFFFF_FFFF, 0x12, if v { 0xFFFF_FFFF } else { 0 }),
            };
            // 与真实清单一致：framework 属性带 android 命名空间，其余不带。
            let plain = matches!(a.name, "package" | "versionCode" | "versionName" | "label");
            let ns = if plain { 0xFFFF_FFFF } else { idx(ANDROID_NS) };
            attrs.push((ns, idx(a.name), raw, typ, val));
        }
        let mut s = vec![0u8; 36 + attrs.len() * 20];
        put_u16le(&mut s, 0, 0x0102);
        put_u16le(&mut s, 2, 16);
        let s_len = s.len() as u32;
        put_u32le(&mut s, 4, s_len);
        put_u32le(&mut s, 8, 0xFFFF_FFFF);
        put_u32le(&mut s, 12, 0xFFFF_FFFF);
        put_u32le(&mut s, 16, 0xFFFF_FFFF);
        put_u32le(&mut s, 20, idx(e.name));
        put_u16le(&mut s, 24, 20);
        put_u16le(&mut s, 26, 20);
        put_u16le(&mut s, 28, attrs.len() as u16);
        for (i, (ns, name, raw, typ, val)) in attrs.iter().enumerate() {
            let o = 36 + i * 20;
            put_u32le(&mut s, o, *ns);
            put_u32le(&mut s, o + 4, *name);
            put_u32le(&mut s, o + 8, *raw);
            put_u16le(&mut s, o + 12, 8);
            s[o + 15] = *typ;
            put_u32le(&mut s, o + 16, *val);
        }
        out.extend_from_slice(&s);
        for c in &e.children {
            write_elem(c, out, idx);
        }
        out.extend_from_slice(&cat(&[
            &u16le(0x0103),
            &u16le(16),
            &u32le(24),
            &u32le(0xFFFF_FFFF),
            &u32le(0xFFFF_FFFF),
            &u32le(0xFFFF_FFFF),
            &u32le(idx(e.name)),
        ]));
    }
    write_elem(&doc, &mut out, &idx);
    out.extend_from_slice(&cat(&[
        &u16le(0x0101),
        &u16le(16),
        &u32le(24),
        &u32le(0xFFFF_FFFF),
        &u32le(0xFFFF_FFFF),
        &u32le(idx("android")),
        &u32le(idx(ANDROID_NS)),
    ]));
    let out_len = out.len() as u32;
    put_u32le(&mut out, 4, out_len);
    out
}

// ───────────────────────── bplist ─────────────────────────

/// 二进制 plist：bundle 标识、版本、URL scheme、权限用途说明与数值版本。
pub fn build_bplist() -> Vec<u8> {
    // 长度小于 15 时直接放在标记低 4 位，否则用 0x_F 标记后跟一个整数值
    let count_prefix = |marker: u8, n: usize| -> Vec<u8> {
        if n < 15 {
            vec![marker | n as u8]
        } else if n <= 0xFF {
            vec![marker | 0x0F, 0x10, n as u8]
        } else {
            vec![marker | 0x0F, 0x11, (n >> 8) as u8, n as u8]
        }
    };
    let ascii = |v: &str| {
        let mut o = count_prefix(0x50, v.len());
        o.extend_from_slice(v.as_bytes());
        o
    };
    let utf16 = |v: &str| -> Vec<u8> {
        let mut o = count_prefix(0x60, v.chars().count());
        for u in v.encode_utf16() {
            o.extend_from_slice(&u16be(u));
        }
        o
    };
    let mut objs: Vec<Vec<u8>> = vec![
        {
            let mut o = vec![0xD5];
            o.extend_from_slice(&[1, 3, 5, 11, 13, 2, 4, 6, 12, 14]);
            o
        },
        ascii("CFBundleIdentifier"),
        ascii("com.example.app"),
        ascii("CFBundleShortVersionString"),
        ascii("1.2.3"),
        ascii("CFBundleURLTypes"),
        vec![0xA1, 7],
        {
            let mut o = vec![0xD1];
            o.extend_from_slice(&[8, 9]);
            o
        },
        ascii("CFBundleURLSchemes"),
        vec![0xA1, 10],
        ascii("myapp"),
        ascii("NSCameraUsageDescription"),
        utf16("需要相机"),
        ascii("CFBundleNumericVersion"),
        vec![0x10, 123],
    ];
    let mut offsets = Vec::new();
    let mut body = Vec::new();
    for o in &mut objs {
        offsets.push(8 + body.len() as u64);
        body.extend_from_slice(o);
    }
    let table_off = 8 + body.len() as u64;
    let mut out = b"bplist00".to_vec();
    out.extend_from_slice(&body);
    for o in &offsets {
        out.extend_from_slice(&u64be(*o));
    }
    out.extend_from_slice(&[0; 6]);
    out.push(8);
    out.push(1);
    out.extend_from_slice(&u64be(objs.len() as u64));
    out.extend_from_slice(&u64be(0));
    out.extend_from_slice(&u64be(table_off));
    out
}

// ───────────────────────── .NET 元数据 ─────────────────────────

/// 含 Module / TypeRef / MemberRef / CustomAttribute / Assembly / AssemblyRef 表的最小元数据根。
pub fn build_dotnet_metadata() -> Vec<u8> {
    let mut strings = StrTab::new();
    let n_module = strings.add("Demo.dll");
    let n_mscorlib = strings.add("mscorlib");
    let n_asm = strings.add("Demo");
    let n_tfa = strings.add("TargetFrameworkAttribute");
    let n_ctor = strings.add(".ctor");

    let mut blob = vec![0u8];
    let token_off = blob.len() as u16;
    // 公钥令牌在元数据中按字节逆序存放（mscorlib: b77a5c561934e089）。
    blob.extend_from_slice(&[8, 0x89, 0xE0, 0x34, 0x19, 0x56, 0x5C, 0x7A, 0xB7]);
    let tf: &[u8] = b".NETCoreApp,Version=v8.0";
    let tf_val_off = blob.len() as u16;
    blob.extend_from_slice(&[(2 + 1 + tf.len()) as u8, 1, 0]);
    blob.push(tf.len() as u8);
    blob.extend_from_slice(tf);

    let valid: u64 =
        (1 << 0x00) | (1 << 0x01) | (1 << 0x0A) | (1 << 0x0C) | (1 << 0x20) | (1 << 0x23);
    let mut t = Vec::new();
    t.extend_from_slice(&u32le(0));
    t.extend_from_slice(&[2, 0, 0, 1]);
    t.extend_from_slice(&valid.to_le_bytes());
    t.extend_from_slice(&u64le(0));
    for _ in 0..6 {
        t.extend_from_slice(&u32le(1));
    }
    // Module
    t.extend_from_slice(&u16le(0));
    t.extend_from_slice(&u16le(n_module as u16));
    t.extend_from_slice(&u16le(1));
    t.extend_from_slice(&u16le(0));
    t.extend_from_slice(&u16le(0));
    // TypeRef（ResolutionScope 2 位标签：2 = AssemblyRef；编码索引 = 行号 << 位宽 | 标签）
    t.extend_from_slice(&u16le((1 << 2) | 2));
    t.extend_from_slice(&u16le(n_tfa as u16));
    t.extend_from_slice(&u16le(0));
    // MemberRef（Class 3 位标签：1 = TypeRef）
    t.extend_from_slice(&u16le((1 << 3) | 1));
    t.extend_from_slice(&u16le(n_ctor as u16));
    t.extend_from_slice(&u16le(0));
    // CustomAttribute（Parent 5 位标签：14 = Assembly；Type 3 位标签：3 = MemberRef）
    t.extend_from_slice(&u16le((1 << 5) | 14));
    t.extend_from_slice(&u16le((1 << 3) | 3));
    t.extend_from_slice(&u16le(tf_val_off));
    // Assembly
    t.extend_from_slice(&u32le(0x8004));
    t.extend_from_slice(&[1, 0, 2, 0, 3, 0, 4, 0]);
    t.extend_from_slice(&u32le(0));
    // 公钥列：未设完整公钥标志时即 8 字节令牌
    t.extend_from_slice(&u16le(token_off));
    t.extend_from_slice(&u16le(n_asm as u16));
    t.extend_from_slice(&u16le(0));
    // AssemblyRef
    t.extend_from_slice(&[4, 0, 0, 0, 0, 0, 0, 0]);
    t.extend_from_slice(&u32le(0));
    t.extend_from_slice(&u16le(token_off));
    t.extend_from_slice(&u16le(n_mscorlib as u16));
    t.extend_from_slice(&u16le(0));
    t.extend_from_slice(&u16le(0));
    pad_to(&mut t, 4);

    let ver = b"v4.0.30319";
    let mut m = Vec::new();
    m.extend_from_slice(b"BSJB");
    m.extend_from_slice(&u16le(1));
    m.extend_from_slice(&u16le(1));
    m.extend_from_slice(&u32le(0));
    m.extend_from_slice(&u32le(ver.len() as u32));
    m.extend_from_slice(ver);
    m.extend_from_slice(&u16le(0));
    m.extend_from_slice(&u16le(4));

    let streams: [(&[u8], &[u8]); 4] = [
        (b"#~\0\0", &t),
        (b"#Strings\0\0\0\0", &strings.buf),
        (b"#GUID\0\0\0", &[0u8; 16]),
        (b"#Blob\0\0\0", &blob),
    ];
    let header_bytes: usize = streams.iter().map(|(n, _)| 8 + n.len()).sum();
    let mut data_off = m.len() + header_bytes;
    let mut placed = Vec::new();
    for (name, data) in streams {
        let off = data_off as u32;
        m.extend_from_slice(&u32le(off));
        m.extend_from_slice(&u32le(data.len() as u32));
        m.extend_from_slice(name);
        placed.push(data.to_vec());
        data_off = (data_off + data.len() + 3) / 4 * 4;
    }
    for data in placed {
        m.extend_from_slice(&data);
        pad_to(&mut m, 4);
    }
    m
}

// ───────────────────────── HAR ─────────────────────────

pub fn har_json() -> &'static str {
    r#"{"log":{"version":"1.2","entries":[
      {"startedDateTime":"2026-12-19T10:00:00Z","request":{"method":"GET","url":"https://api.example.com/v1/users/42?page=2","headers":[{"name":"Authorization","value":"Bearer abc"},{"name":"Accept","value":"*/*"}]},"response":{"status":200,"content":{"mimeType":"application/json","size":512}}},
      {"startedDateTime":"2026-12-19T10:00:01Z","request":{"method":"POST","url":"https://api.example.com/v1/users","headers":[{"name":"Authorization","value":"Bearer abc"}],"postData":{"mimeType":"application/json","text":"{}"}},"response":{"status":201,"content":{"mimeType":"application/json","size":120}}},
      {"startedDateTime":"2026-12-19T10:00:02Z","request":{"method":"GET","url":"https://cdn.example.net/app.js","headers":[]},"response":{"status":200,"content":{"mimeType":"text/javascript","size":4096}}}
    ]}}"#
}
