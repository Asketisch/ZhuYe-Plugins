//! 文件类型识别：magic 判型、SHA-256、分块熵与内嵌签名扫描。

use std::sync::LazyLock;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::reader::{Bytes, Reader, for_each_chunk};

/// 可识别的顶层文件类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Elf,
    Pe,
    DosMz,
    Macho,
    MachoFat,
    JavaClass,
    Wasm,
    Zip,
    Apk,
    Ipa,
    Jar,
    Asar,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    SevenZip,
    Rar,
    Tar,
    Sqlite,
    Pdf,
    Png,
    Jpeg,
    Gif,
    Webp,
    Dex,
    Ole,
    Xar,
    Bplist,
    IntelHex,
    Srec,
    Squashfs,
    Trx,
    Uimage,
    Cpio,
    Ar,
    Text,
    /// 目录型工件：macOS / iOS 应用包。
    AppBundle,
    /// 目录型工件：解包后的 Android 工程。
    AndroidDir,
    /// 目录型工件：.NET 应用目录。
    DotnetApp,
    /// 目录型工件：解包后的 Electron 应用。
    ElectronDir,
    /// 未能归类的普通目录。
    Dir,
    Unknown,
}

/// 在文件内部发现的内嵌签名。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Embedded {
    pub offset: u64,
    pub kind: Kind,
}

/// 连续的高熵区块。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct HighRegion {
    pub offset: u64,
    pub len: u64,
}

/// 分块香农熵统计。
#[derive(Debug, Clone, Serialize)]
pub struct Entropy {
    pub block_size: u64,
    pub overall: f64,
    pub blocks: u64,
    pub high_blocks: u64,
    pub high_regions: Vec<HighRegion>,
}

/// 判型结果。
#[derive(Debug, Clone, Serialize)]
pub struct Identified {
    pub kind: Kind,
    pub label: String,
    pub confidence: &'static str,
}

/// 顶层判型签名；`tar` 的 ustar 魔数位于偏移 257。
struct Sig {
    kind: Kind,
    magic: &'static [u8],
    offset: usize,
}

const SIGS: &[Sig] = &[
    Sig {
        kind: Kind::Elf,
        magic: b"\x7fELF",
        offset: 0,
    },
    Sig {
        kind: Kind::Macho,
        magic: b"\xCF\xFA\xED\xFE",
        offset: 0,
    },
    Sig {
        kind: Kind::Macho,
        magic: b"\xFE\xED\xFA\xCF",
        offset: 0,
    },
    Sig {
        kind: Kind::Macho,
        magic: b"\xCE\xFA\xED\xFE",
        offset: 0,
    },
    Sig {
        kind: Kind::Macho,
        magic: b"\xFE\xED\xFA\xCE",
        offset: 0,
    },
    Sig {
        kind: Kind::MachoFat,
        magic: b"\xCA\xFE\xBA\xBF",
        offset: 0,
    },
    Sig {
        kind: Kind::MachoFat,
        magic: b"\xBA\xBE\xFE\xCA",
        offset: 0,
    },
    Sig {
        kind: Kind::Wasm,
        magic: b"\0asm",
        offset: 0,
    },
    Sig {
        kind: Kind::Zip,
        magic: b"PK\x03\x04",
        offset: 0,
    },
    Sig {
        kind: Kind::Zip,
        magic: b"PK\x05\x06",
        offset: 0,
    },
    Sig {
        kind: Kind::Zip,
        magic: b"PK\x07\x08",
        offset: 0,
    },
    Sig {
        kind: Kind::Gzip,
        magic: b"\x1f\x8b",
        offset: 0,
    },
    Sig {
        kind: Kind::Bzip2,
        magic: b"BZh",
        offset: 0,
    },
    Sig {
        kind: Kind::Xz,
        magic: b"\xfd7zXZ\x00",
        offset: 0,
    },
    Sig {
        kind: Kind::Zstd,
        magic: b"\x28\xb5\x2f\xfd",
        offset: 0,
    },
    Sig {
        kind: Kind::SevenZip,
        magic: b"7z\xbc\xaf\x27\x1c",
        offset: 0,
    },
    Sig {
        kind: Kind::Rar,
        magic: b"Rar!\x1a\x07",
        offset: 0,
    },
    Sig {
        kind: Kind::Sqlite,
        magic: b"SQLite format 3\x00",
        offset: 0,
    },
    Sig {
        kind: Kind::Pdf,
        magic: b"%PDF",
        offset: 0,
    },
    Sig {
        kind: Kind::Png,
        magic: b"\x89PNG\r\n\x1a\n",
        offset: 0,
    },
    Sig {
        kind: Kind::Jpeg,
        magic: b"\xff\xd8\xff",
        offset: 0,
    },
    Sig {
        kind: Kind::Gif,
        magic: b"GIF8",
        offset: 0,
    },
    Sig {
        kind: Kind::Webp,
        magic: b"WEBP",
        offset: 8,
    },
    Sig {
        kind: Kind::Dex,
        magic: b"dex\n",
        offset: 0,
    },
    Sig {
        kind: Kind::Ole,
        magic: b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
        offset: 0,
    },
    Sig {
        kind: Kind::Xar,
        magic: b"xar!",
        offset: 0,
    },
    Sig {
        kind: Kind::Bplist,
        magic: b"bplist00",
        offset: 0,
    },
    Sig {
        kind: Kind::Squashfs,
        magic: b"hsqs",
        offset: 0,
    },
    Sig {
        kind: Kind::Squashfs,
        magic: b"sqsh",
        offset: 0,
    },
    Sig {
        kind: Kind::Trx,
        magic: b"HR0\x04",
        offset: 0,
    },
    Sig {
        kind: Kind::Uimage,
        magic: b"\x27\x05\x19\x56",
        offset: 0,
    },
    Sig {
        kind: Kind::Cpio,
        magic: b"070701",
        offset: 0,
    },
    Sig {
        kind: Kind::Cpio,
        magic: b"070707",
        offset: 0,
    },
    Sig {
        kind: Kind::Cpio,
        magic: b"070702",
        offset: 0,
    },
    Sig {
        kind: Kind::Ar,
        magic: b"!<arch>\n",
        offset: 0,
    },
    Sig {
        kind: Kind::Tar,
        magic: b"ustar",
        offset: 257,
    },
];

/// 内嵌签名扫描表：比顶层判型更严格，降低误报。
const EMBEDDED_SIGS: &[(&[u8], Kind)] = &[
    (b"\x7fELF", Kind::Elf),
    (b"\xCF\xFA\xED\xFE", Kind::Macho),
    (b"\xCE\xFA\xED\xFE", Kind::Macho),
    (b"PE\0\0\x64\x86", Kind::Pe),
    (b"PE\0\0\x4c\x01", Kind::Pe),
    (b"PE\0\0\x64\xaa", Kind::Pe),
    (b"\0asm", Kind::Wasm),
    (b"PK\x03\x04", Kind::Zip),
    (b"\x1f\x8b\x08", Kind::Gzip),
    (b"\xfd7zXZ\x00", Kind::Xz),
    (b"\x28\xb5\x2f\xfd", Kind::Zstd),
    (b"SQLite format 3\x00", Kind::Sqlite),
    (b"dex\n03", Kind::Dex),
    (b"%PDF-", Kind::Pdf),
    (b"\x89PNG\r\n\x1a\n", Kind::Png),
    (b"\xff\xd8\xff", Kind::Jpeg),
    (b"bplist00", Kind::Bplist),
    (b"hsqs", Kind::Squashfs),
    (b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", Kind::Ole),
];

/// 首字节 → 候选内嵌签名位掩码，用于逐字节扫描时快速跳过。
static EMBED_HINT: LazyLock<[u32; 256]> = LazyLock::new(|| {
    let mut table = [0u32; 256];
    for (i, (magic, _)) in EMBEDDED_SIGS.iter().enumerate() {
        table[magic[0] as usize] |= 1 << i;
    }
    table
});

/// 前两个字节 → 可能以它开头的签名位掩码。只按首字节筛不够：`\0`、`b`、`h`、`d` 这些首字节在
/// 二进制里到处都是，逐个签名再比一遍会让整文件扫描慢一个数量级。
static EMBED_PAIRS: LazyLock<Vec<[u32; 256]>> = LazyLock::new(|| {
    let mut table = vec![[0u32; 256]; 256];
    for (bit, (magic, _)) in EMBEDDED_SIGS.iter().enumerate() {
        table[magic[0] as usize][magic[1] as usize] |= 1 << bit;
    }
    table
});

/// 高熵阈值（8 位字节的最大熵为 8.0）。
const HIGH_ENTROPY: f64 = 7.5;
/// 最多记录的高熵区块数。
const MAX_HIGH_REGIONS: usize = 64;

/// 类型的中文标签。
/// 判型时读取的文件头长度：覆盖常见 PE 的 e_lfanew 与 Rich 头。
pub const HEAD_BYTES: usize = 4096;

pub fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Elf => "ELF 可执行/共享库（Linux/Android）",
        Kind::Pe => "PE 可执行文件（Windows）",
        Kind::DosMz => "DOS MZ 可执行文件",
        Kind::Macho => "Mach-O 可执行文件（macOS/iOS）",
        Kind::MachoFat => "Mach-O 通用二进制（多架构）",
        Kind::JavaClass => "Java class 文件",
        Kind::Wasm => "WebAssembly 模块",
        Kind::Zip => "ZIP 归档",
        Kind::Apk => "Android 安装包（APK）",
        Kind::Ipa => "iOS 应用包（IPA）",
        Kind::Jar => "Java 归档（JAR）",
        Kind::Asar => "Electron ASAR 归档",
        Kind::Gzip => "gzip 压缩流",
        Kind::Bzip2 => "bzip2 压缩流",
        Kind::Xz => "XZ 压缩流",
        Kind::Zstd => "Zstandard 压缩流",
        Kind::SevenZip => "7z 归档",
        Kind::Rar => "RAR 归档",
        Kind::Tar => "tar 归档",
        Kind::Sqlite => "SQLite 数据库",
        Kind::Pdf => "PDF 文档",
        Kind::Png => "PNG 图片",
        Kind::Jpeg => "JPEG 图片",
        Kind::Gif => "GIF 图片",
        Kind::Webp => "WebP 图片",
        Kind::Dex => "Android DEX 字节码",
        Kind::Ole => "OLE 复合文档（MSI/旧版 Office）",
        Kind::Xar => "XAR 归档",
        Kind::Bplist => "二进制 plist",
        Kind::IntelHex => "Intel HEX 固件镜像",
        Kind::Srec => "Motorola S-record 固件镜像",
        Kind::Squashfs => "SquashFS 文件系统镜像",
        Kind::Trx => "TRX 固件头（Broadcom）",
        Kind::Uimage => "uImage 固件头（U-Boot）",
        Kind::Cpio => "cpio 归档",
        Kind::Ar => "ar 归档",
        Kind::Text => "文本文件",
        Kind::AppBundle => "macOS/iOS 应用包（.app）",
        Kind::AndroidDir => "解包后的 Android 工程",
        Kind::DotnetApp => ".NET 应用目录",
        Kind::ElectronDir => "Electron 应用目录",
        Kind::Dir => "普通目录",
        Kind::Unknown => "未知格式",
    }
}

fn starts_at(head: &[u8], off: usize, magic: &[u8]) -> bool {
    head.get(off..).is_some_and(|rest| rest.starts_with(magic))
}

fn looks_asar(head: &[u8]) -> bool {
    if head.len() < 13 {
        return false;
    }
    let b = Bytes::le(head);
    let (Ok(first), Ok(header_size), Ok(json_len)) = (b.u32(0), b.u32(4), b.u32(8)) else {
        return false;
    };
    first == 4
        && json_len >= 2
        && json_len <= header_size.saturating_sub(4)
        && header_size <= 1 << 30
        && head[12] == b'{'
}

/// Intel HEX：冒号起始、随后整行均为十六进制。
fn looks_intel_hex(head: &[u8]) -> bool {
    head.first() == Some(&b':') && head[1..].iter().take(10).all(|b| b.is_ascii_hexdigit())
}

/// Motorola S-record：`S0`–`S9` 起始、随后为十六进制计数字段。
fn looks_srec(head: &[u8]) -> bool {
    head.len() >= 6
        && head[0] == b'S'
        && head[1].is_ascii_digit()
        && head[2..6].iter().all(|b| b.is_ascii_hexdigit())
}

/// 文件头是否呈现为文本（无 NUL 且 ≥90% 可打印）。
pub fn looks_text(head: &[u8]) -> bool {
    if head.is_empty() || head.contains(&0) {
        return false;
    }
    let printable = head
        .iter()
        .filter(|&&b| matches!(b, 0x20..=0x7E | 0x09 | 0x0A | 0x0D | 0x0C | 0x1B | 0x80..=0xFF))
        .count();
    printable * 100 / head.len() >= 90
}

/// 按文件头 magic 判型。
pub fn sniff(head: &[u8]) -> Kind {
    if head.starts_with(b"MZ") {
        if head.len() >= 0x40
            && let Ok(pe_off) = Bytes::le(head).u32(0x3C)
            && (pe_off as usize)
                .checked_add(4)
                .and_then(|end| head.get(pe_off as usize..end))
                .is_some_and(|sig| sig == b"PE\0\0")
        {
            return Kind::Pe;
        }
        return Kind::DosMz;
    }
    if head.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        // Java class 的次版本/主版本远大于 fat 的切片数。
        return if Bytes::be(head).u32(4).is_ok_and(|n| n <= 32) {
            Kind::MachoFat
        } else {
            Kind::JavaClass
        };
    }
    for sig in SIGS {
        if starts_at(head, sig.offset, sig.magic) {
            return sig.kind;
        }
    }
    if looks_asar(head) {
        return Kind::Asar;
    }
    if looks_intel_hex(head) || looks_srec(head) {
        return if head[0] == b':' {
            Kind::IntelHex
        } else {
            Kind::Srec
        };
    }
    if looks_text(head) {
        return Kind::Text;
    }
    Kind::Unknown
}

/// 结合 magic 与扩展名的最终判型。
pub fn classify(head: &[u8], file_name: &str) -> Identified {
    let mut kind = sniff(head);
    let mut confidence = "magic";
    if kind == Kind::Unknown {
        let ext = file_name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        kind = match ext.as_str() {
            "asar" => Kind::Asar,
            "apk" => Kind::Apk,
            "ipa" => Kind::Ipa,
            "jar" | "war" | "aar" => Kind::Jar,
            "wasm" => Kind::Wasm,
            _ => Kind::Unknown,
        };
        if kind != Kind::Unknown {
            confidence = "扩展名";
        }
    }
    Identified {
        kind,
        label: kind_label(kind).to_string(),
        confidence,
    }
}

/// 流式 SHA-256（小写十六进制）。
pub fn sha256_hex(r: &Reader) -> Result<String, String> {
    let mut hasher = Sha256::new();
    for_each_chunk(r, 1 << 20, |_, chunk| {
        hasher.update(chunk);
        Ok(())
    })?;
    Ok(hex_lower(&hasher.finalize()))
}

/// 小写十六进制编码。
pub fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn shannon(counts: &[u64; 256], total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let t = total as f64;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / t;
            -p * p.log2()
        })
        .sum()
}

struct EntropyState {
    block: usize,
    total: [u64; 256],
    blocks: u64,
    high_blocks: u64,
    regions: Vec<HighRegion>,
    run: Option<(u64, u64)>,
    buf: Vec<u8>,
    next_off: u64,
}

impl EntropyState {
    fn feed(&mut self, chunk: &[u8]) {
        let mut pos = 0;
        while pos < chunk.len() {
            let take = (self.block - self.buf.len()).min(chunk.len() - pos);
            self.buf.extend_from_slice(&chunk[pos..pos + take]);
            pos += take;
            if self.buf.len() == self.block {
                let off = self.next_off;
                self.close_block(off);
                self.next_off += self.block as u64;
            }
        }
    }

    fn close_block(&mut self, off: u64) {
        let mut counts = [0u64; 256];
        for &b in &self.buf {
            counts[b as usize] += 1;
            self.total[b as usize] += 1;
        }
        let len = self.buf.len() as u64;
        self.buf.clear();
        self.blocks += 1;
        if shannon(&counts, len) >= HIGH_ENTROPY {
            self.high_blocks += 1;
            let run = match self.run.take() {
                Some((start, run_len)) => (start, run_len + len),
                None => (off, len),
            };
            self.run = Some(run);
        } else if let Some((start, run_len)) = self.run.take() {
            self.push_region(start, run_len);
        }
    }

    fn push_region(&mut self, offset: u64, len: u64) {
        if self.regions.len() < MAX_HIGH_REGIONS {
            self.regions.push(HighRegion { offset, len });
        }
    }

    fn finish(mut self) -> Entropy {
        if !self.buf.is_empty() {
            let off = self.next_off;
            self.close_block(off);
        }
        if let Some((start, len)) = self.run.take() {
            self.push_region(start, len);
        }
        let total: u64 = self.total.iter().sum();
        Entropy {
            block_size: self.block as u64,
            overall: shannon(&self.total, total),
            blocks: self.blocks,
            high_blocks: self.high_blocks,
            high_regions: self.regions,
        }
    }
}

/// 分块香农熵统计；高熵块合并为连续区间（加壳 / 加密 / 压缩的线索）。
pub fn entropy_report(r: &Reader, block: u64) -> Result<Entropy, String> {
    let mut state = EntropyState {
        block: block.clamp(256, 1 << 20) as usize,
        total: [0; 256],
        blocks: 0,
        high_blocks: 0,
        regions: Vec::new(),
        run: None,
        buf: Vec::new(),
        next_off: 0,
    };
    for_each_chunk(r, 1 << 20, |_, chunk| {
        state.feed(chunk);
        Ok(())
    })?;
    Ok(state.finish())
}

/// 扫描内嵌签名（不含 offset 0 的顶层类型）。
pub fn scan_embedded(r: &Reader, max_hits: usize) -> Result<Vec<Embedded>, String> {
    let hint = &*EMBED_HINT;
    let pairs = &*EMBED_PAIRS;
    let carry_len = EMBEDDED_SIGS
        .iter()
        .map(|(magic, _)| magic.len())
        .max()
        .unwrap_or(1)
        .saturating_sub(1);
    let mut hits: Vec<Embedded> = Vec::new();
    let mut carry: Vec<u8> = Vec::new();
    let mut stop = false;
    for_each_chunk(r, 1 << 20, |off, chunk| {
        if stop {
            return Ok(());
        }
        let mut buf = Vec::with_capacity(carry.len() + chunk.len());
        buf.extend_from_slice(&carry);
        buf.extend_from_slice(chunk);
        let base = off - carry.len() as u64;
        let mut i = 0usize;
        // 窗口最后一个字节开头的签名在这里还不完整：它会在下一个窗口（重叠区里）被完整看到
        while i + 1 < buf.len() {
            let mask = if hint[buf[i] as usize] != 0 {
                pairs[buf[i] as usize][buf[i + 1] as usize]
            } else {
                0
            };
            if mask != 0 {
                for (bit, (magic, kind)) in EMBEDDED_SIGS.iter().enumerate() {
                    if mask & (1 << bit) == 0 || !buf[i..].starts_with(magic) {
                        continue;
                    }
                    let pos = base + i as u64;
                    // offset 0 是顶层类型；落在上一窗口重叠区且已完整可见的签名不重复上报。
                    let top_level = pos == 0;
                    let already_scanned =
                        !carry.is_empty() && pos < off && pos + magic.len() as u64 <= off;
                    if !top_level && !already_scanned {
                        hits.push(Embedded {
                            offset: pos,
                            kind: *kind,
                        });
                        if hits.len() >= max_hits {
                            stop = true;
                            return Ok(());
                        }
                    }
                    break;
                }
            }
            i += 1;
        }
        carry.clear();
        let keep = carry_len.min(buf.len());
        carry.extend_from_slice(&buf[buf.len() - keep..]);
        Ok(())
    })?;
    Ok(hits)
}
