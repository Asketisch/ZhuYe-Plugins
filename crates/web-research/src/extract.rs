//! 纯 Rust 正文提取（HTML→Markdown）、RSS/Atom/Sitemap/`llms.txt` 解析、YouTube 字幕解析与 PDF 结构化检查。

use std::io::Read;
use std::sync::LazyLock;

use flate2::read::ZlibDecoder;
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use serde_json::{Value, json};

static STRIP_BLOCK_RES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        "script", "style", "noscript", "svg", "nav", "footer", "aside", "iframe", "form",
    ]
    .into_iter()
    .map(|tag| Regex::new(&format!(r"(?is)<{tag}\b[^>]*>.*?</{tag}>")).expect("strip block regex"))
    .collect()
});
static TITLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("title regex"));
static HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h([1-6])[^>]*>(.*?)</h[1-6]>").expect("heading regex"));
static LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a[^>]+href=["']([^"']+)["'][^>]*>(.*?)</a>"#).expect("link regex")
});
static PRE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<pre[^>]*>(.*?)</pre>").expect("pre regex"));
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").expect("tag regex"));
static MULTI_NL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n{3,}").expect("multi nl regex"));
static CAPTION_TRACKS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""captionTracks"\s*:\s*(\[.*?\])\s*,\s*""#).expect("captionTracks regex")
});
static PDF_STR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(([^()\\]*(?:\\.[^()\\]*)*)\)").expect("pdf str regex"));
static PDF_COUNT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/Type\s*/Pages\b[^>]*?/Count\s+(\d+)").expect("pdf count regex"));

/// 去除导航/脚本/页脚等模板噪音并将 HTML 转为整洁 Markdown。
pub fn html_to_clean_markdown(html: &str, focus_keyword: Option<&str>) -> (String, String) {
    let title = TITLE_RE
        .captures(html)
        .map(|c| decode_entities(TAG_RE.replace_all(&c[1], "").trim()))
        .unwrap_or_default();

    let mut s = html.to_string();
    for re in STRIP_BLOCK_RES.iter() {
        s = re.replace_all(&s, "\n").into_owned();
    }
    s = PRE_RE
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let code = decode_entities(&TAG_RE.replace_all(&caps[1], ""));
            format!("\n```\n{}\n```\n", code.trim())
        })
        .into_owned();
    s = HEADING_RE
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let level = caps[1].parse::<usize>().unwrap_or(2).clamp(1, 6);
            let txt = decode_entities(TAG_RE.replace_all(&caps[2], "").trim());
            format!("\n{} {txt}\n\n", "#".repeat(level))
        })
        .into_owned();
    s = LINK_RE
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let href = caps[1].trim();
            let txt = decode_entities(TAG_RE.replace_all(&caps[2], "").trim());
            if txt.is_empty() || href.starts_with("javascript:") {
                txt
            } else {
                format!("[{txt}]({href})")
            }
        })
        .into_owned();
    s = s
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</li>", "\n")
        .replace("<li>", "- ")
        .replace("</p>", "\n\n")
        .replace("</div>", "\n")
        .replace("</tr>", "\n")
        .replace("</td>", " | ")
        .replace("</th>", " | ")
        .replace("<code>", "`")
        .replace("</code>", "`");

    let stripped = decode_entities(&TAG_RE.replace_all(&s, ""));
    let normalized_lines: Vec<&str> = stripped
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty() || l.is_empty())
        .collect();
    let mut md = MULTI_NL_RE
        .replace_all(&normalized_lines.join("\n"), "\n\n")
        .trim()
        .to_string();

    if let Some(kw) = focus_keyword.map(str::trim).filter(|k| !k.is_empty()) {
        let low = kw.to_ascii_lowercase();
        let focused: Vec<&str> = md
            .split("\n\n")
            .filter(|para| para.to_ascii_lowercase().contains(&low))
            .take(25)
            .collect();
        if !focused.is_empty() {
            md = focused.join("\n\n");
        }
    }
    (title, md)
}

/// 解析 RSS 2.0、Atom、XML Sitemap 或 `llms.txt`。
pub fn parse_feed_or_llms(body: &str, max_items: usize) -> Value {
    let trimmed = body.trim_start();
    if trimmed.starts_with('<') {
        let mut reader = Reader::from_str(trimmed);
        let mut items = Vec::new();
        let mut in_item = false;
        let mut cur_tag = String::new();
        let mut cur_title = String::new();
        let mut cur_link = String::new();
        let mut cur_date = String::new();
        let mut cur_summary = String::new();
        let mut feed_kind = "xml".to_string();

        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                    match name.as_str() {
                        "item" => {
                            feed_kind = "rss".to_string();
                            in_item = true;
                            cur_title.clear();
                            cur_link.clear();
                            cur_date.clear();
                            cur_summary.clear();
                        }
                        "entry" => {
                            feed_kind = "atom".to_string();
                            in_item = true;
                            cur_title.clear();
                            cur_link.clear();
                            cur_date.clear();
                            cur_summary.clear();
                        }
                        "url" | "sitemap" => {
                            feed_kind = "sitemap".to_string();
                            in_item = true;
                            cur_title.clear();
                            cur_link.clear();
                            cur_date.clear();
                            cur_summary.clear();
                        }
                        "link" if in_item => {
                            for attr in e.attributes().flatten() {
                                if attr.key.as_ref() == b"href" {
                                    cur_link = String::from_utf8_lossy(&attr.value).into_owned();
                                }
                            }
                            cur_tag = name;
                        }
                        _ => cur_tag = name,
                    }
                }
                Ok(Event::Empty(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                    if name == "link" && in_item {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"href" && cur_link.is_empty() {
                                cur_link = String::from_utf8_lossy(&attr.value).into_owned();
                            }
                        }
                    }
                }
                Ok(Event::Text(t)) if in_item => {
                    let txt = String::from_utf8_lossy(t.as_ref()).into_owned();
                    append_feed_field(
                        &cur_tag,
                        &txt,
                        &mut cur_title,
                        &mut cur_link,
                        &mut cur_date,
                        &mut cur_summary,
                    );
                }
                Ok(Event::CData(c)) if in_item => {
                    let txt = String::from_utf8_lossy(c.as_ref()).into_owned();
                    append_feed_field(
                        &cur_tag,
                        &txt,
                        &mut cur_title,
                        &mut cur_link,
                        &mut cur_date,
                        &mut cur_summary,
                    );
                }
                Ok(Event::GeneralRef(r)) if in_item => {
                    let decoded = decode_xml_ref(&String::from_utf8_lossy(r.as_ref()));
                    append_feed_field(
                        &cur_tag,
                        &decoded,
                        &mut cur_title,
                        &mut cur_link,
                        &mut cur_date,
                        &mut cur_summary,
                    );
                }
                Ok(Event::End(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                    if matches!(name.as_str(), "item" | "entry" | "url" | "sitemap") && in_item {
                        in_item = false;
                        if items.len() < max_items {
                            items.push(json!({
                                "title": cur_title.trim(),
                                "link": cur_link.trim(),
                                "date": cur_date.trim(),
                                "summary": decode_entities(TAG_RE.replace_all(&cur_summary, "").trim()),
                            }));
                        }
                    }
                    cur_tag.clear();
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        return json!({ "format": feed_kind, "count": items.len(), "items": items });
    }

    // `llms.txt` / Markdown 链接清单解析
    let md_link_re = Regex::new(r"\[([^\]]+)\]\((https?://[^)]+)\)").expect("md link regex");
    let mut items = Vec::new();
    for line in body.lines() {
        if items.len() >= max_items {
            break;
        }
        if let Some(cap) = md_link_re.captures(line) {
            items.push(json!({
                "title": cap[1].trim(),
                "link": cap[2].trim(),
                "context": line.trim(),
            }));
        }
    }
    json!({ "format": "llms_txt", "count": items.len(), "items": items })
}

/// 从各种 YouTube URL 或裸 11 位 ID 中提取视频 ID。
pub fn extract_youtube_id(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() == 11
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Some(s.to_string());
    }
    let re = Regex::new(r"(?:v=|youtu\.be/|/embed/|/shorts/)([A-Za-z0-9_-]{11})").ok()?;
    re.captures(s).map(|c| c[1].to_string())
}

/// 从 YouTube watch HTML 中解析 `captionTracks` JSON 列表。
pub fn parse_youtube_caption_tracks(watch_html: &str) -> Vec<Value> {
    let Some(cap) = CAPTION_TRACKS_RE.captures(watch_html) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<Value>>(&cap[1]).unwrap_or_default()
}

/// 解析 YouTube XML timedtext 字幕为带时间戳 Markdown 文本。
pub fn parse_timedtext_xml(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut start_sec = 0.0f64;
    let mut cur_text = String::new();
    let mut in_text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref() == b"text" => {
                in_text = true;
                cur_text.clear();
                start_sec = 0.0;
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"start" {
                        start_sec = String::from_utf8_lossy(&attr.value)
                            .parse::<f64>()
                            .unwrap_or(0.0);
                    }
                }
            }
            Ok(Event::Text(t)) if in_text => {
                cur_text.push_str(&String::from_utf8_lossy(t.as_ref()));
            }
            Ok(Event::GeneralRef(r)) if in_text => {
                cur_text.push_str(&decode_xml_ref(&String::from_utf8_lossy(r.as_ref())));
            }
            Ok(Event::CData(c)) if in_text => {
                cur_text.push_str(&String::from_utf8_lossy(c.as_ref()));
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"text" && in_text => {
                in_text = false;
                let line = decode_entities(cur_text.trim()).replace('\n', " ");
                if !line.is_empty() {
                    let mins = (start_sec / 60.0).floor() as u64;
                    let secs = (start_sec % 60.0).floor() as u64;
                    out.push(format!("[{mins:02}:{secs:02}] {line}"));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out.join("\n")
}

/// 检查本地 PDF 文件的元数据、页数估计与可提取文本检索（纯 Rust，有界解压）。
pub fn inspect_pdf_bytes(bytes: &[u8], search: Option<&str>) -> Result<Value, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("不是有效的 PDF 文件头（缺少 %PDF- 标识）".to_string());
    }
    let lossy = String::from_utf8_lossy(bytes);
    let version = lossy.lines().next().unwrap_or("%PDF-").trim().to_string();
    let page_count = PDF_COUNT_RE
        .captures_iter(&lossy)
        .filter_map(|c| c[1].parse::<u64>().ok())
        .max()
        .unwrap_or_else(|| lossy.matches("/Type /Page").count() as u64);

    let extract_info = |key: &str| -> String {
        let pat = format!(r"/{key}\s*\(([^()\\]*(?:\\.[^()\\]*)*)\)");
        Regex::new(&pat)
            .ok()
            .and_then(|re| re.captures(&lossy))
            .map(|c| unescape_pdf_literal(&c[1]))
            .unwrap_or_default()
    };

    let mut extracted_chunks = Vec::new();
    let mut total_extracted = 0usize;
    let max_total = 2 * 1024 * 1024;
    for slice in extract_pdf_stream_slices(bytes) {
        if total_extracted >= max_total {
            break;
        }
        let decoded = try_zlib_decompress(slice, 512 * 1024).unwrap_or_else(|| slice.to_vec());
        let text_ops = String::from_utf8_lossy(&decoded);
        let mut pieces = Vec::new();
        for sc in PDF_STR_RE.captures_iter(&text_ops) {
            let s = unescape_pdf_literal(&sc[1]);
            if !s.trim().is_empty() {
                pieces.push(s);
            }
        }
        if !pieces.is_empty() {
            let joined = pieces.join(" ");
            total_extracted += joined.len();
            extracted_chunks.push(joined);
        }
    }

    let full_text = extracted_chunks.join("\n");
    let matches = if let Some(q) = search.map(str::trim).filter(|s| !s.is_empty()) {
        let low = q.to_ascii_lowercase();
        full_text
            .lines()
            .enumerate()
            .filter(|(_, l)| l.to_ascii_lowercase().contains(&low))
            .take(25)
            .map(
                |(i, l)| json!({ "chunk": i + 1, "text": l.chars().take(240).collect::<String>() }),
            )
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    Ok(json!({
        "pdf_version": version,
        "byte_len": bytes.len(),
        "estimated_pages": page_count,
        "metadata": {
            "title": extract_info("Title"),
            "author": extract_info("Author"),
            "subject": extract_info("Subject"),
            "creator": extract_info("Creator"),
        },
        "extracted_chars": full_text.len(),
        "text_preview": full_text.chars().take(4000).collect::<String>(),
        "search_matches": matches,
    }))
}

fn extract_pdf_stream_slices(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let marker = b"stream";
    let end_marker = b"endstream";
    while let Some(rel) = find_subslice(&bytes[cursor..], marker) {
        let mut start = cursor + rel + marker.len();
        if start < bytes.len() && bytes[start] == b'\r' {
            start += 1;
        }
        if start < bytes.len() && bytes[start] == b'\n' {
            start += 1;
        } else {
            cursor = start;
            continue;
        }
        let Some(end_rel) = find_subslice(&bytes[start..], end_marker) else {
            break;
        };
        let mut end = start + end_rel;
        if end > start && bytes[end - 1] == b'\n' {
            end -= 1;
        }
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        out.push(&bytes[start..end]);
        cursor = start + end_rel + end_marker.len();
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn try_zlib_decompress(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = dec.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        if out.len() + n > limit {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    (!out.is_empty()).then_some(out)
}

fn unescape_pdf_literal(raw: &str) -> String {
    raw.replace("\\n", "\n")
        .replace("\\r", "\r")
        .replace("\\t", "\t")
        .replace("\\(", "(")
        .replace("\\)", ")")
        .replace("\\\\", "\\")
}

fn append_feed_field(
    cur_tag: &str,
    txt: &str,
    cur_title: &mut String,
    cur_link: &mut String,
    cur_date: &mut String,
    cur_summary: &mut String,
) {
    match cur_tag {
        "title" => cur_title.push_str(txt),
        "link" | "loc" => cur_link.push_str(txt),
        "pubdate" | "updated" | "published" | "lastmod" => cur_date.push_str(txt),
        "description" | "summary" => {
            if cur_summary.len() < 400 {
                cur_summary.push_str(txt);
            }
        }
        _ => {}
    }
}

fn decode_xml_ref(raw: &str) -> String {
    match raw {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        _ if let Some(hex) = raw.strip_prefix("#x").or_else(|| raw.strip_prefix("#X")) => {
            u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default()
        }
        _ if let Some(dec) = raw.strip_prefix('#') => dec
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string())
            .unwrap_or_default(),
        other => format!("&{other};"),
    }
}

pub fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}
