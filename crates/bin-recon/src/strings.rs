//! 流式字符串提取与分类（ASCII / UTF-16LE / UTF-8 多字节）。
//!
//! 所有输入按不可信数据处理：分块顺序读取、状态机跨块保持、任何位置都不 panic。
//! UTF-16 模式额外做"错位假串"抑制：8 位 ASCII 文本按奇偶错位读成 16 位码元时会得到
//! 一串"双字节都可打印"的汉字假串，这里用运行内的歧义码元比例与 8 位文本区间重叠度识别并丢弃。

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::reader::{Reader, for_each_chunk};

/// 字符串编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enc {
    Ascii,
    Utf16,
    Utf8,
}

/// 一条字符串命中。
#[derive(Debug, Clone, Serialize)]
pub struct StringHit {
    pub offset: u64,
    pub enc: &'static str,
    pub kind: &'static str,
    pub text: String,
}

/// 一次扫描的结果。
#[derive(Debug, Clone)]
pub struct StringScan {
    pub hits: Vec<StringHit>,
    pub matched: u64,
    pub scanned: u64,
    pub complete: bool,
}

/// 分块大小。
const CHUNK: usize = 1 << 20;
/// 单条运行的最大保留字节；超过后停止追加，输出时再按字符截断。
const MAX_RUN_BYTES: usize = 16 * 1024;
/// 单条命中文本的输出上限（字符数）。
const MAX_HIT_CHARS: usize = 2048;
/// 每个分块记录的 8 位文本区间上限（用于识别错位假串）。
const MAX_RANGES: usize = 8192;
/// 歧义码元连续段达到该长度即视为错位假串。
const JUNK_BURST: usize = 4;
/// 与 8 位文本的重叠比例达到 60% 即判为假串。
const OVERLAP_NUM: u64 = 3;
const OVERLAP_DEN: u64 = 5;
/// 可作为"8 位文本证据"的区间最短长度。
const EVIDENCE_LEN: u64 = 8;
/// 提前终止分块遍历的哨兵错误。
const STOP: &str = "__stop__";

/// 流式扫描：先按 `grep` 过滤，再跳过 `skip` 条，最多返回 `limit` 条；至多扫描 `max_scan` 字节。
pub fn extract(
    r: &Reader,
    encs: &[Enc],
    min_len: usize,
    grep: Option<&Regex>,
    skip: u64,
    limit: u64,
    max_scan: u64,
) -> Result<StringScan, String> {
    let mut sc = Scanner {
        min_len: min_len.max(1),
        skip,
        limit,
        grep,
        mode8: if encs.contains(&Enc::Utf8) {
            Some(true)
        } else if encs.contains(&Enc::Ascii) {
            Some(false)
        } else {
            None
        },
        utf16: encs.contains(&Enc::Utf16),
        run8: None,
        run16: [None, None],
        pending16: [None, None],
        ranges: Vec::new(),
        hits: Vec::new(),
        matched: 0,
    };
    let size = r.size();
    let end = max_scan.min(size);
    let mut tail: Vec<u8> = Vec::new();
    let mut resume8 = 0usize;
    let mut scanned = 0u64;
    let walk = for_each_chunk(r, CHUNK, |off, chunk| {
        let take = end.saturating_sub(off).min(chunk.len() as u64) as usize;
        let chunk = &chunk[..take];
        if chunk.is_empty() {
            return Err(STOP.into());
        }
        let eof = off + chunk.len() as u64 >= end;
        let mut buf = Vec::with_capacity(tail.len() + chunk.len());
        buf.extend_from_slice(&tail);
        buf.extend_from_slice(chunk);
        let base = off - tail.len() as u64;
        sc.ranges.clear();
        sc.scan8(base, &buf, resume8, eof);
        if sc.utf16 {
            sc.scan16(base, &buf, off, eof);
        }
        // 尾部保留：未解码完的 UTF-8 前缀，以及 UTF-16 配对所需的最后一个字节
        let pending8 = if sc.mode8 == Some(true) && !eof {
            incomplete_utf8_prefix(&buf)
        } else {
            0
        };
        let keep = pending8.max(usize::from(sc.utf16 && !eof));
        tail.clear();
        tail.extend_from_slice(&buf[buf.len() - keep..]);
        resume8 = keep - pending8;
        scanned = off + chunk.len() as u64;
        if eof {
            return Err(STOP.into());
        }
        Ok(())
    });
    match walk {
        Err(e) if e != STOP => return Err(e),
        _ => {}
    }
    Ok(StringScan {
        hits: sc.hits,
        matched: sc.matched,
        scanned,
        complete: scanned >= size,
    })
}

/// 单缓冲提取（`base` 为缓冲首字节的文件偏移）。
pub fn extract_from_bytes(
    buf: &[u8],
    base: u64,
    enc: Enc,
    min_len: usize,
    out: &mut Vec<StringHit>,
) {
    let mut sc = Scanner {
        min_len: min_len.max(1),
        skip: 0,
        limit: u64::MAX,
        grep: None,
        mode8: (enc != Enc::Utf16).then_some(enc == Enc::Utf8),
        utf16: enc == Enc::Utf16,
        run8: None,
        run16: [None, None],
        pending16: [None, None],
        ranges: Vec::new(),
        hits: Vec::new(),
        matched: 0,
    };
    match enc {
        Enc::Utf16 => sc.scan16(base, buf, 0, true),
        _ => sc.scan8(base, buf, 0, true),
    }
    out.append(&mut sc.hits);
}

/// 按内容把字符串归类（url / key / email / ip / registry / path / version / domain / filename / plain）。
pub fn classify(text: &str) -> &'static str {
    if URL_RE.is_match(text) {
        return "url";
    }
    if KEY_RE.is_match(text) {
        return "key";
    }
    if EMAIL_RE.is_match(text) {
        return "email";
    }
    if IP_RE.is_match(text) {
        return "ip";
    }
    if REGISTRY_RE.is_match(text) {
        return "registry";
    }
    if PATH_RE.is_match(text) {
        return "path";
    }
    if VERSION_RE.is_match(text) {
        return "version";
    }
    if DOMAIN_RE.is_match(text) {
        let last = text.split([':', '/']).next_back().unwrap_or("");
        return if FILE_EXTS.contains(&last.to_ascii_lowercase().as_str()) {
            "filename"
        } else {
            "domain"
        };
    }
    "plain"
}

static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*://\S+$").unwrap());
static KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----",
        r"|AKIA[0-9A-Z]{16}|ASIA[0-9A-Z]{16}|sk-[A-Za-z0-9_-]{16,}",
        r"|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}",
        r"|glpat-[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9-]{10,}",
        r"|AIza[0-9A-Za-z_-]{35}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})"
    ))
    .unwrap()
});
static EMAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}$").unwrap());
static IP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,3}(\.\d{1,3}){3}(:\d{1,5})?$").unwrap());
static REGISTRY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?i)(HKLM|HKCU|HKCR|HKU|HKCC|HKEY_[A-Z_]+)\\").unwrap());
static PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:/\S+|~/\S+|[A-Za-z]:[\\/]\S*|\\\\\S+)$").unwrap());
static VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d+(\.\d+){1,3}([-+][0-9A-Za-z.-]+)?$").unwrap());
static DOMAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*\.[a-z]{2,}(:\d{1,5})?(/\S*)?$")
        .unwrap()
});

/// 常见文件扩展名：带这些后缀的"域名形"字符串按文件名归类。
const FILE_EXTS: &[&str] = &[
    "js", "mjs", "cjs", "ts", "tsx", "jsx", "json", "html", "htm", "css", "exe", "dll", "so",
    "dylib", "bin", "wasm", "txt", "md", "log", "xml", "yml", "yaml", "toml", "ini", "cfg", "conf",
    "py", "rs", "c", "h", "cpp", "hpp", "java", "kt", "swift", "go", "png", "jpg", "jpeg", "gif",
    "svg", "ico", "webp", "zip", "gz", "tar", "7z", "rar", "apk", "ipa", "jar", "aar", "plist",
    "db", "sqlite", "pdf", "map", "lock", "pem", "key", "crt", "dat", "sh", "bat", "cmd", "ps1",
    "deb", "rpm", "msi", "dmg", "iso", "img", "ttf", "otf", "woff", "woff2", "class", "o", "obj",
    "lib", "pdb", "rlib",
];

/// 8 位运行的累积文本。
struct Run8 {
    start: u64,
    text: String,
}

/// 16 位运行里的单个码元。
struct Unit {
    foff: u64,
    c: char,
    /// 歧义码元：双字节都可打印 ASCII 的非 ASCII 码元，或低字节为 0 的码元。
    amb: bool,
}

struct Run16 {
    units: Vec<Unit>,
}

struct Scanner<'a> {
    min_len: usize,
    skip: u64,
    limit: u64,
    grep: Option<&'a Regex>,
    /// `Some(true)` = UTF-8 多字节，`Some(false)` = 仅 ASCII，`None` = 关闭
    mode8: Option<bool>,
    utf16: bool,
    run8: Option<Run8>,
    run16: [Option<Run16>; 2],
    /// 等待低代理配对的高代理（文件偏移, 码元）
    pending16: [Option<(u64, u16)>; 2],
    /// 本分块内 8 位文本的字节区间（有序、互不相交）
    ranges: Vec<(u64, u64)>,
    hits: Vec<StringHit>,
    matched: u64,
}

impl Scanner<'_> {
    /// 命中记账：先 `grep` 过滤，再跳过 `skip` 条，最多保留 `limit` 条。
    fn emit(&mut self, start: u64, text: String, enc: &'static str) {
        if text.chars().count() < self.min_len {
            return;
        }
        if self.grep.is_some_and(|re| !re.is_match(&text)) {
            return;
        }
        self.matched += 1;
        if self.matched <= self.skip || self.hits.len() as u64 >= self.limit {
            return;
        }
        let shown: String = text.chars().take(MAX_HIT_CHARS).collect();
        self.hits.push(StringHit {
            offset: start,
            enc,
            kind: classify(&shown),
            text: shown,
        });
    }

    /// 与长度不小于 `min_len` 的 8 位文本区间的重叠字节数。
    fn overlap(&self, start: u64, end: u64, min_len: u64) -> u64 {
        let idx = self.ranges.partition_point(|r| r.1 <= start);
        let mut total = 0u64;
        for r in &self.ranges[idx..] {
            if r.0 >= end {
                break;
            }
            if r.1 - r.0 >= min_len {
                total += r.1.min(end) - r.0.max(start);
            }
        }
        total
    }

    fn flush8(&mut self, end_off: u64) {
        let Some(run) = self.run8.take() else {
            return;
        };
        let ascii = run.text.is_ascii();
        if run.text.chars().count() >= 2 && self.ranges.len() < MAX_RANGES {
            self.ranges.push((run.start, end_off));
        }
        self.emit(run.start, run.text, if ascii { "ascii" } else { "utf8" });
    }

    /// 8 位扫描：ASCII 可打印运行，UTF-8 模式下合法多字节字符并入同一运行。
    fn scan8(&mut self, base: u64, buf: &[u8], start: usize, eof: bool) {
        let Some(utf8) = self.mode8 else {
            return;
        };
        let mut i = start;
        while i < buf.len() {
            let b = buf[i];
            if (0x20..=0x7E).contains(&b) {
                let run = self.run8.get_or_insert_with(|| Run8 {
                    start: base + i as u64,
                    text: String::new(),
                });
                if run.text.len() + 4 <= MAX_RUN_BYTES {
                    run.text.push(b as char);
                }
                i += 1;
                continue;
            }
            let n = if utf8 { utf8_len(b) } else { 0 };
            if n == 0 {
                self.flush8(base + i as u64);
                i += 1;
                continue;
            }
            if i + n > buf.len() {
                if eof {
                    self.flush8(base + i as u64);
                    i += 1;
                    continue;
                }
                return;
            }
            match std::str::from_utf8(&buf[i..i + n]) {
                Ok(s) => {
                    let c = s.chars().next().unwrap_or('\u{FFFD}');
                    if invisible(c) {
                        self.flush8(base + i as u64);
                    } else {
                        let run = self.run8.get_or_insert_with(|| Run8 {
                            start: base + i as u64,
                            text: String::new(),
                        });
                        if run.text.len() + 4 <= MAX_RUN_BYTES {
                            run.text.push(c);
                        }
                    }
                }
                Err(_) => {
                    self.flush8(base + i as u64);
                    i += 1;
                    continue;
                }
            }
            i += n;
        }
    }

    fn push16(&mut self, par: usize, foff: u64, c: char, amb: bool) {
        let run = self.run16[par].get_or_insert_with(|| Run16 { units: Vec::new() });
        if run.units.len() < MAX_RUN_BYTES / 2 {
            run.units.push(Unit { foff, c, amb });
        }
    }

    /// 16 位运行收尾：丢弃错位假串，去掉首尾歧义段后输出。
    fn flush16(&mut self, par: usize) {
        self.pending16[par] = None;
        let Some(run) = self.run16[par].take() else {
            return;
        };
        let units = run.units;
        if units.is_empty() || units.iter().all(|u| u.amb) {
            return;
        }
        let run_end = units.last().map_or(0, |u| u.foff + 2);
        let is_evidence = |start: u64, end: u64| {
            self.overlap(start, end, EVIDENCE_LEN) * OVERLAP_DEN >= (end - start) * OVERLAP_NUM
        };

        let mut begin = 0usize;
        let lead = units.iter().take_while(|u| u.amb).count();
        if lead > 0 {
            let burst_start = units[0].foff;
            let burst_end = units[lead - 1].foff + 2;
            // "跨越"特征：紧随其后的 ASCII 码元与一段在歧义段之前就已开始的 8 位文本重叠
            let straddle = units.get(lead).is_some_and(|u| {
                u.c.is_ascii()
                    && self.overlap(u.foff, u.foff + 2, 2) > 0
                    && self
                        .ranges
                        .iter()
                        .any(|r| r.0 < burst_start && r.1 > burst_start)
            });
            if lead >= JUNK_BURST || straddle || is_evidence(burst_start, burst_end) {
                begin = lead;
                // 歧义段后面那个"低字节取自 8 位文本末字符"的 ASCII 码元同样属于假串
                if units
                    .get(begin)
                    .is_some_and(|u| u.c.is_ascii() && self.overlap(u.foff, u.foff + 2, 2) > 0)
                {
                    begin += 1;
                }
            }
        }

        let mut stop = units.len();
        let tail = units[begin..].iter().rev().take_while(|u| u.amb).count();
        if tail > 0 {
            let first_amb = stop - tail;
            let t_start = units[first_amb].foff;
            let t_end = units[stop - 1].foff + 2;
            let touches8 = |u: &Unit| u.c.is_ascii() && self.overlap(u.foff, u.foff + 2, 2) > 0;
            // 尾部的"跨越"特征：紧随其前的 ASCII 码元与一段延伸到歧义段之后的 8 位文本重叠
            let straddle = first_amb
                .checked_sub(1)
                .and_then(|k| units.get(k))
                .is_some_and(touches8)
                && self.ranges.iter().any(|r| r.0 < t_end && r.1 > t_end);
            if tail >= JUNK_BURST || straddle || is_evidence(t_start, t_end) {
                stop = first_amb;
                if stop
                    .checked_sub(1)
                    .and_then(|k| units.get(k))
                    .is_some_and(touches8)
                {
                    stop -= 1;
                }
            }
        }
        if begin >= stop {
            return;
        }
        let piece = &units[begin..stop];
        if piece.len() < self.min_len {
            return;
        }
        let p_start = piece[0].foff;
        let p_end = if stop == units.len() {
            run_end
        } else {
            piece.last().map_or(run_end, |u| u.foff + 2)
        };
        // 与 8 位文本大部分重叠：这是 UTF-8 / ASCII 文本被错位读出的假串
        if self.overlap(p_start, p_end, 2) * OVERLAP_DEN >= (p_end - p_start) * OVERLAP_NUM {
            return;
        }
        let text: String = piece.iter().map(|u| u.c).collect();
        self.emit(p_start, text, "utf16");
    }

    /// 16 位扫描：按奇偶两种对齐各走一遍，`prev_end` 之前的完整码元上一块已处理。
    fn scan16(&mut self, base: u64, buf: &[u8], prev_end: u64, eof: bool) {
        for par in 0..2usize {
            let mut i = (par as i64 - base as i64).rem_euclid(2) as usize;
            while i + 1 < buf.len() {
                let foff = base + i as u64;
                if !eof && foff + 2 <= prev_end {
                    i += 2;
                    continue;
                }
                let lo = buf[i];
                let hi = buf[i + 1];
                let unit = u16::from_le_bytes([lo, hi]);
                if (0xD800..=0xDBFF).contains(&unit) {
                    // 高代理：先不落笔，等下一码元配对
                    self.run16[par].get_or_insert_with(|| Run16 { units: Vec::new() });
                    self.pending16[par] = Some((foff, unit));
                    i += 2;
                    continue;
                }
                if (0xDC00..=0xDFFF).contains(&unit) {
                    if let Some((h_off, h)) = self.pending16[par].take() {
                        let cp =
                            0x10000 + ((u32::from(h) - 0xD800) << 10) + u32::from(unit) - 0xDC00;
                        self.push16(par, h_off, char::from_u32(cp).unwrap_or('\u{FFFD}'), false);
                    } else {
                        self.flush16(par);
                    }
                    i += 2;
                    continue;
                }
                if self.pending16[par].take().is_some() {
                    self.flush16(par);
                }
                match char::from_u32(u32::from(unit)) {
                    Some(c) if !c.is_control() && !invisible(c) => {
                        self.push16(par, foff, c, ambiguous(lo, hi, unit));
                    }
                    _ => self.flush16(par),
                }
                i += 2;
            }
            if eof {
                self.flush16(par);
            }
        }
    }
}

/// 首字节对应的 UTF-8 序列长度；非合法起始字节返回 0。
fn utf8_len(b: u8) -> usize {
    match b {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    }
}

/// 缓冲末尾尚未解码完的 UTF-8 前缀长度（0..=3）。
fn incomplete_utf8_prefix(buf: &[u8]) -> usize {
    for k in (1..=3usize).rev() {
        if buf.len() < k {
            continue;
        }
        let lead = buf[buf.len() - k];
        if utf8_len(lead) > k
            && buf[buf.len() - k + 1..]
                .iter()
                .all(|b| (0x80..=0xBF).contains(b))
        {
            return k;
        }
    }
    0
}

/// 不应把相邻文本粘在一起的不可见格式字符。
fn invisible(c: char) -> bool {
    matches!(u32::from(c), 0x00AD | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2064 | 0xFEFF)
}

/// 判断 16 位码元是否"歧义"：双字节都落在可打印 ASCII 区的汉字（错位 ASCII 的典型产物，
/// 平假名除外），或低字节为 0 而高字节可打印的码元（错位读到 NUL 分隔的 ASCII）。
fn ambiguous(lo: u8, hi: u8, unit: u16) -> bool {
    if unit <= 0x7E {
        return false;
    }
    let both_printable = (0x20..=0x7E).contains(&lo) && (0x20..=0x7E).contains(&hi);
    (both_printable && !(0x3000..=0x30FF).contains(&unit)) || lo == 0
}
