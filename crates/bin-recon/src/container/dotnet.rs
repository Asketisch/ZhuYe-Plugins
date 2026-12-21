//! .NET 元数据解析：CLI 头、元数据根流布局与 #~ 表（Module / TypeRef / MemberRef / CustomAttribute / Assembly / AssemblyRef）。
//!
//! 一切按不可信输入处理：流偏移、堆索引与表行越界即报错，任何位置都不 panic。

use serde::Serialize;

use crate::reader::{Bytes, Reader};

/// 程序集引用。
#[derive(Debug, Clone, Serialize)]
pub struct DotnetRef {
    pub name: String,
    pub version: String,
}

/// .NET 程序集信息。
#[derive(Debug, Clone, Serialize)]
pub struct DotnetInfo {
    pub runtime_version: String,
    pub module: Option<String>,
    pub assembly_name: Option<String>,
    pub assembly_version: Option<String>,
    pub culture: Option<String>,
    pub public_key_token: Option<String>,
    pub strong_name_signed: bool,
    pub entry_point_token: Option<String>,
    pub target_framework: Option<String>,
    pub references: Vec<DotnetRef>,
    pub type_count: usize,
    pub method_count: usize,
    pub resources: Vec<String>,
    pub streams: Vec<String>,
    pub warnings: Vec<String>,
}

const N_TABLES: usize = 0x2D;
const T_MODULE: usize = 0x00;
const T_TYPEREF: usize = 0x01;
const T_TYPEDEF: usize = 0x02;
const T_METHODDEF: usize = 0x06;
const T_MEMBERREF: usize = 0x0A;
const T_CUSTOMATTR: usize = 0x0C;
const T_ASSEMBLY: usize = 0x20;
const T_ASSEMBLYREF: usize = 0x23;
const T_MANIFESTRES: usize = 0x28;

const TYPEDEF_OR_REF: &[usize] = &[0x02, 0x01, 0x1B];
const METHODDEF_OR_REF: &[usize] = &[0x06, 0x0A];
const IMPLEMENTATION: &[usize] = &[0x26, 0x23, 0x27];
const HAS_CUSTOM_ATTR: &[usize] = &[
    0x06, 0x04, 0x01, 0x02, 0x08, 0x09, 0x0A, 0x00, 0x0E, 0x14, 0x11, 0x1A, 0x1B, 0x20, 0x23, 0x26,
    0x27, 0x28, 0x2A, 0x2B, 0x2C,
];

const FLAG_STRONG_NAME_SIGNED: u32 = 0x8;
/// HasCustomAttribute 里指向 Assembly 的标签。
const TAG_ASSEMBLY: u32 = 14;

/// 行内游标：按堆宽度与索引宽度读取列。
struct Cur<'a> {
    b: Bytes<'a>,
    pos: usize,
}

impl Cur<'_> {
    fn u16(&mut self) -> Result<u16, String> {
        let v = self.b.u16(self.pos)?;
        self.pos += 2;
        Ok(v)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let v = self.b.u32(self.pos)?;
        self.pos += 4;
        Ok(v)
    }

    fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    /// 定宽无符号整数（2 或 4 字节）。
    fn sized(&mut self, width: usize) -> Result<u32, String> {
        if width == 4 {
            self.u32()
        } else {
            Ok(u32::from(self.u16()?))
        }
    }

    /// 编码索引：低位是标签，其余是 1 起的行号。
    fn coded(&mut self, width: usize, bits: u32) -> Result<(u32, u32), String> {
        let v = self.sized(width)?;
        Ok((v & ((1 << bits) - 1), v >> bits))
    }
}

/// 堆位置（相对元数据根）。
type Heap = Option<(u64, u64)>;

fn hex_lower(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 堆的压缩长度前缀：1 / 2 / 4 字节。
fn compressed_len(b: &[u8]) -> Result<(usize, usize), String> {
    match b.first() {
        Some(&x) if x & 0x80 == 0 => Ok((usize::from(x), 1)),
        Some(&x) if x & 0xC0 == 0x80 => {
            let (len, used) = (
                (usize::from(x) & 0x3F) << 8,
                usize::from(*b.get(1).ok_or("压缩长度被截断")?),
            );
            Ok((len | used, 2))
        }
        Some(&x) if x & 0xE0 == 0xC0 => {
            let (b1, b2, b3) = (
                *b.get(1).ok_or("压缩长度被截断")?,
                *b.get(2).ok_or("压缩长度被截断")?,
                *b.get(3).ok_or("压缩长度被截断")?,
            );
            Ok((
                ((usize::from(x) & 0x1F) << 24)
                    | (usize::from(b1) << 16)
                    | (usize::from(b2) << 8)
                    | usize::from(b3),
                4,
            ))
        }
        _ => Err("无效的压缩长度前缀".into()),
    }
}

fn str_heap(r: &Reader, meta_off: u64, heap: Heap, idx: u32) -> Result<String, String> {
    let Some((off, size)) = heap else {
        return Ok(String::new());
    };
    if u64::from(idx) >= size {
        return Err(format!("#Strings 索引 {idx} 越界"));
    }
    let data = r.read_up_to(meta_off + off + u64::from(idx), 1024)?;
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    Ok(String::from_utf8_lossy(&data[..end]).into_owned())
}

fn blob(r: &Reader, meta_off: u64, heap: Heap, idx: u32) -> Result<Vec<u8>, String> {
    let (off, size) = heap.ok_or("缺少 #Blob 堆")?;
    let start = u64::from(idx);
    if start >= size {
        return Err(format!("#Blob 索引 {idx} 越界"));
    }
    let head = r.read_up_to(meta_off + off + start, 4)?;
    let (len, used) = compressed_len(&head)?;
    if start + (used + len) as u64 > size {
        return Err("#Blob 条目越界".into());
    }
    r.read_exact(meta_off + off + start + used as u64, len)
}

/// 流名：NUL 结尾的 ASCII，连同 NUL 补 0 到 4 字节边界。返回 `(名称, 占用字节数)`。
fn stream_name(b: Bytes, end: usize) -> Result<(String, usize), String> {
    let mut p = 0usize;
    while p < end && b.u8(p)? != 0 {
        p += 1;
    }
    if p >= end {
        return Err("流名未以 NUL 结束".into());
    }
    let name = String::from_utf8_lossy(b.slice(0, p)?).into_owned();
    Ok((name, (p + 1).div_ceil(4) * 4))
}

/// #~ 表流：行数、行大小与各表起始偏移。
struct Tables<'a> {
    b: Bytes<'a>,
    rows: [u32; N_TABLES],
    sizes: [usize; N_TABLES],
    offs: [usize; N_TABLES],
    heap_sizes: u8,
}

impl<'a> Tables<'a> {
    fn idx(&self, table: usize) -> usize {
        if self.rows[table] < 0x10000 { 2 } else { 4 }
    }

    fn coded(&self, group: &[usize], bits: u32) -> usize {
        let max = group
            .iter()
            .filter(|t| **t < N_TABLES)
            .map(|t| self.rows[*t])
            .max()
            .unwrap_or(0);
        if max < 1u32 << (16 - bits) { 2 } else { 4 }
    }

    /// 按 ECMA-335 的列定义计算一张表每行的字节数。
    fn row_size(&self, t: usize) -> Result<usize, String> {
        let (s, g, b) = (self.heap(1), self.heap(2), self.heap(4));
        let i = |t: usize| self.idx(t);
        let c = |group: &[usize], bits: u32| self.coded(group, bits);
        Ok(match t {
            0x00 => 2 + s + 3 * g,
            0x01 => c(&[0x00, 0x1A, 0x23, 0x01], 2) + 2 * s,
            0x02 => 4 + 2 * s + c(TYPEDEF_OR_REF, 2) + i(0x04) + i(0x06),
            0x03 => i(0x04),
            0x04 => 2 + s + b,
            0x05 => i(0x06),
            0x06 => 8 + s + b + i(0x08),
            0x07 => i(0x08),
            0x08 => 4 + s,
            0x09 => i(0x02) + c(TYPEDEF_OR_REF, 2),
            0x0A => c(&[0x02, 0x01, 0x1A, 0x06, 0x1B], 3) + s + b,
            0x0B => 2 + c(&[0x04, 0x08, 0x17], 2) + b,
            0x0C => c(HAS_CUSTOM_ATTR, 5) + c(METHODDEF_OR_REF, 3) + b,
            0x0D => c(&[0x04, 0x08], 1) + b,
            0x0E => 2 + c(&[0x02, 0x06, 0x20], 2) + b,
            0x0F => 6 + i(0x02),
            0x10 => 4 + i(0x04),
            0x11 => b,
            0x12 | 0x15 => 2 * i(0x02),
            0x13 => i(0x14),
            0x14 => 2 + s + c(TYPEDEF_OR_REF, 2),
            0x16 => i(0x17),
            0x17 => 2 + s + b,
            0x18 => 2 + i(0x06) + c(&[0x14, 0x17], 1),
            0x19 => i(0x02) + 2 * c(METHODDEF_OR_REF, 1),
            0x1A => s,
            0x1B => b,
            0x1C => 2 + c(&[0x04, 0x06], 1) + s + i(0x1A),
            0x1D => 4 + i(0x04),
            0x1E | 0x1F => 4,
            0x20 => 16 + b + 2 * s,
            0x21 => 4,
            0x22 => 12,
            0x23 => 12 + 2 * b + 2 * s,
            0x24 | 0x25 => 12 + i(0x23),
            0x26 => 4 + s + b,
            0x27 => 8 + 2 * s + c(IMPLEMENTATION, 2),
            0x28 => 8 + s + c(IMPLEMENTATION, 2),
            0x29 => 2 * i(0x02),
            0x2A => 4 + c(&[0x02, 0x06], 1) + s,
            0x2B => c(METHODDEF_OR_REF, 1) + b,
            0x2C => i(0x2A) + c(TYPEDEF_OR_REF, 2),
            _ => return Err(format!("未知的元数据表 0x{t:02x}，无法确定行大小")),
        })
    }

    /// 堆索引宽度：bit0 → #Strings，bit1 → #GUID，bit2 → #Blob。
    fn heap(&self, bit: u8) -> usize {
        if self.heap_sizes & bit != 0 { 4 } else { 2 }
    }

    fn row<'t>(&'t self, t: usize, i: u32) -> Result<Cur<'a>, String> {
        let at = self.offs[t] + i as usize * self.sizes[t];
        let row = self.b.slice(at, self.sizes[t])?;
        Ok(Cur {
            b: Bytes::with_endian(row, self.b.is_le()),
            pos: 0,
        })
    }
}

fn parse_tables<'a>(b: Bytes<'a>) -> Result<Tables<'a>, String> {
    if b.len() < 24 {
        return Err("#~ 流头不足 24 字节".into());
    }
    let valid = b.u64(8)?;
    let mut rows = [0u32; N_TABLES];
    let mut p = 24usize;
    if valid >> N_TABLES != 0 {
        return Err(format!(
            "未知的元数据表 0x{:02x}",
            valid.trailing_zeros() as usize
        ));
    }
    for (t, slot) in rows.iter_mut().enumerate() {
        if valid & (1u64 << t) != 0 {
            *slot = b.u32(p)?;
            p += 4;
        }
    }
    let mut t = Tables {
        b,
        rows,
        sizes: [0; N_TABLES],
        offs: [0; N_TABLES],
        heap_sizes: b.u8(6)?,
    };
    for id in 0..N_TABLES {
        if t.rows[id] == 0 {
            continue;
        }
        t.offs[id] = p;
        t.sizes[id] = t.row_size(id)?;
        p += t.rows[id] as usize * t.sizes[id];
    }
    if p > b.len() {
        return Err(format!("#~ 表数据越界: 需要 {p} 字节，实际 {}", b.len()));
    }
    Ok(t)
}

fn version_of(major: u16, minor: u16, build: u16, rev: u16) -> String {
    format!("{major}.{minor}.{build}.{rev}")
}

/// 解析 CLI 头指向的元数据根；`rva_to_off` 把 RVA 换算为文件偏移。
pub fn parse(
    r: &Reader,
    cli_rva: u32,
    rva_to_off: &dyn Fn(u32) -> Option<u64>,
) -> Result<DotnetInfo, String> {
    let cli_off =
        rva_to_off(cli_rva).ok_or_else(|| format!("CLI 头 RVA 0x{cli_rva:x} 不在任何节内"))?;
    let cli_bytes = r.read_exact(cli_off, 72)?;
    let cli = Bytes::le(&cli_bytes);
    let meta_rva = cli.u32(8)?;
    let (flags, token) = (cli.u32(16)?, cli.u32(20)?);
    let meta_off =
        rva_to_off(meta_rva).ok_or_else(|| format!("元数据 RVA 0x{meta_rva:x} 不在任何节内"))?;
    let head_bytes = r.read_exact(meta_off, 16)?;
    let head = Bytes::le(&head_bytes);
    if head.u32(0)? != 0x424A_5342 {
        return Err("元数据根签名不是 BSJB".into());
    }
    let ver_len = head.u32(12)? as usize;
    if ver_len > 256 {
        return Err(format!("元数据版本串长度 {ver_len} 异常"));
    }
    let runtime_version = String::from_utf8_lossy(&r.read_exact(meta_off + 16, ver_len)?)
        .trim_end_matches('\0')
        .to_string();
    let hdr_bytes = r.read_exact(meta_off + 16 + ver_len as u64, 4)?;
    let hdr = Bytes::le(&hdr_bytes);
    let n_streams = hdr.u16(2)?;
    if n_streams > 64 {
        return Err(format!("元数据流数量 {n_streams} 超出上限"));
    }

    let mut streams: Vec<(String, u64, u64)> = Vec::new();
    let mut cur = meta_off + 20 + ver_len as u64;
    for _ in 0..n_streams {
        let h_bytes = r.read_exact(cur, 8)?;
        let h = Bytes::le(&h_bytes);
        let (off, size) = (u64::from(h.u32(0)?), u64::from(h.u32(4)?));
        let raw = r.read_up_to(cur + 8, 64)?;
        let (name, used) = stream_name(Bytes::le(&raw), raw.len())?;
        streams.push((name, off, size));
        cur += 8 + used as u64;
    }
    let heap_of = |want: &str| -> Heap {
        streams
            .iter()
            .find(|(n, _, _)| n == want)
            .map(|(_, off, size)| (*off, *size))
            .filter(|(off, size)| meta_off + off + size <= r.size())
    };
    let strings = heap_of("#Strings");
    let blobs = heap_of("#Blob");
    let mut info = DotnetInfo {
        runtime_version,
        module: None,
        assembly_name: None,
        assembly_version: None,
        culture: None,
        public_key_token: None,
        strong_name_signed: flags & FLAG_STRONG_NAME_SIGNED != 0,
        entry_point_token: (token != 0).then(|| format!("0x{token:08x}")),
        target_framework: None,
        references: Vec::new(),
        type_count: 0,
        method_count: 0,
        resources: Vec::new(),
        streams: streams.iter().map(|(n, _, _)| n.clone()).collect(),
        warnings: Vec::new(),
    };
    let Some((_, off, size)) = streams.iter().find(|(n, _, _)| n == "#~" || n == "#") else {
        info.warnings.push("缺少 #~ 表流".into());
        return Ok(info);
    };
    let table_bytes = r.read_exact(meta_off + off, *size as usize)?;
    let t = parse_tables(Bytes::le(&table_bytes))?;
    let text = |idx: u32| str_heap(r, meta_off, strings, idx);
    let s = t.heap(1);
    let b = t.heap(4);

    if t.rows[T_MODULE] > 0 {
        let mut c = t.row(T_MODULE, 0)?;
        c.skip(2);
        info.module = Some(text(c.sized(s)?)?).filter(|v| !v.is_empty());
    }
    if t.rows[T_ASSEMBLY] > 0 {
        let mut c = t.row(T_ASSEMBLY, 0)?;
        c.skip(4); // HashAlgId
        let (major, minor, build, rev) = (c.u16()?, c.u16()?, c.u16()?, c.u16()?);
        c.skip(4); // Flags
        let pk = blob(r, meta_off, blobs, c.sized(b)?)?;
        info.assembly_version = Some(version_of(major, minor, build, rev));
        // 未带完整公钥标志时，公钥列即 8 字节令牌（按字节逆序存放）
        if pk.len() == 8 {
            let mut rev = pk;
            rev.reverse();
            info.public_key_token = Some(hex_lower(&rev));
        }
        info.assembly_name = Some(text(c.sized(s)?)?).filter(|v| !v.is_empty());
        info.culture = Some(text(c.sized(s)?)?).filter(|v| !v.is_empty());
    }
    for i in 0..t.rows[T_ASSEMBLYREF].min(4096) {
        let mut c = t.row(T_ASSEMBLYREF, i)?;
        let (major, minor, build, rev) = (c.u16()?, c.u16()?, c.u16()?, c.u16()?);
        c.skip(4);
        blob(r, meta_off, blobs, c.sized(b)?)?;
        let name = text(c.sized(s)?)?;
        info.references.push(DotnetRef {
            name,
            version: version_of(major, minor, build, rev),
        });
    }
    for i in 0..t.rows[T_MANIFESTRES].min(4096) {
        let mut c = t.row(T_MANIFESTRES, i)?;
        c.skip(8);
        let name = text(c.sized(s)?)?;
        info.resources.push(name);
    }

    // TargetFrameworkAttribute：CustomAttribute(Parent = Assembly, Type = MemberRef → TypeRef)
    let ca_parent = t.coded(HAS_CUSTOM_ATTR, 5);
    let ca_type = t.coded(METHODDEF_OR_REF, 3);
    let mr_class = t.coded(&[0x02, 0x01, 0x1A, 0x06, 0x1B], 3);
    for i in 0..t.rows[T_CUSTOMATTR].min(10_000) {
        let mut c = t.row(T_CUSTOMATTR, i)?;
        let (ptag, _prow) = c.coded(ca_parent, 5)?;
        let (ttag, trow) = c.coded(ca_type, 3)?;
        let value = blob(r, meta_off, blobs, c.sized(b)?)?;
        if ptag != TAG_ASSEMBLY || ttag != 3 || trow == 0 {
            continue;
        }
        let mut m = t.row(T_MEMBERREF, trow - 1)?;
        let (ctag, crow) = m.coded(mr_class, 3)?;
        if ctag != 1 || crow == 0 {
            continue;
        }
        let mut tr = t.row(T_TYPEREF, crow - 1)?;
        tr.skip(t.coded(&[0x00, 0x1A, 0x23, 0x01], 2));
        if text(tr.sized(s)?)? != "TargetFrameworkAttribute"
            || value.len() < 3
            || value[..2] != [0x01, 0x00]
        {
            continue;
        }
        match compressed_len(&value[2..]) {
            Ok((len, used)) if 2 + used + len <= value.len() => {
                info.target_framework =
                    Some(String::from_utf8_lossy(&value[2 + used..2 + used + len]).into_owned());
            }
            _ => info
                .warnings
                .push("TargetFrameworkAttribute 值编码异常".into()),
        }
    }
    info.type_count = t.rows[T_TYPEDEF] as usize + t.rows[T_TYPEREF] as usize;
    info.method_count = t.rows[T_METHODDEF] as usize + t.rows[T_MEMBERREF] as usize;
    Ok(info)
}
