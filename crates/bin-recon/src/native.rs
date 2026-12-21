//! 原生可执行格式解析：ELF / PE / Mach-O / WASM。

pub mod elf;
pub mod macho;
pub mod pe;
pub mod wasm;

use serde_json::Value;

use crate::identify::{Kind, kind_label, sniff};
use crate::reader::Reader;

/// 按文件头自动选择解析器，返回 `(类型, 完整信息)`。
pub fn parse_native(r: &Reader) -> Result<(Kind, Value), String> {
    // 多读一些：PE 的签名位置由 DOS 头里的 e_lfanew 给出
    let kind = sniff(&r.read_up_to(0, 64 << 10)?);
    fn to_value<T: serde::Serialize>(v: T) -> Result<Value, String> {
        serde_json::to_value(v).map_err(|e| e.to_string())
    }
    Ok(match kind {
        Kind::Elf => (kind, to_value(elf::parse(r)?)?),
        Kind::Pe => (kind, to_value(pe::parse(r)?)?),
        Kind::Macho | Kind::MachoFat => (kind, to_value(macho::parse(r)?)?),
        Kind::Wasm => (kind, to_value(wasm::parse(r)?)?),
        other => return Err(format!("{} 不是受支持的原生可执行格式", kind_label(other))),
    })
}
