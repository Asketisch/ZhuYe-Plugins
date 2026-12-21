//! Android 二进制 XML（ResXML）解析：字符串池、资源映射与元素事件，并汇总为 AndroidManifest 摘要。
//!
//! 一切按不可信输入处理：块头、字符串池与属性表越界即报错，任何位置都不 panic。

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::reader::Bytes;

/// 元素属性。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct XmlAttr {
    pub name: String,
    pub value: String,
}

/// 元素开始 / 结束事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlEvent {
    Start { name: String, attrs: Vec<XmlAttr> },
    End,
}

const CHUNK_STRING_POOL: u16 = 0x0001;
const CHUNK_START_NAMESPACE: u16 = 0x0100;
const CHUNK_START_ELEMENT: u16 = 0x0102;
const CHUNK_END_ELEMENT: u16 = 0x0103;

const NO_INDEX: u32 = 0xFFFF_FFFF;
const TYPE_STRING: u8 = 0x03;
const TYPE_INT_DEC: u8 = 0x10;
const TYPE_INT_HEX: u8 = 0x11;
const TYPE_BOOLEAN: u8 = 0x12;
const TYPE_REFERENCE: u8 = 0x01;
const TYPE_FLOAT: u8 = 0x04;

const MAX_ATTRS: usize = 512;

fn pool_get(pool: &[String], idx: u32) -> String {
    usize::try_from(idx)
        .ok()
        .and_then(|i| pool.get(i))
        .cloned()
        .unwrap_or_default()
}

/// UTF-8 字符串池的长度前缀：高位为 1 时占用两个字节。
fn read_len8(b: Bytes, p: &mut usize) -> Result<usize, String> {
    let v = b.u8(*p)? as usize;
    *p += 1;
    if v & 0x80 != 0 {
        let ext = b.u8(*p)? as usize;
        *p += 1;
        return Ok(((v & 0x7F) << 8) | ext);
    }
    Ok(v)
}

/// 读取 ResXML 字符串池（UTF-8 / UTF-16 两种编码，长度前缀可扩展）。
fn read_string_pool(b: Bytes, off: usize) -> Result<Vec<String>, String> {
    let (hdr_size, count, flags, strings_start) = (
        b.u16(off + 2)? as usize,
        b.u32(off + 8)?,
        b.u32(off + 16)?,
        b.u32(off + 20)? as usize,
    );
    if count > 200_000 {
        return Err(format!("字符串池条目数 {count} 超出上限"));
    }
    let base = off + strings_start;
    let mut out = Vec::new();
    for i in 0..count as usize {
        let at = base + b.u32(off + hdr_size + i * 4)? as usize;
        let s = if flags & 0x100 != 0 {
            // [字符数][字节数][字节][NUL]
            let mut p = at;
            read_len8(b, &mut p)?;
            let nbytes = read_len8(b, &mut p)?;
            String::from_utf8_lossy(b.slice(p, nbytes)?).into_owned()
        } else {
            // [码元数][UTF-16LE 码元][NUL]；码元数高位为 1 时占用两个码元
            let units = b.u16(at)?;
            let (n, p) = if units & 0x8000 != 0 {
                (
                    ((units & 0x7FFF) as usize) << 16 | b.u16(at + 2)? as usize,
                    at + 4,
                )
            } else {
                (units as usize, at + 2)
            };
            let raw = b.slice(p, n.checked_mul(2).ok_or("字符串长度溢出")?)?;
            let u16s: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&u16s)
        };
        out.push(s);
    }
    Ok(out)
}

/// 解析二进制 XML（UTF-8 / UTF-16 字符串池）。
pub fn parse_binary_xml(buf: &[u8]) -> Result<Vec<XmlEvent>, String> {
    let b = Bytes::le(buf);
    if b.len() < 8 || b.u16(0)? != 0x0003 {
        return Err("不是二进制 Android XML（ResXML）".into());
    }
    let end = (b.u32(4)? as usize).min(buf.len());
    let mut off = b.u16(2)? as usize;
    let (mut pool, mut prefixes) = (Vec::new(), Vec::new());
    let mut events = Vec::new();
    while off + 8 <= end {
        let (typ, size) = (b.u16(off)?, b.u32(off + 4)? as usize);
        if size < 8 || off + size > end {
            return Err(format!("ResXML 块 offset={off} 长度 {size} 越界"));
        }
        match typ {
            CHUNK_STRING_POOL => pool = read_string_pool(b, off)?,
            CHUNK_START_NAMESPACE => {
                let (prefix, uri) = (b.u32(off + 16)?, b.u32(off + 20)?);
                prefixes.push((uri, pool_get(&pool, prefix)));
            }
            CHUNK_START_ELEMENT => {
                let hdr = off + 16;
                let name_idx = b.u32(hdr + 4)?;
                let (attr_start, attr_size, attr_count) = (
                    b.u16(hdr + 8)? as usize,
                    b.u16(hdr + 10)? as usize,
                    b.u16(hdr + 12)? as usize,
                );
                if attr_size < 20 || attr_count > MAX_ATTRS {
                    return Err(format!(
                        "属性表尺寸异常: size={attr_size} count={attr_count}"
                    ));
                }
                let mut attrs = Vec::new();
                for i in 0..attr_count {
                    let a = hdr + attr_start + i * attr_size;
                    let (ns, name, raw) = (b.u32(a)?, b.u32(a + 4)?, b.u32(a + 8)?);
                    let (data_type, data) = (b.u8(a + 15)?, b.u32(a + 16)?);
                    let base = pool_get(&pool, name);
                    let attr_name = match prefixes.iter().find(|(uri, _)| *uri == ns) {
                        Some((_, prefix)) if ns != NO_INDEX && !prefix.is_empty() => {
                            format!("{prefix}:{base}")
                        }
                        _ => base,
                    };
                    let value = if raw != NO_INDEX {
                        pool_get(&pool, raw)
                    } else {
                        match data_type {
                            TYPE_STRING => pool_get(&pool, data),
                            TYPE_INT_DEC => (data as i32).to_string(),
                            TYPE_INT_HEX => format!("0x{data:x}"),
                            TYPE_BOOLEAN => {
                                if data == 0 {
                                    "false".into()
                                } else {
                                    "true".into()
                                }
                            }
                            TYPE_FLOAT => f32::from_bits(data).to_string(),
                            TYPE_REFERENCE => format!("@0x{data:08x}"),
                            _ => format!("0x{data:08x}"),
                        }
                    };
                    attrs.push(XmlAttr {
                        name: attr_name,
                        value,
                    });
                }
                events.push(XmlEvent::Start {
                    name: pool_get(&pool, name_idx),
                    attrs,
                });
            }
            CHUNK_END_ELEMENT => events.push(XmlEvent::End),
            _ => {}
        }
        off += size;
    }
    Ok(events)
}

/// 解析文本 XML（容错的标签 / 属性扫描）。
pub fn parse_text_xml(buf: &[u8]) -> Result<Vec<XmlEvent>, String> {
    let text = std::str::from_utf8(buf).map_err(|_| "文本 XML 不是合法 UTF-8".to_string())?;
    let mut events = Vec::new();
    let mut rest = text;
    let mut open = 0usize;
    // 文本节点不产生事件；只跟踪未闭合的元素，结束时补齐 End
    while let Some(at) = rest.find('<') {
        let tail = &rest[at..];
        if tail.starts_with("<!--") {
            rest = tail.split_once("-->").map_or("", |(_, r)| r);
            continue;
        }
        if tail.starts_with("<?") || tail.starts_with("<!") {
            rest = &tail[tail.find('>').map_or(tail.len(), |p| p + 1)..];
            continue;
        }
        if let Some(name) = tail.strip_prefix("</") {
            let name = name.split('>').next().unwrap_or("").trim();
            if !name.is_empty() {
                events.push(XmlEvent::End);
                open = open.saturating_sub(1);
            }
            rest = &tail[tail.find('>').map_or(tail.len(), |p| p + 1)..];
            continue;
        }
        let Some(end) = tag_end(tail) else {
            return Err("文本 XML 标签未闭合".into());
        };
        let inner = &tail[1..end];
        let (inner, self_closing) = inner
            .strip_suffix('/')
            .map_or((inner, false), |x| (x, true));
        let mut parts = inner.split_whitespace();
        let name = parts.next().unwrap_or("");
        if name.is_empty() {
            return Err("文本 XML 标签名缺失".into());
        }
        let attrs = scan_attrs(inner[name.len()..].trim_start())?;
        events.push(XmlEvent::Start {
            name: name.to_string(),
            attrs,
        });
        if self_closing {
            events.push(XmlEvent::End);
        } else {
            open += 1;
        }
        rest = &tail[end + 1..];
    }
    for _ in 0..open {
        events.push(XmlEvent::End);
    }
    Ok(events)
}

/// 找到开始标签的收尾 `>`（跳过属性值里的引号）。
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = 0u8;
    for (i, c) in s.bytes().enumerate().skip(1) {
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            return Some(i);
        }
    }
    None
}

fn decode_entities(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 扫描标签内的 `key="value"` / `key='value'` 属性。
fn scan_attrs(s: &str) -> Result<Vec<XmlAttr>, String> {
    let mut attrs = Vec::new();
    let mut rest = s;
    while !rest.trim().is_empty() {
        let trimmed = rest.trim_start();
        let eq = trimmed
            .find('=')
            .ok_or_else(|| format!("文本 XML 属性缺少等号: {trimmed}"))?;
        let name = trimmed[..eq].trim();
        let after = trimmed[eq + 1..].trim_start();
        let quote = after
            .as_bytes()
            .first()
            .copied()
            .ok_or("文本 XML 属性值缺失")?;
        if quote != b'"' && quote != b'\'' {
            return Err("文本 XML 属性值未加引号".into());
        }
        let body = &after[1..];
        let end = body.find(quote as char).ok_or("文本 XML 属性值未闭合")?;
        attrs.push(XmlAttr {
            name: name.to_string(),
            value: decode_entities(&body[..end]),
        });
        rest = &body[end + 1..];
    }
    Ok(attrs)
}

/// 取属性值：同时接受带与不带 `android:` 前缀的名字。
fn attr<'a>(attrs: &'a [XmlAttr], name: &str) -> Option<&'a str> {
    let prefixed = format!("android:{name}");
    attrs
        .iter()
        .find(|a| a.name == prefixed)
        .or_else(|| attrs.iter().find(|a| a.name == name))
        .map(|a| a.value.as_str())
}

fn as_bool(v: Option<&str>) -> Value {
    match v {
        Some("true") => json!(true),
        Some("false") => json!(false),
        other => other.map_or(Value::Null, |s| json!(s)),
    }
}

const COMPONENTS: &[&str] = &[
    "activity",
    "activity-alias",
    "service",
    "receiver",
    "provider",
];

/// 把清单事件流汇总为结构化摘要。
pub fn android_manifest(events: &[XmlEvent]) -> Value {
    let mut m = Map::new();
    let mut permissions = Vec::new();
    let mut app = Map::new();
    let mut components: Vec<Value> = Vec::new();
    let (mut depth, mut in_app) = (0usize, false);
    let mut component: Option<Map<String, Value>> = None;
    let mut filter: Option<Map<String, Value>> = None;
    for ev in events {
        match ev {
            XmlEvent::Start { name, attrs } => {
                match (depth, name.as_str()) {
                    (0, "manifest") => {
                        m.insert(
                            "package".into(),
                            attr(attrs, "package").map_or(Value::Null, |v| json!(v)),
                        );
                        m.insert(
                            "version_code".into(),
                            attr(attrs, "versionCode")
                                .and_then(|v| v.parse::<u64>().ok())
                                .map_or(Value::Null, |v| json!(v)),
                        );
                        m.insert(
                            "version_name".into(),
                            attr(attrs, "versionName").map_or(Value::Null, |v| json!(v)),
                        );
                        m.insert(
                            "compile_sdk".into(),
                            attr(attrs, "compileSdkVersion").map_or(Value::Null, |v| json!(v)),
                        );
                    }
                    (1, "uses-sdk") => {
                        for (key, src) in [
                            ("min_sdk", "minSdkVersion"),
                            ("target_sdk", "targetSdkVersion"),
                            ("max_sdk", "maxSdkVersion"),
                        ] {
                            m.insert(
                                key.into(),
                                attr(attrs, src).map_or(Value::Null, |v| json!(v)),
                            );
                        }
                    }
                    (1, kind) if kind.starts_with("uses-permission") => {
                        if let Some(p) = attr(attrs, "name") {
                            permissions.push(json!(p));
                        }
                    }
                    (1, "application") => {
                        in_app = true;
                        for key in [
                            "name",
                            "label",
                            "allow_backup",
                            "debuggable",
                            "uses_cleartext_traffic",
                            "network_security_config",
                            "theme",
                            "request_legacy_external_storage",
                            "extract_native_libs",
                            "test_only",
                            "hardware_accelerated",
                        ] {
                            if let Some(v) = attr(attrs, key) {
                                app.insert(key.into(), as_bool(Some(v)));
                            }
                        }
                    }
                    (2, kind) if in_app && COMPONENTS.contains(&kind) => {
                        let mut c = Map::new();
                        c.insert("kind".into(), json!(kind));
                        for key in [
                            "name",
                            "permission",
                            "process",
                            "authorities",
                            "target_activity",
                        ] {
                            if let Some(v) = attr(attrs, key) {
                                c.insert(key.into(), json!(v));
                            }
                        }
                        for key in ["exported", "enabled"] {
                            if let Some(v) = attr(attrs, key) {
                                c.insert(key.into(), as_bool(Some(v)));
                            }
                        }
                        component = Some(c);
                    }
                    (3, "intent-filter") if component.is_some() => {
                        let mut f = Map::new();
                        for key in ["actions", "categories", "data"] {
                            f.insert(key.into(), json!([]));
                        }
                        if let Some(v) = attr(attrs, "priority") {
                            f.insert("priority".into(), json!(v));
                        }
                        filter = Some(f);
                    }
                    (4, kind) if filter.is_some() => {
                        let f = filter.as_mut().expect("已检查");
                        match kind {
                            "action" | "category" => {
                                let key = if kind == "action" {
                                    "actions"
                                } else {
                                    "categories"
                                };
                                if let Some(v) = attr(attrs, "name") {
                                    if let Some(a) = f.get_mut(key).and_then(Value::as_array_mut) {
                                        a.push(json!(v));
                                    }
                                }
                            }
                            "data" => {
                                let mut d = Map::new();
                                for key in [
                                    "scheme",
                                    "host",
                                    "port",
                                    "path",
                                    "pathPrefix",
                                    "pathPattern",
                                    "mimeType",
                                ] {
                                    if let Some(v) = attr(attrs, key) {
                                        d.insert(key.into(), json!(v));
                                    }
                                }
                                if let Some(a) = f.get_mut("data").and_then(Value::as_array_mut) {
                                    a.push(Value::Object(d));
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                depth += 1;
            }
            XmlEvent::End => {
                depth = depth.saturating_sub(1);
                match depth {
                    3 => {
                        if let (Some(c), Some(f)) = (component.as_mut(), filter.take()) {
                            if let Some(a) = c
                                .entry("intent_filters")
                                .or_insert_with(|| json!([]))
                                .as_array_mut()
                            {
                                a.push(Value::Object(f));
                            }
                        }
                    }
                    2 => components.extend(component.take().map(Value::Object)),
                    1 if in_app => in_app = false,
                    _ => {}
                }
            }
        }
    }
    m.insert("permissions".into(), Value::Array(permissions));
    m.insert("application".into(), Value::Object(app));
    m.insert("components".into(), Value::Array(components));
    Value::Object(m)
}
