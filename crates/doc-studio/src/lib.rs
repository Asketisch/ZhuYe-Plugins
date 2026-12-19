//! `zhuye_doc_studio` —— 纯 Rust Office 文档（`.docx` / `.xlsx` / `.pptx`）、PDF 检查与图像处理 MCP 服务。

pub mod config;
pub mod image_ops;
pub mod ooxml_read;
pub mod ooxml_write;
pub mod zip_io;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, mutating_tool, opt_str, opt_str_vec, opt_u64, readonly_tool, req_str,
    resolve_path, tool_json_result,
};

use crate::config::DocConfig;
use crate::image_ops::{ImageTransformArgs, build_image_grid, process_single_image};
use crate::ooxml_read::{inspect_docx, inspect_pdf, inspect_pptx, inspect_xlsx};
use crate::ooxml_write::{
    PptxSlideInput, XlsxSheetInput, build_docx_from_markdown, build_pptx_bytes, build_xlsx_bytes,
};

/// 暴露全部 `doc_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "doc_xlsx_inspect",
                "结构化读取 .xlsx 工作簿（所有 sheet 名称、公式、维度与 Markdown/JSON 表格数据）。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "sheet": { "type": "string", "description": "可选工作表名或 1-based 序号" },
                        "max_rows": { "type": "integer", "minimum": 1, "maximum": 5000, "default": 200 },
                        "format": { "type": "string", "enum": ["markdown", "json"], "default": "markdown" }
                    },
                    "required": ["file_path"]
                }),
            ),
            mutating_tool(
                "doc_xlsx_create",
                "纯 Rust 生成多工作表 .xlsx Excel 文件（支持带颜色表头、冻结首行、自动列宽、数字/布尔/公式单元格）。",
                json!({
                    "type": "object",
                    "properties": {
                        "output_path": { "type": "string" },
                        "sheets": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "headers": { "type": "array", "items": { "type": "string" } },
                                    "rows": { "type": "array", "items": { "type": "array" } }
                                },
                                "required": ["name", "rows"]
                            }
                        }
                    },
                    "required": ["output_path", "sheets"]
                }),
                false,
            ),
            readonly_tool(
                "doc_docx_inspect",
                "结构化提取 .docx 文档的标题大纲、段落样式与全部二维表格（含 Markdown 渲染）。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "max_paragraphs": { "type": "integer", "minimum": 1, "maximum": 2000, "default": 300 }
                    },
                    "required": ["file_path"]
                }),
            ),
            mutating_tool(
                "doc_docx_create",
                "将 Markdown 文本直接编译为排版美观的 .docx Word 文档（支持标题 H1-H4、粗斜体、代码块、列表、引用与边框表格）。",
                json!({
                    "type": "object",
                    "properties": {
                        "output_path": { "type": "string" },
                        "markdown": { "type": "string", "description": "Markdown 正文（与 markdown_path 二选一）" },
                        "markdown_path": { "type": "string", "description": "源 .md 文件路径" },
                        "font_family": { "type": "string" }
                    },
                    "required": ["output_path"]
                }),
                false,
            ),
            readonly_tool(
                "doc_pptx_inspect",
                "结构化读取 .pptx 演示文稿每页标题、文本块、演讲者备注与内嵌媒体文件列表。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" }
                    },
                    "required": ["file_path"]
                }),
            ),
            mutating_tool(
                "doc_pptx_create",
                "纯 Rust 生成 16:9 宽屏 .pptx 演示文稿（封面页、要点列表页、演讲者备注与主题强调色）。",
                json!({
                    "type": "object",
                    "properties": {
                        "output_path": { "type": "string" },
                        "accent_hex": { "type": "string" },
                        "slides": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "title": { "type": "string" },
                                    "subtitle": { "type": "string" },
                                    "bullets": { "type": "array", "items": { "type": "string" } },
                                    "notes": { "type": "string" }
                                },
                                "required": ["title"]
                            }
                        }
                    },
                    "required": ["output_path", "slides"]
                }),
                false,
            ),
            readonly_tool(
                "doc_pdf_inspect",
                "检查 PDF 版本、页数、文档元信息（Title/Author/Creator/Producer）及可提取文本预览。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "max_chars": { "type": "integer", "minimum": 100, "maximum": 100000, "default": 12000 }
                    },
                    "required": ["file_path"]
                }),
            ),
            mutating_tool(
                "doc_image_process",
                "纯 Rust 图像处理工作台：支持单图裁剪/缩放/旋转/翻转/格式转换并自动剥离 EXIF，以及多张截图网格拼图对比（grid 模式）。",
                json!({
                    "type": "object",
                    "properties": {
                        "mode": { "type": "string", "enum": ["transform", "grid"], "default": "transform" },
                        "input_path": { "type": "string", "description": "transform 模式输入图片路径" },
                        "input_paths": { "type": "array", "items": { "type": "string" }, "description": "grid 模式多张输入图片路径" },
                        "output_path": { "type": "string" },
                        "format": { "type": "string", "enum": ["png", "jpeg", "jpg", "webp", "bmp", "gif"] },
                        "width": { "type": "integer", "minimum": 1, "maximum": 16384 },
                        "height": { "type": "integer", "minimum": 1, "maximum": 16384 },
                        "crop": { "type": "array", "items": { "type": "integer" }, "description": "[x, y, width, height]" },
                        "rotate_deg": { "type": "integer", "enum": [0, 90, 180, 270] },
                        "flip": { "type": "string", "enum": ["horizontal", "vertical"] },
                        "columns": { "type": "integer", "minimum": 1, "maximum": 12, "default": 2 },
                        "padding": { "type": "integer", "minimum": 0, "maximum": 100, "default": 16 },
                        "cell_width": { "type": "integer", "minimum": 64, "maximum": 2048, "default": 640 }
                    },
                    "required": ["output_path"]
                }),
                false,
            ),
        ]
    })
}

/// 分派 `doc_*` 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &DocConfig) -> Value {
    match name {
        "doc_xlsx_inspect" => tool_json_result(handle_xlsx_inspect(args, cfg)),
        "doc_xlsx_create" => tool_json_result(handle_xlsx_create(args, cfg)),
        "doc_docx_inspect" => tool_json_result(handle_docx_inspect(args, cfg)),
        "doc_docx_create" => tool_json_result(handle_docx_create(args, cfg)),
        "doc_pptx_inspect" => tool_json_result(handle_pptx_inspect(args, cfg)),
        "doc_pptx_create" => tool_json_result(handle_pptx_create(args, cfg)),
        "doc_pdf_inspect" => tool_json_result(handle_pdf_inspect(args, cfg)),
        "doc_image_process" => tool_json_result(handle_image_process(args, cfg)),
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

fn read_bounded(path: &Path, max_mb: usize) -> Result<Vec<u8>, String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("无法访问文件 {}: {e}", path.display()))?;
    let cap = (max_mb as u64).saturating_mul(1024 * 1024);
    if meta.len() > cap {
        return Err(format!("文件 {} 超过 {max_mb} MiB 限制", path.display()));
    }
    std::fs::read(path).map_err(|e| format!("读取文件 {} 失败: {e}", path.display()))
}

fn check_overwrite(path: &Path, cfg: &DocConfig) -> Result<(), String> {
    if !cfg.overwrite_existing && path.exists() {
        return Err(format!(
            "文件 {} 已存在且插件配置禁止覆盖（overwrite_existing = false）",
            path.display()
        ));
    }
    Ok(())
}

fn handle_xlsx_inspect(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "file_path")?, false)?;
    let bytes = read_bounded(&path, cfg.max_file_mb)?;
    let max_rows = opt_u64(args, "max_rows", 200).clamp(1, 5000) as usize;
    let fmt = opt_str(args, "format").unwrap_or("markdown");
    inspect_xlsx(&bytes, opt_str(args, "sheet"), max_rows, fmt)
}

fn handle_xlsx_create(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let out_path = resolve_path(req_str(args, "output_path")?, false)?;
    check_overwrite(&out_path, cfg)?;
    let raw_sheets = args
        .get("sheets")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少 sheets 数组".to_string())?;
    let mut sheets = Vec::with_capacity(raw_sheets.len());
    for s in raw_sheets {
        let name = s
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Sheet1")
            .to_string();
        let headers: Vec<String> = s
            .get("headers")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let rows: Vec<Vec<Value>> = s
            .get("rows")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|r| r.as_array().cloned()).collect())
            .unwrap_or_default();
        sheets.push(XlsxSheetInput {
            name,
            headers,
            rows,
        });
    }
    let bytes = build_xlsx_bytes(&sheets, &cfg.pptx_accent_hex)?;
    atomic_write_bytes(&out_path, &bytes)?;
    Ok(json!({
        "outputPath": out_path.display().to_string(),
        "sheetCount": sheets.len(),
        "bytes": bytes.len(),
    }))
}

fn handle_docx_inspect(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "file_path")?, false)?;
    let bytes = read_bounded(&path, cfg.max_file_mb)?;
    let max_p = opt_u64(args, "max_paragraphs", 300).clamp(1, 2000) as usize;
    inspect_docx(&bytes, max_p)
}

fn handle_docx_create(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let out_path = resolve_path(req_str(args, "output_path")?, false)?;
    check_overwrite(&out_path, cfg)?;
    let md = if let Some(inline) = opt_str(args, "markdown") {
        inline.to_string()
    } else if let Some(md_path) = opt_str(args, "markdown_path") {
        let p = resolve_path(md_path, false)?;
        std::fs::read_to_string(&p)
            .map_err(|e| format!("读取 Markdown 文件 {} 失败: {e}", p.display()))?
    } else {
        return Err("必须提供 markdown 或 markdown_path 参数".to_string());
    };
    let font = opt_str(args, "font_family").unwrap_or(&cfg.docx_font_family);
    let bytes = build_docx_from_markdown(&md, font)?;
    atomic_write_bytes(&out_path, &bytes)?;
    Ok(json!({
        "outputPath": out_path.display().to_string(),
        "bytes": bytes.len(),
    }))
}

fn handle_pptx_inspect(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "file_path")?, false)?;
    let bytes = read_bounded(&path, cfg.max_file_mb)?;
    inspect_pptx(&bytes)
}

fn handle_pptx_create(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let out_path = resolve_path(req_str(args, "output_path")?, false)?;
    check_overwrite(&out_path, cfg)?;
    let accent = opt_str(args, "accent_hex")
        .map(|s| s.trim_start_matches('#'))
        .filter(|s| s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(&cfg.pptx_accent_hex);
    let raw_slides = args
        .get("slides")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少 slides 数组".to_string())?;
    let mut slides = Vec::with_capacity(raw_slides.len());
    for s in raw_slides {
        let title = s
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Untitled")
            .to_string();
        let subtitle = s
            .get("subtitle")
            .and_then(Value::as_str)
            .map(str::to_string);
        let bullets = s
            .get("bullets")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let notes = s.get("notes").and_then(Value::as_str).map(str::to_string);
        slides.push(PptxSlideInput {
            title,
            subtitle,
            bullets,
            notes,
        });
    }
    let bytes = build_pptx_bytes(&slides, accent)?;
    atomic_write_bytes(&out_path, &bytes)?;
    Ok(json!({
        "outputPath": out_path.display().to_string(),
        "slideCount": slides.len(),
        "bytes": bytes.len(),
    }))
}

fn handle_pdf_inspect(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "file_path")?, false)?;
    let bytes = read_bounded(&path, cfg.max_file_mb)?;
    let max_chars = opt_u64(args, "max_chars", 12_000).clamp(100, 100_000) as usize;
    inspect_pdf(&bytes, max_chars)
}

fn handle_image_process(args: &Value, cfg: &DocConfig) -> Result<Value, String> {
    let out_path = resolve_path(req_str(args, "output_path")?, false)?;
    check_overwrite(&out_path, cfg)?;
    let mode = opt_str(args, "mode")
        .unwrap_or("transform")
        .to_ascii_lowercase();
    if mode == "grid" {
        let raw_inputs = opt_str_vec(args, "input_paths");
        let resolved: Vec<PathBuf> = raw_inputs
            .iter()
            .map(|p| resolve_path(p, false))
            .collect::<Result<Vec<_>, _>>()?;
        let refs: Vec<&Path> = resolved.iter().map(PathBuf::as_path).collect();
        let cols = opt_u64(args, "columns", 2).clamp(1, 12) as usize;
        let padding = opt_u64(args, "padding", 16).min(100) as u32;
        let cell_width = opt_u64(args, "cell_width", 640).clamp(64, 2048) as u32;
        return build_image_grid(&refs, &out_path, cols, padding, cell_width);
    }

    let in_path = resolve_path(req_str(args, "input_path")?, false)?;
    let crop = args.get("crop").and_then(Value::as_array).and_then(|arr| {
        if arr.len() == 4 {
            Some([
                arr[0].as_u64()? as u32,
                arr[1].as_u64()? as u32,
                arr[2].as_u64()? as u32,
                arr[3].as_u64()? as u32,
            ])
        } else {
            None
        }
    });
    let width = args.get("width").and_then(Value::as_u64).map(|v| v as u32);
    let height = args.get("height").and_then(Value::as_u64).map(|v| v as u32);
    let rotate_deg = args
        .get("rotate_deg")
        .and_then(Value::as_u64)
        .map(|v| v as u32);

    process_single_image(ImageTransformArgs {
        input_path: &in_path,
        output_path: &out_path,
        format: opt_str(args, "format"),
        width,
        height,
        crop,
        rotate_deg,
        flip: opt_str(args, "flip"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use tempfile::TempDir;

    #[test]
    fn xlsx_docx_pptx_roundtrip_creates_and_inspects_cleanly() {
        let dir = TempDir::new().unwrap();
        let cfg = DocConfig::default();

        let xlsx = dir.path().join("report.xlsx");
        let res_x = dispatch_tool(
            "doc_xlsx_create",
            &json!({
                "output_path": xlsx.to_str().unwrap(),
                "sheets": [{
                    "name": "Metrics",
                    "headers": ["Service", "LatencyMs", "Total"],
                    "rows": [["api", 12.5, "=B2*2"], ["db", 4, true]]
                }]
            }),
            &cfg,
        );
        assert_eq!(res_x["isError"], json!(false));

        let ins_x = dispatch_tool(
            "doc_xlsx_inspect",
            &json!({ "file_path": xlsx.to_str().unwrap(), "format": "json" }),
            &cfg,
        );
        assert_eq!(ins_x["isError"], json!(false));
        let txt_x = ins_x["content"][0]["text"].as_str().unwrap();
        assert!(txt_x.contains("Metrics"));
        assert!(txt_x.contains("B2*2"));

        let docx = dir.path().join("summary.docx");
        let res_d = dispatch_tool(
            "doc_docx_create",
            &json!({
                "output_path": docx.to_str().unwrap(),
                "markdown": "# Quarterly Report\n\n- **Status**: Green\n\n| Item | Score |\n| --- | --- |\n| Speed | 99 |\n"
            }),
            &cfg,
        );
        assert_eq!(res_d["isError"], json!(false));
        let ins_d = dispatch_tool(
            "doc_docx_inspect",
            &json!({ "file_path": docx.to_str().unwrap() }),
            &cfg,
        );
        let txt_d = ins_d["content"][0]["text"].as_str().unwrap();
        assert!(txt_d.contains("Quarterly Report"));
        assert!(txt_d.contains("| Item | Score |"));

        let pptx = dir.path().join("deck.pptx");
        let res_p = dispatch_tool(
            "doc_pptx_create",
            &json!({
                "output_path": pptx.to_str().unwrap(),
                "slides": [
                    { "title": "ZhuYe Architecture", "subtitle": "Q4 Review", "notes": "Welcome" },
                    { "title": "Highlights", "bullets": ["Pure Rust", "Zero WebView"] }
                ]
            }),
            &cfg,
        );
        assert_eq!(res_p["isError"], json!(false));
        let ins_p = dispatch_tool(
            "doc_pptx_inspect",
            &json!({ "file_path": pptx.to_str().unwrap() }),
            &cfg,
        );
        let txt_p = ins_p["content"][0]["text"].as_str().unwrap();
        assert!(txt_p.contains("ZhuYe Architecture"));
        assert!(txt_p.contains("Zero WebView"));
        assert!(txt_p.contains("Welcome"));
    }

    #[test]
    fn image_transform_and_grid_work() {
        let dir = TempDir::new().unwrap();
        let cfg = DocConfig::default();
        let img1 = dir.path().join("a.png");
        let img2 = dir.path().join("b.png");
        let buf = ImageBuffer::from_pixel(100, 80, Rgb([20u8, 120u8, 220u8]));
        buf.save(&img1).unwrap();
        buf.save(&img2).unwrap();

        let resized = dir.path().join("out.webp");
        let r1 = dispatch_tool(
            "doc_image_process",
            &json!({
                "input_path": img1.to_str().unwrap(),
                "output_path": resized.to_str().unwrap(),
                "width": 50,
                "rotate_deg": 90
            }),
            &cfg,
        );
        assert_eq!(r1["isError"], json!(false));
        assert!(resized.is_file());

        let grid = dir.path().join("grid.png");
        let r2 = dispatch_tool(
            "doc_image_process",
            &json!({
                "mode": "grid",
                "input_paths": [img1.to_str().unwrap(), img2.to_str().unwrap()],
                "output_path": grid.to_str().unwrap(),
                "columns": 2,
                "cell_width": 80
            }),
            &cfg,
        );
        assert_eq!(r2["isError"], json!(false));
        assert!(grid.is_file());
    }
}
