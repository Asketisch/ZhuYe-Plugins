//! 结构化读取 `.xlsx` / `.docx` / `.pptx` / `.pdf` 的纯 Rust 解析器。

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::ZlibDecoder;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::{Value, json};
use zhuye_plugin_mcp::format_markdown_table;

use crate::zip_io::read_zip_map;

fn attr_val(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key || a.key.local_name().as_ref() == key)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok())
        .map(|s| s.into_owned())
}

fn col_letters_to_index(col_ref: &str) -> usize {
    let mut idx = 0usize;
    for b in col_ref.bytes() {
        if b.is_ascii_alphabetic() {
            idx = idx * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
        } else {
            break;
        }
    }
    idx.saturating_sub(1)
}

/// 结构化读取 `.xlsx` 工作簿（工作表清单、公式、行列数据与 Markdown/JSON 视图）。
pub fn inspect_xlsx(
    bytes: &[u8],
    target_sheet: Option<&str>,
    max_rows: usize,
    output_format: &str,
) -> Result<Value, String> {
    let entries = read_zip_map(bytes)?;
    let shared = entries
        .get("xl/sharedStrings.xml")
        .map(|b| parse_shared_strings(b))
        .transpose()?
        .unwrap_or_default();

    let rels = entries
        .get("xl/_rels/workbook.xml.rels")
        .map(|b| parse_rels(b))
        .transpose()?
        .unwrap_or_default();

    let wb_bytes = entries
        .get("xl/workbook.xml")
        .ok_or_else(|| "无效 .xlsx：缺少 xl/workbook.xml".to_string())?;
    let sheets_meta = parse_workbook_sheets(wb_bytes, &rels)?;

    let mut sheets_out = Vec::new();
    for (idx, (name, target_path)) in sheets_meta.iter().enumerate() {
        if let Some(want) = target_sheet
            && !name.eq_ignore_ascii_case(want)
            && (idx + 1).to_string() != want
        {
            continue;
        }
        let Some(ws_bytes) = entries.get(target_path) else {
            continue;
        };
        let parsed = parse_worksheet(ws_bytes, &shared, max_rows)?;
        let formatted = if output_format.eq_ignore_ascii_case("markdown") {
            let headers = parsed.rows.first().cloned().unwrap_or_default();
            let body = if parsed.rows.len() > 1 {
                &parsed.rows[1..]
            } else {
                &[]
            };
            Value::String(format_markdown_table(&headers, body, max_rows))
        } else {
            json!(parsed.rows)
        };
        sheets_out.push(json!({
            "index": idx + 1,
            "name": name,
            "totalRows": parsed.total_rows,
            "maxCols": parsed.max_cols,
            "formulas": parsed.formulas,
            "data": formatted,
        }));
    }

    Ok(json!({
        "sheetCount": sheets_meta.len(),
        "sheetNames": sheets_meta.iter().map(|(n, _)| n).collect::<Vec<_>>(),
        "sheets": sheets_out,
    }))
}

fn parse_shared_strings(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut reader = Reader::from_reader(bytes);
    let mut out = Vec::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut cur = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let ln = e.local_name();
                if ln.as_ref() == b"si" {
                    in_si = true;
                    cur.clear();
                } else if in_si && ln.as_ref() == b"t" {
                    in_t = true;
                }
            }
            Ok(Event::Text(t)) if in_si && in_t => {
                if let Ok(s) = t.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                    cur.push_str(&s);
                }
            }
            Ok(Event::End(e)) => {
                let ln = e.local_name();
                if ln.as_ref() == b"t" {
                    in_t = false;
                } else if ln.as_ref() == b"si" {
                    in_si = false;
                    out.push(std::mem::take(&mut cur));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 sharedStrings.xml 失败: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

fn parse_rels(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut reader = Reader::from_reader(bytes);
    let mut map = BTreeMap::new();
    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if e.local_name().as_ref() == b"Relationship"
                    && let (Some(id), Some(target)) = (attr_val(&e, b"Id"), attr_val(&e, b"Target"))
                {
                    let norm = target.trim_start_matches('/');
                    let full = if norm.starts_with("xl/")
                        || norm.starts_with("word/")
                        || norm.starts_with("ppt/")
                    {
                        norm.to_string()
                    } else {
                        format!("xl/{norm}")
                    };
                    map.insert(id, full);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 .rels 失败: {e}")),
            _ => {}
        }
    }
    Ok(map)
}

fn parse_workbook_sheets(
    bytes: &[u8],
    rels: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let mut reader = Reader::from_reader(bytes);
    let mut out = Vec::new();
    let mut idx = 1usize;
    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if e.local_name().as_ref() == b"sheet" {
                    let name = attr_val(&e, b"name").unwrap_or_else(|| format!("Sheet{idx}"));
                    let rid = attr_val(&e, b"r:id").or_else(|| attr_val(&e, b"id"));
                    let path = rid
                        .and_then(|id| rels.get(&id).cloned())
                        .unwrap_or_else(|| format!("xl/worksheets/sheet{idx}.xml"));
                    out.push((name, path));
                    idx += 1;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 workbook.xml 失败: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

struct ParsedSheet {
    total_rows: usize,
    max_cols: usize,
    rows: Vec<Vec<String>>,
    formulas: Vec<Value>,
}

fn parse_worksheet(
    bytes: &[u8],
    shared: &[String],
    max_rows: usize,
) -> Result<ParsedSheet, String> {
    let mut reader = Reader::from_reader(bytes);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut total_rows = 0usize;
    let mut max_cols = 0usize;
    let mut formulas = Vec::new();

    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_cell_ref = String::new();
    let mut cur_col_idx = 0usize;
    let mut cur_cell_type = String::new();
    let mut in_v = false;
    let mut in_f = false;
    let mut in_is_t = false;
    let mut v_buf = String::new();
    let mut f_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"row" => {
                    total_rows += 1;
                    cur_row.clear();
                }
                b"c" => {
                    cur_cell_ref = attr_val(&e, b"r").unwrap_or_default();
                    cur_col_idx = if cur_cell_ref.is_empty() {
                        cur_row.len()
                    } else {
                        col_letters_to_index(&cur_cell_ref)
                    };
                    cur_cell_type = attr_val(&e, b"t").unwrap_or_default();
                    v_buf.clear();
                    f_buf.clear();
                }
                b"v" => in_v = true,
                b"f" => in_f = true,
                b"t" if cur_cell_type == "inlineStr" => in_is_t = true,
                _ => {}
            },
            Ok(Event::Text(t)) => {
                if let Ok(s) = t.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                    if in_v || in_is_t {
                        v_buf.push_str(&s);
                    } else if in_f {
                        f_buf.push_str(&s);
                    }
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"v" => in_v = false,
                b"f" => in_f = false,
                b"t" => in_is_t = false,
                b"c" => {
                    let val = if cur_cell_type == "s" {
                        v_buf
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default()
                    } else if cur_cell_type == "b" {
                        if v_buf.trim() == "1" { "true" } else { "false" }.to_string()
                    } else {
                        v_buf.clone()
                    };
                    if !f_buf.is_empty() && formulas.len() < 100 {
                        formulas.push(json!({ "cell": cur_cell_ref, "formula": f_buf }));
                    }
                    if cur_col_idx >= cur_row.len() {
                        cur_row.resize(cur_col_idx + 1, String::new());
                    }
                    cur_row[cur_col_idx] = val;
                    max_cols = max_cols.max(cur_row.len());
                }
                b"row" => {
                    if rows.len() < max_rows {
                        rows.push(std::mem::take(&mut cur_row));
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 worksheet XML 失败: {e}")),
            _ => {}
        }
    }

    for r in &mut rows {
        if r.len() < max_cols {
            r.resize(max_cols, String::new());
        }
    }
    Ok(ParsedSheet {
        total_rows,
        max_cols,
        rows,
        formulas,
    })
}

/// 结构化提取 `.docx` 标题大纲、段落与二维表格。
pub fn inspect_docx(bytes: &[u8], max_paragraphs: usize) -> Result<Value, String> {
    let entries = read_zip_map(bytes)?;
    let doc_bytes = entries
        .get("word/document.xml")
        .ok_or_else(|| "无效 .docx：缺少 word/document.xml".to_string())?;
    let mut reader = Reader::from_reader(doc_bytes.as_slice());

    let mut headings = Vec::new();
    let mut paragraphs = Vec::new();
    let mut tables: Vec<Vec<Vec<String>>> = Vec::new();

    let mut in_p = false;
    let mut in_tbl = false;
    let mut in_tc = false;
    let mut in_t = false;
    let mut p_style = String::new();
    let mut p_text = String::new();
    let mut cur_table: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_cell = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) => {
                if in_p
                    && e.local_name().as_ref() == b"pStyle"
                    && let Some(val) = attr_val(&e, b"w:val").or_else(|| attr_val(&e, b"val"))
                {
                    p_style = val;
                }
            }
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"tbl" => {
                    in_tbl = true;
                    cur_table.clear();
                }
                b"tr" if in_tbl => cur_row.clear(),
                b"tc" if in_tbl => {
                    in_tc = true;
                    cur_cell.clear();
                }
                b"p" => {
                    in_p = true;
                    p_style.clear();
                    p_text.clear();
                }
                b"pStyle" if in_p => {
                    if let Some(val) = attr_val(&e, b"w:val").or_else(|| attr_val(&e, b"val")) {
                        p_style = val;
                    }
                }
                b"t" if in_p => in_t = true,
                _ => {}
            },
            Ok(Event::Text(t)) if in_p && in_t => {
                if let Ok(s) = t.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                    p_text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"p" => {
                    in_p = false;
                    let text = p_text.trim().to_string();
                    if in_tc {
                        if !cur_cell.is_empty() && !text.is_empty() {
                            cur_cell.push(' ');
                        }
                        cur_cell.push_str(&text);
                    } else if !text.is_empty() {
                        if p_style.to_ascii_lowercase().starts_with("heading") {
                            headings.push(json!({ "style": p_style, "text": text }));
                        }
                        if paragraphs.len() < max_paragraphs {
                            paragraphs.push(json!({ "style": p_style, "text": text }));
                        }
                    }
                }
                b"tc" if in_tbl => {
                    in_tc = false;
                    cur_row.push(std::mem::take(&mut cur_cell));
                }
                b"tr" if in_tbl => cur_table.push(std::mem::take(&mut cur_row)),
                b"tbl" => {
                    in_tbl = false;
                    tables.push(std::mem::take(&mut cur_table));
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 word/document.xml 失败: {e}")),
            _ => {}
        }
    }

    let md_tables: Vec<String> = tables
        .iter()
        .map(|tbl| {
            let headers = tbl.first().cloned().unwrap_or_default();
            let body = if tbl.len() > 1 { &tbl[1..] } else { &[] };
            format_markdown_table(&headers, body, 100)
        })
        .collect();

    Ok(json!({
        "headingCount": headings.len(),
        "headings": headings,
        "paragraphCount": paragraphs.len(),
        "paragraphs": paragraphs,
        "tableCount": tables.len(),
        "tablesMarkdown": md_tables,
        "tables": tables,
    }))
}

/// 结构化读取 `.pptx` 幻灯片标题、文本块、备注与媒体清单。
pub fn inspect_pptx(bytes: &[u8]) -> Result<Value, String> {
    let entries = read_zip_map(bytes)?;
    let mut slide_keys: Vec<String> = entries
        .keys()
        .filter(|k| k.starts_with("ppt/slides/slide") && k.ends_with(".xml"))
        .cloned()
        .collect();
    slide_keys.sort_by_key(|k| extract_trailing_num(k));

    let media: Vec<String> = entries
        .keys()
        .filter(|k| k.starts_with("ppt/media/"))
        .cloned()
        .collect();

    let mut slides = Vec::new();
    for (idx, skey) in slide_keys.iter().enumerate() {
        let texts = extract_pptx_text_blocks(&entries[skey])?;
        let note_key = format!("ppt/notesSlides/notesSlide{}.xml", idx + 1);
        let notes = entries
            .get(&note_key)
            .map(|b| extract_pptx_text_blocks(b))
            .transpose()?
            .unwrap_or_default();
        let title = texts.first().cloned().unwrap_or_default();
        slides.push(json!({
            "slideNumber": idx + 1,
            "title": title,
            "textBlocks": texts,
            "notes": notes,
        }));
    }

    Ok(json!({
        "slideCount": slides.len(),
        "mediaFiles": media,
        "slides": slides,
    }))
}

fn extract_trailing_num(s: &str) -> usize {
    let digits: String = s
        .trim_end_matches(".xml")
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    digits.parse().unwrap_or(0)
}

fn extract_pptx_text_blocks(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut reader = Reader::from_reader(bytes);
    let mut out = Vec::new();
    let mut in_p = false;
    let mut in_t = false;
    let mut cur = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"p" => {
                    in_p = true;
                    cur.clear();
                }
                b"t" if in_p => in_t = true,
                _ => {}
            },
            Ok(Event::Text(t)) if in_p && in_t => {
                if let Ok(s) = t.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                    cur.push_str(&s);
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"p" => {
                    in_p = false;
                    let trimmed = cur.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_string());
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 PPTX XML 失败: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

/// 纯 Rust 检查 PDF 元数据、页数与可读文本片段。
pub fn inspect_pdf(bytes: &[u8], max_chars: usize) -> Result<Value, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("不是有效的 PDF 文件（缺少 %PDF- 文件头）".to_string());
    }
    let header_end = bytes
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(16)
        .min(32);
    let pdf_version = String::from_utf8_lossy(&bytes[..header_end])
        .trim()
        .to_string();
    let raw = String::from_utf8_lossy(bytes);

    let page_count = raw
        .matches("/Type /Page")
        .count()
        .saturating_sub(raw.matches("/Type /Pages").count());
    let title = extract_pdf_info_field(&raw, "/Title");
    let author = extract_pdf_info_field(&raw, "/Author");
    let creator = extract_pdf_info_field(&raw, "/Creator");
    let producer = extract_pdf_info_field(&raw, "/Producer");

    let mut extracted = String::new();
    let mut cursor = 0usize;
    while let Some(stream_pos) = find_subslice(&bytes[cursor..], b"stream") {
        let start = cursor + stream_pos + 6;
        let body_start = if bytes.get(start..start + 2) == Some(b"\r\n") {
            start + 2
        } else if bytes.get(start) == Some(&b'\n') || bytes.get(start) == Some(&b'\r') {
            start + 1
        } else {
            cursor = start;
            continue;
        };
        let Some(end_rel) = find_subslice(&bytes[body_start..], b"endstream") else {
            break;
        };
        let chunk = &bytes[body_start..body_start + end_rel];
        let mut dec = ZlibDecoder::new(chunk);
        let mut plain = Vec::new();
        if dec.read_to_end(&mut plain).is_ok() && !plain.is_empty() {
            extract_pdf_tj_text(&plain, &mut extracted);
            if extracted.len() >= max_chars {
                break;
            }
        }
        cursor = body_start + end_rel + 9;
    }

    if extracted.len() > max_chars {
        extracted.truncate(max_chars);
    }

    Ok(json!({
        "version": pdf_version,
        "sizeBytes": bytes.len(),
        "estimatedPages": page_count.max(1),
        "info": {
            "title": title,
            "author": author,
            "creator": creator,
            "producer": producer,
        },
        "textPreview": extracted.trim(),
    }))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn extract_pdf_info_field(raw: &str, key: &str) -> Option<String> {
    let idx = raw.find(key)?;
    let rest = raw[idx + key.len()..].trim_start();
    let after = rest.strip_prefix('(')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in after.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ')' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_pdf_tj_text(stream: &[u8], out: &mut String) {
    let s = String::from_utf8_lossy(stream);
    let mut in_paren = false;
    let mut esc = false;
    let mut cur = String::new();
    for ch in s.chars() {
        if in_paren {
            if esc {
                cur.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == ')' {
                in_paren = false;
                let cleaned = cur.trim();
                if !cleaned.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(cleaned);
                }
                cur.clear();
            } else {
                cur.push(ch);
            }
        } else if ch == '(' {
            in_paren = true;
            cur.clear();
        }
    }
}
