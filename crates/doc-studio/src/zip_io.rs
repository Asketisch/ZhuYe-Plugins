//! 纯 Rust ZIP Central Directory 读写器（带 ZIP 炸弹体积与条目数守卫）。

use std::collections::BTreeMap;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

const MAX_ENTRY_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 96 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;

fn le_u16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// 读取 ZIP 归档中全部条目（路径规范化为 `/` 分隔）。
pub fn read_zip_map(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
    const LFH_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

    if bytes.len() < 22 {
        return Err("文件过小，不是合法 ZIP/OOXML 归档".to_string());
    }
    let search_start = bytes.len().saturating_sub(65535 + 22);
    let eocd_off = (search_start..=bytes.len() - 22)
        .rev()
        .find(|&i| bytes[i..i + 4] == EOCD_SIG)
        .ok_or_else(|| "未找到 ZIP End-of-Central-Directory".to_string())?;

    let cd_size = le_u32(&bytes[eocd_off + 12..eocd_off + 16]) as usize;
    let cd_offset = le_u32(&bytes[eocd_off + 16..eocd_off + 20]) as usize;
    if cd_offset.saturating_add(cd_size) > bytes.len() {
        return Err("ZIP Central Directory 越界".to_string());
    }

    let mut map = BTreeMap::new();
    let mut pos = cd_offset;
    let cd_end = cd_offset + cd_size;
    let mut total_uncompressed = 0usize;

    while pos + 46 <= cd_end {
        if bytes[pos..pos + 4] != CD_SIG {
            break;
        }
        if map.len() >= MAX_ENTRIES {
            return Err("ZIP 条目数超过安全上限".to_string());
        }
        let method = le_u16(&bytes[pos + 10..pos + 12]);
        let comp_size = le_u32(&bytes[pos + 20..pos + 24]) as usize;
        let name_len = le_u16(&bytes[pos + 28..pos + 30]) as usize;
        let extra_len = le_u16(&bytes[pos + 30..pos + 32]) as usize;
        let comment_len = le_u16(&bytes[pos + 32..pos + 34]) as usize;
        let local_off = le_u32(&bytes[pos + 42..pos + 46]) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        if name_end > cd_end {
            break;
        }
        let raw_name = String::from_utf8_lossy(&bytes[name_start..name_end]).replace('\\', "/");
        pos = name_end + extra_len + comment_len;

        if raw_name.ends_with('/') {
            continue;
        }
        if local_off + 30 > bytes.len() || bytes[local_off..local_off + 4] != LFH_SIG {
            return Err(format!("ZIP 条目 `{raw_name}` Local Header 无效"));
        }
        let l_name_len = le_u16(&bytes[local_off + 26..local_off + 28]) as usize;
        let l_extra_len = le_u16(&bytes[local_off + 28..local_off + 30]) as usize;
        let data_start = local_off + 30 + l_name_len + l_extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > bytes.len() {
            return Err(format!("ZIP 条目 `{raw_name}` 数据段越界"));
        }
        let payload = &bytes[data_start..data_end];

        let raw_data = match method {
            0 => {
                if payload.len() > MAX_ENTRY_BYTES {
                    return Err(format!("条目 `{raw_name}` 超过单文件大小上限"));
                }
                payload.to_vec()
            }
            8 => read_deflate_bounded(payload, &raw_name)?,
            other => {
                return Err(format!(
                    "条目 `{raw_name}` 使用不支持的 ZIP 压缩方式 {other}"
                ));
            }
        };
        total_uncompressed = total_uncompressed.saturating_add(raw_data.len());
        if total_uncompressed > MAX_TOTAL_BYTES {
            return Err("ZIP 解压总体积超过安全上限".to_string());
        }
        map.insert(raw_name, raw_data);
    }
    Ok(map)
}

fn read_deflate_bounded(payload: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let mut dec = DeflateDecoder::new(payload);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = dec
            .read(&mut buf)
            .map_err(|e| format!("解压 ZIP 条目 `{name}` 失败: {e}"))?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > MAX_ENTRY_BYTES {
            return Err(format!("条目 `{name}` 解压后超过上限"));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// 将 `(相对路径, 字节)` 列表打包为标准 Deflate ZIP 字节流。
pub fn write_zip_entries(entries: &[(&str, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut cd = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len =
            u16::try_from(name_bytes.len()).map_err(|_| format!("ZIP 条目名过长: {name}"))?;
        let crc = crc32fast::hash(data);
        let uncomp_len = u32::try_from(data.len()).map_err(|_| format!("ZIP 条目过大: {name}"))?;

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)
            .map_err(|e| format!("压缩 ZIP 条目 `{name}` 失败: {e}"))?;
        let compressed = enc
            .finish()
            .map_err(|e| format!("完成压缩 ZIP 条目 `{name}` 失败: {e}"))?;

        let (method, payload) = if compressed.len() < data.len() {
            (8u16, compressed)
        } else {
            (0u16, data.clone())
        };
        let comp_len =
            u32::try_from(payload.len()).map_err(|_| format!("ZIP 压缩条目过大: {name}"))?;
        let local_offset =
            u32::try_from(out.len()).map_err(|_| "ZIP 归档总大小超过 4GiB 限制".to_string())?;

        // Local File Header (30 bytes + name)
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central Directory Header (46 bytes + name)
        cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        cd.extend_from_slice(&20u16.to_le_bytes()); // version made by
        cd.extend_from_slice(&20u16.to_le_bytes()); // version needed
        cd.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0x5421u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&comp_len.to_le_bytes());
        cd.extend_from_slice(&uncomp_len.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes()); // extra
        cd.extend_from_slice(&0u16.to_le_bytes()); // comment
        cd.extend_from_slice(&0u16.to_le_bytes()); // disk number
        cd.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        cd.extend_from_slice(&0u32.to_le_bytes()); // external attr
        cd.extend_from_slice(&local_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = u32::try_from(out.len()).map_err(|_| "ZIP 偏移超出 u32".to_string())?;
    let cd_size = u32::try_from(cd.len()).map_err(|_| "Central Directory 超出 u32".to_string())?;
    let count = u16::try_from(entries.len()).map_err(|_| "ZIP 条目数超出 u16".to_string())?;

    out.extend_from_slice(&cd);
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}
