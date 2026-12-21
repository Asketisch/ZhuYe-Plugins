//! WASM 解析：版本、导入 / 导出、内存与自定义节（含 producers 工具链线索）。
//!
//! 节内容按不可信输入处理：单个节解析失败只记警告，后续节照常读取，任何位置都不 panic。

use serde::Serialize;

use crate::reader::Reader;

/// 导入项。
#[derive(Debug, Clone, Serialize)]
pub struct WasmImport {
    pub module: String,
    pub name: String,
    pub kind: &'static str,
}

/// 导出项。
#[derive(Debug, Clone, Serialize)]
pub struct WasmExport {
    pub name: String,
    pub kind: &'static str,
    pub index: u32,
}

/// WASM 模块信息。
#[derive(Debug, Clone, Serialize)]
pub struct WasmInfo {
    pub version: String,
    pub imports: Vec<WasmImport>,
    pub exports: Vec<WasmExport>,
    pub custom_sections: Vec<String>,
    pub memory: Option<String>,
    pub tables: usize,
    pub globals: usize,
    pub functions: usize,
    pub start: Option<u32>,
    pub producers: Vec<String>,
    pub warnings: Vec<String>,
}

const MAX_WASM_BYTES: usize = 256 << 20;
const MAX_ITEMS: u32 = 100_000;

const KIND_FUNC: u8 = 0;
const KIND_TABLE: u8 = 1;
const KIND_MEMORY: u8 = 2;
const KIND_GLOBAL: u8 = 3;
const KIND_TAG: u8 = 4;

fn kind_name(k: u8) -> &'static str {
    match k {
        KIND_FUNC => "func",
        KIND_TABLE => "table",
        KIND_MEMORY => "memory",
        KIND_GLOBAL => "global",
        KIND_TAG => "tag",
        _ => "unknown",
    }
}

/// 带边界检查的节内游标。
struct Cur<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Cur<'_> {
    fn u8(&mut self) -> Result<u8, String> {
        let v = *self.b.get(self.pos).ok_or("节意外结束")?;
        self.pos += 1;
        Ok(v)
    }

    fn uleb(&mut self) -> Result<u32, String> {
        let mut out = 0u64;
        for i in 0..5 {
            let byte = self.u8()?;
            out |= u64::from(byte & 0x7F) << (7 * i);
            if byte & 0x80 == 0 {
                return Ok(out.min(u64::from(u32::MAX)) as u32);
            }
        }
        Err("ULEB128 编码过长".into())
    }

    fn bytes(&mut self, len: usize) -> Result<&[u8], String> {
        let end = self.pos.checked_add(len).ok_or("长度溢出")?;
        let s = self.b.get(self.pos..end).ok_or("节意外结束")?;
        self.pos = end;
        Ok(s)
    }

    fn name(&mut self) -> Result<String, String> {
        let len = self.uleb()? as usize;
        Ok(String::from_utf8_lossy(self.bytes(len)?).into_owned())
    }

    /// 条目数量：超过上限即视为损坏。
    fn count(&mut self) -> Result<u32, String> {
        let n = self.uleb()?;
        if n > MAX_ITEMS {
            return Err(format!("条目数 {n} 超出上限"));
        }
        Ok(n)
    }
}

/// 内存限制：`min=N` / `min=N max=M`（单位为 64 KiB 页）。
fn limits(c: &mut Cur) -> Result<String, String> {
    let flag = c.u8()?;
    let min = c.uleb()?;
    let text = match flag {
        0x01 => format!("min={min} max={}", c.uleb()?),
        0x02 | 0x03 => {
            let max = if flag == 0x03 {
                format!(" max={}", c.uleb()?)
            } else {
                String::new()
            };
            format!("min={min}{max} shared")
        }
        _ => format!("min={min}"),
    };
    Ok(text)
}

const CORE_MAGIC: &[u8; 8] = b"\0asm\x01\0\0\0";
/// 组件模型（component model）的二进制版本号。
const COMPONENT_VERSION: u32 = 0x0001_000D;

/// 取出内嵌核心模块的字节：模块条目以 ULEB128 长度开头，从魔数往前回溯长度编码即可确定边界。
fn embedded_module<'a>(d: &'a [u8], at: usize) -> &'a [u8] {
    let mut s = at - 1;
    while s > 0 && d[s - 1] & 0x80 != 0 {
        s -= 1;
    }
    let mut c = Cur { b: d, pos: s };
    if let Ok(size) = c.uleb().map(|v| v as usize) {
        if c.pos == at && size >= 8 {
            return d.get(at..at + size).unwrap_or(&d[at..]);
        }
    }
    &d[at..]
}

/// 解析一个核心模块的各节，结果并入 `info`。
fn parse_core(d: &[u8], info: &mut WasmInfo) -> Result<(), String> {
    if d.get(..8) != Some(&CORE_MAGIC[..]) {
        return Err("内嵌核心模块头无效".into());
    }
    let v = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
    // 二进制格式版本 1 即 Wasm 1.0（Wasm 2.0 沿用同一版本号）；其余按 major.minor.patch 拆分
    if info.version.is_empty() {
        info.version = if v == 1 {
            "1.0.0".to_string()
        } else {
            format!("{}.{}.{}", v >> 16, (v >> 8) & 0xFF, v & 0xFF)
        };
    }
    let mut pos = 8usize;
    while pos < d.len() {
        let id = d[pos];
        let mut head = Cur { b: d, pos: pos + 1 };
        let size = match head.uleb() {
            Ok(s) => s as usize,
            Err(e) => {
                info.warnings.push(format!("节长度损坏，已停止: {e}"));
                break;
            }
        };
        let Some(payload) = d.get(head.pos..).and_then(|x| x.get(..size)) else {
            info.warnings.push("节负载被截断，已停止".into());
            break;
        };
        pos = head.pos + size;
        let mut c = Cur { b: payload, pos: 0 };
        let parsed: Result<(), String> = (|| {
            match id {
                0 => {
                    let name = c.name()?;
                    if name == "producers" {
                        for _ in 0..c.count()? {
                            let field = c.name()?;
                            for _ in 0..c.count()? {
                                let tool = c.name()?;
                                let ver = c.name()?;
                                info.producers.push(format!("{field}: {tool} {ver}"));
                            }
                        }
                    } else {
                        info.custom_sections.push(name);
                    }
                }
                2 => {
                    for _ in 0..c.count()? {
                        let module = c.name()?;
                        let name = c.name()?;
                        let kind = c.u8()?;
                        // 紧随其后的是导入描述：类型索引 / 表 / 内存 / 全局 / 标签
                        match kind {
                            KIND_FUNC | KIND_TAG => {
                                if kind == KIND_TAG {
                                    c.u8()?;
                                }
                                c.uleb()?;
                            }
                            KIND_TABLE => {
                                c.u8()?;
                                limits(&mut c)?;
                            }
                            KIND_MEMORY => {
                                let text = limits(&mut c)?;
                                info.memory.get_or_insert(text);
                            }
                            KIND_GLOBAL => {
                                c.u8()?;
                                c.u8()?;
                                // 常量初始化表达式以 end 操作码（0x0B）收尾
                                while c.u8()? != 0x0B {}
                            }
                            _ => {}
                        }
                        info.imports.push(WasmImport {
                            module,
                            name,
                            kind: kind_name(kind),
                        });
                    }
                }
                3 => info.functions = c.count()? as usize,
                4 => info.tables = c.count()? as usize,
                5 => info.memory = Some(limits(&mut c)?),
                6 => info.globals = c.count()? as usize,
                7 => {
                    for _ in 0..c.count()? {
                        let name = c.name()?;
                        let kind = c.u8()?;
                        let index = c.uleb()?;
                        info.exports.push(WasmExport {
                            name,
                            kind: kind_name(kind),
                            index,
                        });
                    }
                }
                8 => info.start = Some(c.uleb()?),
                _ => {}
            }
            Ok(())
        })();
        if let Err(e) = parsed {
            info.warnings.push(format!("节 {id} 内容损坏，已跳过: {e}"));
        }
    }
    Ok(())
}

/// 解析 WASM 模块；组件模型文件按内嵌核心模块汇总。
pub fn parse(r: &Reader) -> Result<WasmInfo, String> {
    if r.size() > MAX_WASM_BYTES as u64 {
        return Err(format!("WASM 文件超过 {} MiB 上限", MAX_WASM_BYTES >> 20));
    }
    let d = r.read_up_to(0, MAX_WASM_BYTES)?;
    if d.get(..4) != Some(b"\0asm") {
        return Err("不是 WASM 模块（魔数不匹配）".into());
    }
    if d.len() < 8 {
        return Err("WASM 头被截断".into());
    }
    let mut info = WasmInfo {
        version: String::new(),
        imports: Vec::new(),
        exports: Vec::new(),
        custom_sections: Vec::new(),
        memory: None,
        tables: 0,
        globals: 0,
        functions: 0,
        start: None,
        producers: Vec::new(),
        warnings: Vec::new(),
    };
    let v = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
    if v != COMPONENT_VERSION {
        parse_core(&d, &mut info)?;
        return Ok(info);
    }
    info.warnings
        .push("这是 WASM 组件（component model），以下为内嵌核心模块的汇总信息".into());
    let (mut rest, mut found) = (d.as_slice(), 0usize);
    while found < 4 {
        let Some(at) = rest.windows(8).position(|w| w == CORE_MAGIC) else {
            break;
        };
        let module = embedded_module(rest, at);
        parse_core(module, &mut info)?;
        found += 1;
        rest = &rest[(at + module.len()).min(rest.len())..];
    }
    if found == 0 {
        return Err("WASM 组件内未找到核心模块".into());
    }
    Ok(info)
}
