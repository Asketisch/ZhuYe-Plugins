//! plist 解析：二进制 plist（bplist00）与 XML plist，并汇总 Apple 应用清单。
//!
//! 一切按不可信输入处理：任何偏移或长度越界即报错，嵌套深度受限，任何位置都不 panic。

use chrono::{DateTime, Duration, Utc};
use serde_json::{Map, Value, json};

/// 解析 bplist 或 XML plist 为 JSON 值。
pub fn parse_plist(buf: &[u8]) -> Result<Value, String> {
    if buf.starts_with(b"bplist00") {
        parse_binary(buf)
    } else if buf.first() == Some(&b'<') {
        parse_xml(buf)
    } else {
        Err("不是 plist 文件（既非 bplist00 也非 XML）".into())
    }
}

/// 从 Info.plist 字典提取常用字段。
pub fn apple_info(plist: &Value) -> Value {
    let obj = plist.as_object();
    let get = |k: &str| obj.and_then(|o| o.get(k)).cloned().unwrap_or(Value::Null);
    let mut url_schemes = Vec::new();
    if let Some(types) = get("CFBundleURLTypes").as_array() {
        for t in types {
            if let Some(schemes) = t.get("CFBundleURLSchemes").and_then(Value::as_array) {
                url_schemes.extend(schemes.iter().filter_map(Value::as_str).map(str::to_string));
            }
        }
    }
    let mut usage = Map::new();
    for (k, val) in obj.into_iter().flat_map(|o| o.iter()) {
        if k.ends_with("UsageDescription") {
            usage.insert(k.clone(), val.clone());
        }
    }
    let name = match get("CFBundleDisplayName") {
        Value::Null => get("CFBundleName"),
        other => other,
    };
    json!({
        "bundle_id": get("CFBundleIdentifier"),
        "name": name,
        "short_version": get("CFBundleShortVersionString"),
        "bundle_version": get("CFBundleVersion"),
        "executable": get("CFBundleExecutable"),
        "package_type": get("CFBundlePackageType"),
        "min_os": get("MinimumOSVersion"),
        "url_schemes": url_schemes,
        "usage_descriptions": usage,
        "background_modes": get("UIBackgroundModes"),
        "uses_non_exempt_encryption": get("ITSAppUsesNonExemptEncryption"),
    })
}

fn base64(bytes: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TBL[(n >> 18) as usize & 63] as char);
        out.push(TBL[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            TBL[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            TBL[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

// ───────────────────────── 二进制 plist ─────────────────────────

const MAX_DEPTH: u32 = 64;

struct Bp<'a> {
    d: &'a [u8],
    off_size: usize,
    ref_size: usize,
    n_objs: u64,
    table: usize,
}

impl Bp<'_> {
    fn be(&self, off: usize, len: usize) -> Result<u64, String> {
        let b = self
            .d
            .get(off..)
            .and_then(|x| x.get(..len))
            .ok_or_else(|| format!("bplist 偏移 {off} 长度 {len} 越界"))?;
        Ok(b.iter().fold(0u64, |acc, &c| (acc << 8) | u64::from(c)))
    }

    fn obj_off(&self, idx: u64) -> Result<usize, String> {
        if idx >= self.n_objs {
            return Err(format!("bplist 对象引用 {idx} 越界"));
        }
        Ok(self.be(self.table + idx as usize * self.off_size, self.off_size)? as usize)
    }

    /// 容器 / 字符串 / 数据的长度：低 4 位为 0xF 时长度存放在紧随其后的整数值里。
    fn count(&self, off: usize, n: u8) -> Result<(usize, u64), String> {
        if n != 0x0F {
            return Ok((off + 1, u64::from(n)));
        }
        let marker = *self.d.get(off + 1).ok_or("bplist 长度占位越界")?;
        if marker >> 4 != 0x1 || marker & 0x0F > 3 {
            return Err("bplist 扩展长度不是整数值".into());
        }
        let len = 1usize << (marker & 0x0F);
        Ok((off + 2 + len, self.be(off + 2, len)?))
    }

    fn read_ref(&self, at: usize) -> Result<u64, String> {
        self.be(at, self.ref_size)
    }

    fn value(&self, idx: u64, depth: u32) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("bplist 嵌套过深".into());
        }
        let off = self.obj_off(idx)?;
        let marker = *self.d.get(off).ok_or("bplist 对象偏移越界")?;
        let (kind, n) = (marker >> 4, marker & 0x0F);
        match kind {
            0x0 => Ok(match n {
                0x8 => json!(false),
                0x9 => json!(true),
                _ => Value::Null,
            }),
            0x1 => {
                let len = 1usize << n;
                if len > 8 {
                    // 128 位整数：仅高 64 位为 0 时可表示为数值
                    let (hi, lo) = (self.be(off + 1, 8)?, self.be(off + 9, 8)?);
                    return Ok(if hi == 0 {
                        json!(lo)
                    } else {
                        json!(format!("{hi:016x}{lo:016x}"))
                    });
                }
                let v = self.be(off + 1, len)?;
                // 1 / 2 / 4 字节整数按补码存储
                let bits = len * 8;
                let signed = if len < 8 && v >> (bits - 1) & 1 == 1 {
                    v as i64 - (1i64 << bits)
                } else {
                    v as i64
                };
                Ok(json!(signed))
            }
            0x2 => match n {
                2 => Ok(json!(f32::from_bits(self.be(off + 1, 4)? as u32))),
                3 => Ok(json!(f64::from_bits(self.be(off + 1, 8)?))),
                _ => Err(format!("bplist 实数长度 2^{n} 不受支持")),
            },
            0x3 => {
                let secs = f64::from_bits(self.be(off + 1, 8)?);
                let base = DateTime::parse_from_rfc3339("2001-01-01T00:00:00Z")
                    .map_err(|e| e.to_string())?;
                let t = base.with_timezone(&Utc) + Duration::milliseconds((secs * 1000.0) as i64);
                Ok(json!(t.format("%Y-%m-%dT%H:%M:%SZ").to_string()))
            }
            0x4 => {
                let (payload, count) = self.count(off, n)?;
                let end = payload
                    .checked_add(count as usize)
                    .ok_or("bplist 数据长度溢出")?;
                let data = self.d.get(payload..end).ok_or("bplist 数据负载越界")?;
                Ok(json!(format!("base64:{}", base64(data))))
            }
            0x5 | 0x6 => {
                let (payload, count) = self.count(off, n)?;
                let wide = kind == 0x6;
                let bytes = count
                    .checked_mul(if wide { 2 } else { 1 })
                    .ok_or("bplist 字符串长度溢出")? as usize;
                let end = payload.checked_add(bytes).ok_or("bplist 字符串长度溢出")?;
                let raw = self.d.get(payload..end).ok_or("bplist 字符串负载越界")?;
                Ok(if wide {
                    let units: Vec<u16> = raw
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_be_bytes(*c))
                        .collect();
                    json!(String::from_utf16_lossy(&units))
                } else {
                    json!(String::from_utf8_lossy(raw))
                })
            }
            0x8 => Ok(json!(self.be(off + 1, n as usize + 1)?)),
            0xA..=0xC => {
                let (payload, count) = self.count(off, n)?;
                let mut items = Vec::new();
                for i in 0..count.min(100_000) {
                    items.push(self.value(
                        self.read_ref(payload + i as usize * self.ref_size)?,
                        depth + 1,
                    )?);
                }
                Ok(Value::Array(items))
            }
            0xD => {
                let (payload, count) = self.count(off, n)?;
                let mut map = Map::new();
                let values = payload + count as usize * self.ref_size;
                for i in 0..count.min(100_000) {
                    let key = match self.value(
                        self.read_ref(payload + i as usize * self.ref_size)?,
                        depth + 1,
                    )? {
                        Value::String(s) => s,
                        other => other.to_string(),
                    };
                    let val = self.value(
                        self.read_ref(values + i as usize * self.ref_size)?,
                        depth + 1,
                    )?;
                    map.insert(key, val);
                }
                Ok(Value::Object(map))
            }
            _ => Err(format!("未知 bplist 对象标记 0x{marker:02x}")),
        }
    }
}

fn parse_binary(buf: &[u8]) -> Result<Value, String> {
    if buf.len() < 8 + 32 {
        return Err("bplist 头或尾部不足 40 字节".into());
    }
    let (off_size, ref_size) = (buf[buf.len() - 26], buf[buf.len() - 25]);
    let be = |off: usize| -> Result<u64, String> {
        buf.get(off..off + 8)
            .map(|b| b.iter().fold(0u64, |acc, &c| (acc << 8) | u64::from(c)))
            .ok_or_else(|| "bplist 尾部越界".to_string())
    };
    let n_objs = be(buf.len() - 24)?;
    let top = be(buf.len() - 16)?;
    let table = be(buf.len() - 8)?;
    if !(1..=8).contains(&off_size) || !(1..=8).contains(&ref_size) {
        return Err("bplist 尾部的偏移 / 引用宽度无效".into());
    }
    let bp = Bp {
        d: buf,
        off_size: off_size as usize,
        ref_size: ref_size as usize,
        n_objs,
        table: table as usize,
    };
    if top >= n_objs {
        return Err("bplist 根对象引用越界".into());
    }
    bp.value(top, 0)
}

// ───────────────────────── XML plist ─────────────────────────

fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match tail.find(';') {
            Some(end) => {
                let ent = &tail[1..end];
                let decoded = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32),
                    _ if ent.starts_with('#') => {
                        ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                match decoded {
                    Some(c) => {
                        out.push(c);
                        rest = &tail[end + 1..];
                    }
                    None => {
                        out.push('&');
                        rest = &tail[1..];
                    }
                }
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

enum Tok {
    Open(String),
    Close(String),
    Empty(String),
    Text(String),
}

/// 找到开始标签的收尾 `>`（跳过属性值里的引号）。
fn tag_end(s: &str) -> Result<usize, String> {
    let bytes = s.as_bytes();
    let mut quote = 0u8;
    for (i, &c) in bytes.iter().enumerate().skip(1) {
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            return Ok(i);
        }
    }
    Err("XML 标签未闭合".into())
}

fn tokenize_xml(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let (mut i, mut out) = (0usize, Vec::new());
    while i < b.len() {
        if b[i] == b'<' {
            if s[i..].starts_with("<!--") {
                i = s[i + 4..]
                    .find("-->")
                    .map(|p| i + 4 + p + 3)
                    .ok_or("XML 注释未闭合")?;
            } else if s[i..].starts_with("<![CDATA[") {
                let end = s[i + 9..].find("]]>").ok_or("XML CDATA 未闭合")?;
                out.push(Tok::Text(s[i + 9..i + 9 + end].to_string()));
                i += 9 + end + 3;
            } else if b.get(i + 1).is_some_and(|c| *c == b'?' || *c == b'!') {
                i = s[i..]
                    .find('>')
                    .map(|p| i + p + 1)
                    .ok_or("XML 声明未闭合")?;
            } else if b.get(i + 1) == Some(&b'/') {
                let end = s[i..].find('>').ok_or("XML 结束标签未闭合")?;
                out.push(Tok::Close(s[i + 2..i + end].trim().to_string()));
                i += end + 1;
            } else {
                let end = tag_end(&s[i..])?;
                let inner = &s[i + 1..i + end];
                let (inner, empty) = inner
                    .strip_suffix('/')
                    .map_or((inner, false), |x| (x, true));
                let name = inner.split_whitespace().next().unwrap_or("");
                if name.is_empty() {
                    return Err("XML 标签名缺失".into());
                }
                out.push(if empty {
                    Tok::Empty(name.to_string())
                } else {
                    Tok::Open(name.to_string())
                });
                i += end + 1;
            }
        } else {
            let end = s[i..].find('<').unwrap_or(s.len() - i);
            let text = decode_entities(&s[i..i + end]);
            if !text.trim().is_empty() {
                out.push(Tok::Text(text));
            }
            i += end;
        }
    }
    Ok(out)
}

/// 读取一个叶子元素的文本并消费其结束标签。
fn leaf_text(tokens: &[Tok], pos: &mut usize, name: &str) -> Result<String, String> {
    let mut text = String::new();
    loop {
        match tokens.get(*pos) {
            Some(Tok::Text(t)) => {
                text.push_str(t);
                *pos += 1;
            }
            Some(Tok::Close(n)) if n == name => {
                *pos += 1;
                return Ok(text);
            }
            _ => return Err(format!("XML 元素 <{name}> 未正确闭合")),
        }
    }
}

/// 解析一个元素，返回 `(标签名, 值)`。
fn build_xml(tokens: &[Tok], pos: &mut usize, depth: u32) -> Result<(String, Value), String> {
    if depth > MAX_DEPTH {
        return Err("XML plist 嵌套过深".into());
    }
    let (name, empty) = match tokens.get(*pos) {
        Some(Tok::Open(n)) => (n.clone(), false),
        Some(Tok::Empty(n)) => (n.clone(), true),
        _ => return Err("XML 意外结束，期望元素".into()),
    };
    *pos += 1;
    if empty {
        return Ok((name.clone(), leaf_value(&name, "")));
    }
    let value = match name.as_str() {
        "plist" => {
            while matches!(tokens.get(*pos), Some(Tok::Text(_))) {
                *pos += 1;
            }
            let (_, v) = build_xml(tokens, pos, depth + 1)?;
            while matches!(tokens.get(*pos), Some(Tok::Text(_))) {
                *pos += 1;
            }
            if !matches!(tokens.get(*pos), Some(Tok::Close(n)) if n == "plist") {
                return Err("XML <plist> 未闭合".into());
            }
            *pos += 1;
            v
        }
        "dict" => {
            let mut map = Map::new();
            let mut key = String::new();
            loop {
                match tokens.get(*pos) {
                    Some(Tok::Text(_)) => *pos += 1,
                    Some(Tok::Close(n)) if n == "dict" => {
                        *pos += 1;
                        break;
                    }
                    Some(_) => {
                        let (tag, v) = build_xml(tokens, pos, depth + 1)?;
                        if tag == "key" {
                            key = v.as_str().unwrap_or_default().to_string();
                        } else {
                            map.insert(std::mem::take(&mut key), v);
                        }
                    }
                    None => return Err("XML <dict> 未闭合".into()),
                }
            }
            Value::Object(map)
        }
        "array" => {
            let mut items = Vec::new();
            loop {
                match tokens.get(*pos) {
                    Some(Tok::Text(_)) => *pos += 1,
                    Some(Tok::Close(n)) if n == "array" => {
                        *pos += 1;
                        break;
                    }
                    Some(_) => items.push(build_xml(tokens, pos, depth + 1)?.1),
                    None => return Err("XML <array> 未闭合".into()),
                }
            }
            Value::Array(items)
        }
        other => leaf_value(other, &leaf_text(tokens, pos, other)?),
    };
    Ok((name, value))
}

/// 把叶子标签与其文本转换为 JSON 值。
fn leaf_value(tag: &str, text: &str) -> Value {
    let t = text.trim();
    match tag {
        "true" => json!(true),
        "false" => json!(false),
        "integer" => t
            .parse::<i64>()
            .map(|v| json!(v))
            .or_else(|_| t.parse::<u64>().map(|v| json!(v)))
            .unwrap_or_else(|_| json!(t)),
        "real" => t
            .parse::<f64>()
            .map(|v| json!(v))
            .unwrap_or_else(|_| json!(t)),
        "data" => json!(t.split_whitespace().collect::<String>()),
        _ => json!(text),
    }
}

fn parse_xml(buf: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(buf).map_err(|_| "XML plist 不是合法 UTF-8".to_string())?;
    let tokens = tokenize_xml(text)?;
    let mut pos = 0usize;
    while matches!(tokens.get(pos), Some(Tok::Text(_))) {
        pos += 1;
    }
    match build_xml(&tokens, &mut pos, 0)? {
        (name, v) if name == "plist" => Ok(v),
        _ => Err("XML plist 缺少 <plist> 根元素".into()),
    }
}
