//! 纯 Rust 生成标准 `.xlsx`、`.docx`（Markdown 编译）与 `.pptx` 演示文稿。

use std::fmt::Write as _;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde_json::Value;

use crate::zip_io::write_zip_entries;

fn xml_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn col_index_to_letters(mut idx: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

/// 单个工作表输入定义。
pub struct XlsxSheetInput {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

/// 构建多工作表 `.xlsx` 字节流（带表头加粗底色、冻结首行、自动列宽与公式支持）。
pub fn build_xlsx_bytes(sheets: &[XlsxSheetInput], accent_hex: &str) -> Result<Vec<u8>, String> {
    if sheets.is_empty() {
        return Err("至少需要一个工作表".to_string());
    }
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();

    let mut ct = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#,
    );
    let mut wb = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>"#,
    );
    let mut wb_rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );

    for (i, sheet) in sheets.iter().enumerate() {
        let num = i + 1;
        let _ = writeln!(
            ct,
            "  <Override PartName=\"/xl/worksheets/sheet{num}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        );
        let _ = writeln!(
            wb,
            "    <sheet name=\"{}\" sheetId=\"{num}\" r:id=\"rId{num}\"/>",
            xml_esc(&sheet.name)
        );
        let _ = writeln!(
            wb_rels,
            "  <Relationship Id=\"rId{num}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{num}.xml\"/>"
        );
        entries.push((
            format!("xl/worksheets/sheet{num}.xml"),
            render_xlsx_sheet(sheet).into_bytes(),
        ));
    }

    ct.push_str("\n</Types>");
    wb.push_str("\n  </sheets>\n</workbook>");
    wb_rels.push_str("\n</Relationships>");

    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="2">
    <font><sz val="11"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font>
  </fonts>
  <fills count="3">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="gray125"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FF{accent_hex}"/></patternFill></fill>
  </fills>
  <borders count="2">
    <border><left/><right/><top/><bottom/><diagonal/></border>
    <border>
      <left style="thin"><color rgb="FFD1D5DB"/></left>
      <right style="thin"><color rgb="FFD1D5DB"/></right>
      <top style="thin"><color rgb="FFD1D5DB"/></top>
      <bottom style="thin"><color rgb="FFD1D5DB"/></bottom>
      <diagonal/>
    </border>
  </borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="2">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1"/>
  </cellXfs>
</styleSheet>"#
    );

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

    entries.push(("[Content_Types].xml".to_string(), ct.into_bytes()));
    entries.push(("_rels/.rels".to_string(), root_rels.as_bytes().to_vec()));
    entries.push(("xl/workbook.xml".to_string(), wb.into_bytes()));
    entries.push((
        "xl/_rels/workbook.xml.rels".to_string(),
        wb_rels.into_bytes(),
    ));
    entries.push(("xl/styles.xml".to_string(), styles.into_bytes()));

    let refs: Vec<(&str, Vec<u8>)> = entries
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    write_zip_entries(&refs)
}

fn render_xlsx_sheet(sheet: &XlsxSheetInput) -> String {
    let col_count = sheet
        .headers
        .len()
        .max(sheet.rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);
    let mut widths = vec![12usize; col_count];
    for (i, h) in sheet.headers.iter().enumerate() {
        widths[i] = widths[i].max(h.chars().count() + 4).min(48);
    }
    for r in &sheet.rows {
        for (i, cell) in r.iter().enumerate() {
            let len = match cell {
                Value::String(s) => s.chars().count(),
                other => other.to_string().len(),
            };
            widths[i] = widths[i].max(len + 3).min(48);
        }
    }

    let mut cols_xml = String::from("<cols>");
    for (i, w) in widths.iter().enumerate() {
        let idx = i + 1;
        let _ = write!(
            cols_xml,
            "<col min=\"{idx}\" max=\"{idx}\" width=\"{w}\" customWidth=\"1\"/>"
        );
    }
    cols_xml.push_str("</cols>");

    let mut sheet_data = String::new();
    let mut row_num = 1usize;
    if !sheet.headers.is_empty() {
        let _ = write!(sheet_data, "<row r=\"{row_num}\">");
        for (ci, h) in sheet.headers.iter().enumerate() {
            let cref = format!("{}{row_num}", col_index_to_letters(ci));
            let _ = write!(
                sheet_data,
                "<c r=\"{cref}\" s=\"1\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                xml_esc(h)
            );
        }
        sheet_data.push_str("</row>");
        row_num += 1;
    }

    for r in &sheet.rows {
        let _ = write!(sheet_data, "<row r=\"{row_num}\">");
        for (ci, cell) in r.iter().enumerate() {
            let cref = format!("{}{row_num}", col_index_to_letters(ci));
            match cell {
                Value::Null => {
                    let _ = write!(sheet_data, "<c r=\"{cref}\" s=\"0\"/>");
                }
                Value::Bool(b) => {
                    let _ = write!(
                        sheet_data,
                        "<c r=\"{cref}\" s=\"0\" t=\"b\"><v>{}</v></c>",
                        i32::from(*b)
                    );
                }
                Value::Number(n) => {
                    let _ = write!(sheet_data, "<c r=\"{cref}\" s=\"0\"><v>{n}</v></c>");
                }
                Value::String(s) if s.starts_with('=') => {
                    let formula = xml_esc(s.trim_start_matches('='));
                    let _ = write!(sheet_data, "<c r=\"{cref}\" s=\"0\"><f>{formula}</f></c>");
                }
                Value::String(s) => {
                    let _ = write!(
                        sheet_data,
                        "<c r=\"{cref}\" s=\"0\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                        xml_esc(s)
                    );
                }
                other => {
                    let _ = write!(
                        sheet_data,
                        "<c r=\"{cref}\" s=\"0\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                        xml_esc(&other.to_string())
                    );
                }
            }
        }
        sheet_data.push_str("</row>");
        row_num += 1;
    }

    let freeze = if sheet.headers.is_empty() {
        String::new()
    } else {
        "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>".to_string()
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
         {freeze}{cols_xml}<sheetData>{sheet_data}</sheetData></worksheet>"
    )
}

#[derive(Clone)]
struct Run {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
}

/// 将 Markdown 文本编译为样式干净的 `.docx` 字节流。
pub fn build_docx_from_markdown(markdown: &str, font_family: &str) -> Result<Vec<u8>, String> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(markdown, opts);
    let mut body_xml = String::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut bold = false;
    let mut italic = false;
    let mut code_block = false;
    let mut heading_level: Option<u8> = None;
    let mut list_depth = 0usize;
    let mut in_blockquote = false;
    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut cur_tr: Vec<String> = Vec::new();
    let mut cur_tc = String::new();
    let mut in_tc = false;

    for ev in parser {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                runs.clear();
                heading_level = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                let lvl = heading_level.take().unwrap_or(1);
                body_xml.push_str(&render_docx_paragraph(
                    &runs,
                    Some(&format!("Heading{lvl}")),
                    false,
                ));
                runs.clear();
            }
            Event::Start(Tag::Paragraph) => runs.clear(),
            Event::End(TagEnd::Paragraph) => {
                if !in_tc && !runs.is_empty() {
                    let style = if in_blockquote {
                        Some("Quote")
                    } else if list_depth > 0 {
                        Some("ListParagraph")
                    } else {
                        None
                    };
                    body_xml.push_str(&render_docx_paragraph(&runs, style, false));
                    runs.clear();
                }
            }
            Event::Start(Tag::List(_)) => list_depth += 1,
            Event::End(TagEnd::List(_)) => list_depth = list_depth.saturating_sub(1),
            Event::Start(Tag::Item) => {
                runs.clear();
                runs.push(Run {
                    text: "• ".to_string(),
                    bold: false,
                    italic: false,
                    code: false,
                });
            }
            Event::End(TagEnd::Item) => {
                if !runs.is_empty() {
                    body_xml.push_str(&render_docx_paragraph(&runs, Some("ListParagraph"), false));
                    runs.clear();
                }
            }
            Event::Start(Tag::BlockQuote(_)) => in_blockquote = true,
            Event::End(TagEnd::BlockQuote(_)) => in_blockquote = false,
            Event::Start(Tag::CodeBlock(_)) => {
                code_block = true;
                runs.clear();
            }
            Event::End(TagEnd::CodeBlock) => {
                code_block = false;
                if !runs.is_empty() {
                    body_xml.push_str(&render_docx_paragraph(&runs, Some("CodeBlock"), true));
                    runs.clear();
                }
            }
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::Table(_)) => {
                in_table = true;
                table_rows.clear();
            }
            Event::End(TagEnd::Table) => {
                in_table = false;
                body_xml.push_str(&render_docx_table(&table_rows));
                table_rows.clear();
            }
            Event::Start(Tag::TableRow) | Event::Start(Tag::TableHead) if in_table => {
                cur_tr.clear();
            }
            Event::End(TagEnd::TableRow) | Event::End(TagEnd::TableHead) if in_table => {
                table_rows.push(std::mem::take(&mut cur_tr));
            }
            Event::Start(Tag::TableCell) if in_table => {
                in_tc = true;
                cur_tc.clear();
            }
            Event::End(TagEnd::TableCell) if in_table => {
                in_tc = false;
                cur_tr.push(std::mem::take(&mut cur_tc));
            }
            Event::Text(t) => {
                if in_tc {
                    cur_tc.push_str(&t);
                } else {
                    runs.push(Run {
                        text: t.into_string(),
                        bold,
                        italic,
                        code: code_block,
                    });
                }
            }
            Event::Code(c) => {
                if in_tc {
                    cur_tc.push_str(&c);
                } else {
                    runs.push(Run {
                        text: c.into_string(),
                        bold,
                        italic,
                        code: true,
                    });
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_tc {
                    cur_tc.push(' ');
                } else {
                    runs.push(Run {
                        text: "\n".to_string(),
                        bold,
                        italic,
                        code: code_block,
                    });
                }
            }
            _ => {}
        }
    }

    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    {body_xml}
    <w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>
  </w:body>
</w:document>"#
    );

    let font = xml_esc(font_family);
    let styles_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/></w:pPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:spacing w:before="240" w:after="120"/></w:pPr><w:rPr><w:b/><w:sz w:val="36"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:pPr><w:spacing w:before="200" w:after="100"/></w:pPr><w:rPr><w:b/><w:sz w:val="30"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:pPr><w:spacing w:before="160" w:after="80"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading4"><w:name w:val="heading 4"/><w:rPr><w:b/><w:sz w:val="24"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:pPr><w:ind w:left="420"/></w:pPr></w:style>
  <w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:pPr><w:ind w:left="360"/></w:pPr><w:rPr><w:i/><w:color w:val="4B5563"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="CodeBlock"><w:name w:val="Code Block"/><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="F3F4F6"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/><w:sz w:val="19"/></w:rPr></w:style>
</w:styles>"#
    );

    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let word_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

    write_zip_entries(&[
        ("[Content_Types].xml", ct.as_bytes().to_vec()),
        ("_rels/.rels", root_rels.as_bytes().to_vec()),
        (
            "word/_rels/document.xml.rels",
            word_rels.as_bytes().to_vec(),
        ),
        ("word/styles.xml", styles_xml.into_bytes()),
        ("word/document.xml", document_xml.into_bytes()),
    ])
}

fn render_docx_paragraph(runs: &[Run], style: Option<&str>, preserve_newlines: bool) -> String {
    let mut out = String::from("<w:p>");
    if let Some(st) = style {
        let _ = write!(out, "<w:pPr><w:pStyle w:val=\"{st}\"/></w:pPr>");
    }
    for run in runs {
        let mut rpr = String::new();
        if run.bold {
            rpr.push_str("<w:b/>");
        }
        if run.italic {
            rpr.push_str("<w:i/>");
        }
        if run.code {
            rpr.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/>");
        }
        let rpr_xml = if rpr.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{rpr}</w:rPr>")
        };
        if preserve_newlines || run.text.contains('\n') {
            for (idx, part) in run.text.split('\n').enumerate() {
                if idx > 0 {
                    out.push_str("<w:r><w:br/></w:r>");
                }
                let _ = write!(
                    out,
                    "<w:r>{rpr_xml}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    xml_esc(part)
                );
            }
        } else {
            let _ = write!(
                out,
                "<w:r>{rpr_xml}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                xml_esc(&run.text)
            );
        }
    }
    out.push_str("</w:p>");
    out
}

fn render_docx_table(rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<w:tbl><w:tblPr><w:tblBorders>\
         <w:top w:val=\"single\" w:sz=\"4\" w:color=\"D1D5DB\"/>\
         <w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"D1D5DB\"/>\
         <w:left w:val=\"single\" w:sz=\"4\" w:color=\"D1D5DB\"/>\
         <w:right w:val=\"single\" w:sz=\"4\" w:color=\"D1D5DB\"/>\
         <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"E5E7EB\"/>\
         <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"E5E7EB\"/>\
         </w:tblBorders></w:tblPr>",
    );
    for (r_idx, row) in rows.iter().enumerate() {
        out.push_str("<w:tr>");
        for cell in row {
            let shd = if r_idx == 0 {
                "<w:tcPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEF2FF\"/></w:tcPr>"
            } else {
                ""
            };
            let bold = if r_idx == 0 {
                "<w:rPr><w:b/></w:rPr>"
            } else {
                ""
            };
            let _ = write!(
                out,
                "<w:tc>{shd}<w:p><w:r>{bold}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                xml_esc(cell)
            );
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

/// 单个幻灯片输入结构。
pub struct PptxSlideInput {
    pub title: String,
    pub subtitle: Option<String>,
    pub bullets: Vec<String>,
    pub notes: Option<String>,
}

/// 构建 16:9 widescreen `.pptx` 演示文稿字节流。
pub fn build_pptx_bytes(slides: &[PptxSlideInput], accent_hex: &str) -> Result<Vec<u8>, String> {
    if slides.is_empty() {
        return Err("至少需要一页幻灯片".to_string());
    }
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut ct = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>
  <Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/>
  <Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/>
  <Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#,
    );

    let mut sld_id_lst = String::new();
    let mut pres_rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdMaster" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/>"#,
    );

    for (i, slide) in slides.iter().enumerate() {
        let num = i + 1;
        let _ = writeln!(
            ct,
            "  <Override PartName=\"/ppt/slides/slide{num}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"
        );
        let _ = writeln!(
            sld_id_lst,
            "    <p:sldId id=\"{}\" r:id=\"rId{num}\"/>",
            256 + i
        );
        let _ = writeln!(
            pres_rels,
            "  <Relationship Id=\"rId{num}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{num}.xml\"/>"
        );
        entries.push((
            format!("ppt/slides/slide{num}.xml"),
            render_pptx_slide(slide, i == 0, accent_hex).into_bytes(),
        ));
        let mut s_rels = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>"#,
        );
        if let Some(notes_txt) = &slide.notes
            && !notes_txt.trim().is_empty()
        {
            let _ = writeln!(
                ct,
                "  <Override PartName=\"/ppt/notesSlides/notesSlide{num}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>"
            );
            let _ = writeln!(
                s_rels,
                "  <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" Target=\"../notesSlides/notesSlide{num}.xml\"/>"
            );
            entries.push((
                format!("ppt/notesSlides/notesSlide{num}.xml"),
                render_notes_slide(notes_txt).into_bytes(),
            ));
        }
        s_rels.push_str("\n</Relationships>");
        entries.push((
            format!("ppt/slides/_rels/slide{num}.xml.rels"),
            s_rels.into_bytes(),
        ));
    }

    ct.push_str("\n</Types>");
    pres_rels.push_str("\n</Relationships>");

    let presentation_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
  <p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rIdMaster"/></p:sldMasterIdLst>
  <p:sldIdLst>
{sld_id_lst}  </p:sldIdLst>
  <p:sldSz cx="12192000" cy="6858000"/>
  <p:notesSz cx="6858000" cy="9144000"/>
</p:presentation>"#
    );

    let slide_master = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
  <p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>
  <p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>
  <p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst>
</p:sldMaster>"#;

    let slide_master_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/>
</Relationships>"#;

    let slide_layout = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldLayout xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" type="blank">
  <p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>
</p:sldLayout>"#;

    let slide_layout_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/>
</Relationships>"#;

    let theme = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="ZhuYeTheme">
  <a:themeElements>
    <a:clrScheme name="ZhuYe">
      <a:dk1><a:srgbClr val="111827"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1>
      <a:dk2><a:srgbClr val="374151"/></a:dk2><a:lt2><a:srgbClr val="F9FAFB"/></a:lt2>
      <a:accent1><a:srgbClr val="{accent_hex}"/></a:accent1><a:accent2><a:srgbClr val="10B981"/></a:accent2>
      <a:accent3><a:srgbClr val="F59E0B"/></a:accent3><a:accent4><a:srgbClr val="8B5CF6"/></a:accent4>
      <a:accent5><a:srgbClr val="EC4899"/></a:accent5><a:accent6><a:srgbClr val="06B6D4"/></a:accent6>
      <a:hlink><a:srgbClr val="{accent_hex}"/></a:hlink><a:folHlink><a:srgbClr val="6B7280"/></a:folHlink>
    </a:clrScheme>
    <a:fontScheme name="ZhuYeFonts"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme>
    <a:fmtScheme name="ZhuYeFmt"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme>
  </a:themeElements>
</a:theme>"#
    );

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>
</Relationships>"#;

    entries.push(("[Content_Types].xml".to_string(), ct.into_bytes()));
    entries.push(("_rels/.rels".to_string(), root_rels.as_bytes().to_vec()));
    entries.push((
        "ppt/presentation.xml".to_string(),
        presentation_xml.into_bytes(),
    ));
    entries.push((
        "ppt/_rels/presentation.xml.rels".to_string(),
        pres_rels.into_bytes(),
    ));
    entries.push((
        "ppt/slideMasters/slideMaster1.xml".to_string(),
        slide_master.as_bytes().to_vec(),
    ));
    entries.push((
        "ppt/slideMasters/_rels/slideMaster1.xml.rels".to_string(),
        slide_master_rels.as_bytes().to_vec(),
    ));
    entries.push((
        "ppt/slideLayouts/slideLayout1.xml".to_string(),
        slide_layout.as_bytes().to_vec(),
    ));
    entries.push((
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels".to_string(),
        slide_layout_rels.as_bytes().to_vec(),
    ));
    entries.push(("ppt/theme/theme1.xml".to_string(), theme.into_bytes()));

    let refs: Vec<(&str, Vec<u8>)> = entries
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    write_zip_entries(&refs)
}

fn render_pptx_slide(slide: &PptxSlideInput, is_cover: bool, accent_hex: &str) -> String {
    let title_y = if is_cover { 2_200_000 } else { 520_000 };
    let title_sz = if is_cover { 4000 } else { 2800 };
    let mut body_paras = String::new();
    if let Some(sub) = &slide.subtitle
        && !sub.trim().is_empty()
    {
        let _ = write!(
            body_paras,
            "<a:p><a:r><a:rPr lang=\"en-US\" sz=\"2000\"><a:solidFill><a:srgbClr val=\"4B5563\"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p>",
            xml_esc(sub)
        );
    }
    for b in &slide.bullets {
        let _ = write!(
            body_paras,
            "<a:p><a:pPr marL=\"342900\" indent=\"-171450\"><a:spcBef><a:spcPts val=\"800\"/></a:spcBef></a:pPr>\
             <a:r><a:rPr lang=\"en-US\" sz=\"1800\"><a:solidFill><a:srgbClr val=\"1F2937\"/></a:solidFill></a:rPr><a:t>• {}</a:t></a:r></a:p>",
            xml_esc(b)
        );
    }
    if body_paras.is_empty() {
        body_paras.push_str("<a:p><a:endParaRPr lang=\"en-US\"/></a:p>");
    }
    let body_y = if is_cover { 3_400_000 } else { 1_550_000 };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
  <p:cSld><p:spTree>
    <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
    <p:grpSpPr/>
    <p:sp><p:nvSpPr><p:cNvPr id="2" name="AccentBar"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="12192000" cy="140000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="{accent_hex}"/></a:solidFill></p:spPr></p:sp>
    <p:sp><p:nvSpPr><p:cNvPr id="3" name="Title"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="760000" y="{title_y}"/><a:ext cx="10672000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="{title_sz}" b="1"><a:solidFill><a:srgbClr val="111827"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>
    <p:sp><p:nvSpPr><p:cNvPr id="4" name="Body"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="760000" y="{body_y}"/><a:ext cx="10672000" cy="4800000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="square"/><a:lstStyle/>{body_paras}</p:txBody></p:sp>
  </p:spTree></p:cSld>
</p:sld>"#,
        xml_esc(&slide.title)
    )
}

fn render_notes_slide(notes: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:notes xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
  <p:cSld><p:spTree>
    <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
    <p:grpSpPr/>
    <p:sp><p:nvSpPr><p:cNvPr id="2" name="Notes"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="685800"/><a:ext cx="5486400" cy="7772400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1200"/><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>
  </p:spTree></p:cSld>
</p:notes>"#,
        xml_esc(notes)
    )
}
