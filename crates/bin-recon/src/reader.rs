//! 有界随机访问读取层：把不可信文件当作"越界即错"的只读字节源，按需 seek 读取，避免整文件载入。

use std::io;
use std::path::Path;

/// 底层只读字节源（内存切片或文件）。
pub trait RawIo {
    fn size(&self) -> u64;
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize>;
}

impl RawIo for &[u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let len = self.len() as u64;
        if off >= len {
            return Ok(0);
        }
        let start = off as usize;
        let end = start.saturating_add(buf.len()).min(self.len());
        buf[..end - start].copy_from_slice(&self[start..end]);
        Ok(end - start)
    }
}

#[cfg(unix)]
impl RawIo for std::fs::File {
    fn size(&self) -> u64 {
        self.metadata().map(|m| m.len()).unwrap_or(0)
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        use std::os::unix::fs::FileExt;
        FileExt::read_at(self, buf, off)
    }
}

#[cfg(windows)]
impl RawIo for std::fs::File {
    fn size(&self) -> u64 {
        self.metadata().map(|m| m.len()).unwrap_or(0)
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        use std::os::windows::fs::FileExt;
        FileExt::seek_read(self, buf, off)
    }
}

/// 在底层字节源上开定长窗口（解析 fat 切片等内嵌子文件用）。
struct WindowIo<'a> {
    io: &'a dyn RawIo,
    off: u64,
    len: u64,
}

impl RawIo for WindowIo<'_> {
    fn size(&self) -> u64 {
        self.len
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        if off >= self.len {
            return Ok(0);
        }
        let want = buf.len().min((self.len - off) as usize);
        self.io.read_at(self.off + off, &mut buf[..want])
    }
}

fn read_full(io: &dyn RawIo, off: u64, buf: &mut [u8]) -> Result<usize, String> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match io.read_at(off + filled as u64, &mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) => return Err(format!("读取 offset={off} 失败: {e}")),
        }
    }
    Ok(filled)
}

/// 带边界检查的只读视图；按需读取，不把整个文件载入内存。
pub struct Reader<'a> {
    io: Box<dyn RawIo + 'a>,
    size: u64,
}

impl<'a> Reader<'a> {
    /// 包装任意字节源（内存切片 `&[u8]` 或 `std::fs::File`）。
    pub fn new<R: RawIo + 'a>(io: R) -> Self {
        let size = io.size();
        Self {
            io: Box::new(io),
            size,
        }
    }

    /// 打开文件为只读视图。
    pub fn open(path: &Path) -> Result<Self, String> {
        let file =
            std::fs::File::open(path).map_err(|e| format!("无法打开 {}: {e}", path.display()))?;
        Ok(Self::new(file))
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// 精确读取 `len` 字节，越界或读不满即报错。
    pub fn read_exact(&self, off: u64, len: usize) -> Result<Vec<u8>, String> {
        if off
            .checked_add(len as u64)
            .is_none_or(|end| end > self.size)
        {
            return Err(format!(
                "越界读取: offset={off} len={len} size={}",
                self.size
            ));
        }
        let mut buf = vec![0u8; len];
        let filled = read_full(self.io.as_ref(), off, &mut buf)?;
        if filled != len {
            return Err(format!("读取不足: offset={off} 期望 {len} 实得 {filled}"));
        }
        Ok(buf)
    }

    /// 在本字节源上开一个 `[off, off + len)` 的只读窗口；窗口越界即报错。
    pub fn window(&self, off: u64, len: u64) -> Result<Reader<'_>, String> {
        let end = off.checked_add(len).ok_or("窗口长度溢出")?;
        if end > self.size {
            return Err(format!("窗口 [{off}, {end}) 越界: size={}", self.size));
        }
        Ok(Reader::new(WindowIo {
            io: self.io.as_ref(),
            off,
            len,
        }))
    }

    /// 读取至多 `len` 字节（截到文件末尾）。
    pub fn read_up_to(&self, off: u64, len: usize) -> Result<Vec<u8>, String> {
        if off >= self.size {
            return Ok(Vec::new());
        }
        let avail = (self.size - off).min(len as u64) as usize;
        let mut buf = vec![0u8; avail];
        let filled = read_full(self.io.as_ref(), off, &mut buf)?;
        buf.truncate(filled);
        Ok(buf)
    }
}

/// 按块顺序遍历整个字节源（用于哈希 / 熵 / 字符串等流式扫描）。
pub fn for_each_chunk(
    r: &Reader,
    chunk: usize,
    mut f: impl FnMut(u64, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let size = r.size();
    let mut buf = vec![0u8; chunk.max(1)];
    let mut off = 0u64;
    while off < size {
        let want = (size - off).min(buf.len() as u64) as usize;
        let filled = read_full(r.io.as_ref(), off, &mut buf[..want])?;
        if filled == 0 {
            break;
        }
        f(off, &buf[..filled])?;
        off += filled as u64;
    }
    Ok(())
}

/// 内存缓冲的字节游标：所有读取均做边界检查并支持大小端切换。
#[derive(Clone, Copy)]
pub struct Bytes<'a> {
    b: &'a [u8],
    le: bool,
}

impl<'a> Bytes<'a> {
    pub fn le(b: &'a [u8]) -> Self {
        Self { b, le: true }
    }

    pub fn be(b: &'a [u8]) -> Self {
        Self { b, le: false }
    }

    pub fn with_endian(b: &'a [u8], le: bool) -> Self {
        Self { b, le }
    }

    pub fn is_le(&self) -> bool {
        self.le
    }

    pub fn len(&self) -> usize {
        self.b.len()
    }

    pub fn is_empty(&self) -> bool {
        self.b.is_empty()
    }

    /// 取子切片，越界即报错（`len = 0` 仅校验起点）。
    pub fn slice(&self, off: usize, len: usize) -> Result<&'a [u8], String> {
        let end = off
            .checked_add(len)
            .ok_or_else(|| format!("长度溢出: offset={off} len={len}"))?;
        self.b
            .get(off..end)
            .ok_or_else(|| format!("越界读取: offset={off} len={len} size={}", self.b.len()))
    }

    fn arr<const N: usize>(&self, off: usize) -> Result<[u8; N], String> {
        Ok(self.slice(off, N)?.try_into().expect("定长切片"))
    }

    pub fn u8(&self, off: usize) -> Result<u8, String> {
        Ok(self.arr::<1>(off)?[0])
    }

    pub fn u16(&self, off: usize) -> Result<u16, String> {
        let a = self.arr::<2>(off)?;
        Ok(if self.le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        })
    }

    pub fn u32(&self, off: usize) -> Result<u32, String> {
        let a = self.arr::<4>(off)?;
        Ok(if self.le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }

    pub fn u64(&self, off: usize) -> Result<u64, String> {
        let a = self.arr::<8>(off)?;
        Ok(if self.le {
            u64::from_le_bytes(a)
        } else {
            u64::from_be_bytes(a)
        })
    }

    pub fn i32(&self, off: usize) -> Result<i32, String> {
        Ok(self.u32(off)? as i32)
    }

    /// 读取 `offset` 起始的 C 字符串（到 NUL 或缓冲末尾，非 UTF-8 以替换字符呈现）；`offset` 等于长度时得到空串。
    pub fn cstr_at(&self, off: usize) -> Result<std::borrow::Cow<'a, str>, String> {
        let rest = self
            .b
            .get(off..)
            .ok_or_else(|| format!("越界读取: offset={off} size={}", self.b.len()))?;
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        Ok(String::from_utf8_lossy(&rest[..end]))
    }
}
