//! 纯 Rust 图像处理工作台（裁剪、缩放、旋转、格式转换、EXIF 清除与多图拼图网格）。

use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use zhuye_plugin_mcp::atomic_write_bytes;

fn parse_format(ext_or_name: &str) -> Option<ImageFormat> {
    match ext_or_name
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::WebP),
        "bmp" => Some(ImageFormat::Bmp),
        "gif" => Some(ImageFormat::Gif),
        _ => None,
    }
}

fn encode_image(img: &DynamicImage, fmt: ImageFormat) -> Result<Vec<u8>, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    if fmt == ImageFormat::Jpeg {
        DynamicImage::ImageRgb8(img.to_rgb8())
            .write_to(&mut buf, fmt)
            .map_err(|e| format!("编码 JPEG 失败: {e}"))?;
    } else {
        DynamicImage::ImageRgba8(img.to_rgba8())
            .write_to(&mut buf, fmt)
            .map_err(|e| format!("编码图片失败: {e}"))?;
    }
    Ok(buf.into_inner())
}

/// 单图编辑操作参数。
pub struct ImageTransformArgs<'a> {
    pub input_path: &'a Path,
    pub output_path: &'a Path,
    pub format: Option<&'a str>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub crop: Option<[u32; 4]>,
    pub rotate_deg: Option<u32>,
    pub flip: Option<&'a str>,
}

/// 执行单张图片处理（通过重新编码自动剥离 EXIF 隐私信息）。
pub fn process_single_image(args: ImageTransformArgs<'_>) -> Result<Value, String> {
    let mut img = image::open(args.input_path)
        .map_err(|e| format!("解码图片 {} 失败: {e}", args.input_path.display()))?;

    if let Some([x, y, w, h]) = args.crop {
        let (iw, ih) = img.dimensions();
        if w == 0 || h == 0 || x.saturating_add(w) > iw || y.saturating_add(h) > ih {
            return Err(format!("裁剪区域 ({x},{y},{w},{h}) 超出原图尺寸 {iw}x{ih}"));
        }
        img = img.crop_imm(x, y, w, h);
    }

    if let Some(deg) = args.rotate_deg {
        img = match deg % 360 {
            90 => img.rotate90(),
            180 => img.rotate180(),
            270 => img.rotate270(),
            0 => img,
            other => return Err(format!("rotate_deg 仅支持 0/90/180/270，收到 {other}")),
        };
    }

    if let Some(flip_dir) = args.flip {
        img = match flip_dir.to_ascii_lowercase().as_str() {
            "horizontal" | "h" => img.fliph(),
            "vertical" | "v" => img.flipv(),
            other => {
                return Err(format!(
                    "不支持的翻转方向 `{other}`（支持 horizontal / vertical）"
                ));
            }
        };
    }

    const MAX_DIM: u32 = 16384;
    for d in [args.width, args.height].into_iter().flatten() {
        if d == 0 || d > MAX_DIM {
            return Err(format!("目标宽高必须在 1..={MAX_DIM} 之间，收到 {d}"));
        }
    }
    img = match (args.width, args.height) {
        (Some(w), Some(h)) => img.resize_exact(w, h, FilterType::Lanczos3),
        (Some(w), None) => {
            let h =
                ((img.height() as u64) * (w as u64) / (img.width().max(1) as u64)).max(1) as u32;
            img.resize(w, h, FilterType::Lanczos3)
        }
        (None, Some(h)) => {
            let w =
                ((img.width() as u64) * (h as u64) / (img.height().max(1) as u64)).max(1) as u32;
            img.resize(w, h, FilterType::Lanczos3)
        }
        (None, None) => img,
    };

    let fmt = args
        .format
        .and_then(parse_format)
        .or_else(|| {
            args.output_path
                .extension()
                .and_then(|e| e.to_str())
                .and_then(parse_format)
        })
        .ok_or_else(|| "无法从输出路径或 format 参数推断图片格式".to_string())?;

    let bytes = encode_image(&img, fmt)?;
    atomic_write_bytes(args.output_path, &bytes)?;

    Ok(json!({
        "outputPath": args.output_path.display().to_string(),
        "width": img.width(),
        "height": img.height(),
        "bytes": bytes.len(),
        "exifStripped": true,
    }))
}

/// 将多张截图按网格拼接为一张对比图 / Contact Sheet。
pub fn build_image_grid(
    inputs: &[&Path],
    output_path: &Path,
    columns: usize,
    padding: u32,
    cell_width: u32,
) -> Result<Value, String> {
    if inputs.is_empty() {
        return Err("至少需要一张输入图片".to_string());
    }
    let cols = columns.max(1).min(inputs.len());
    let rows = inputs.len().div_ceil(cols);
    let cell_w = cell_width.clamp(64, 2048);

    let mut tiles = Vec::with_capacity(inputs.len());
    let mut max_cell_h = 64u32;
    for path in inputs {
        let img =
            image::open(path).map_err(|e| format!("读取图片 {} 失败: {e}", path.display()))?;
        let target_h = ((img.height() as u64) * (cell_w as u64) / (img.width().max(1) as u64))
            .clamp(1, 2048) as u32;
        let resized = img
            .resize(cell_w, target_h, FilterType::Triangle)
            .to_rgba8();
        max_cell_h = max_cell_h.max(resized.height());
        tiles.push(resized);
    }

    let canvas_w = (cols as u32) * cell_w + ((cols as u32) + 1) * padding;
    let canvas_h = (rows as u32) * max_cell_h + ((rows as u32) + 1) * padding;
    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([24, 24, 27, 255]));

    for (i, tile) in tiles.iter().enumerate() {
        let r = (i / cols) as u32;
        let c = (i % cols) as u32;
        let ox = padding + c * (cell_w + padding);
        let oy = padding + r * (max_cell_h + padding);
        image::imageops::overlay(&mut canvas, tile, ox as i64, oy as i64);
    }

    let dyn_img = DynamicImage::ImageRgba8(canvas);
    let fmt = output_path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(parse_format)
        .unwrap_or(ImageFormat::Png);
    let bytes = encode_image(&dyn_img, fmt)?;
    atomic_write_bytes(output_path, &bytes)?;

    Ok(json!({
        "outputPath": output_path.display().to_string(),
        "tileCount": inputs.len(),
        "grid": format!("{cols}x{rows}"),
        "width": dyn_img.width(),
        "height": dyn_img.height(),
        "bytes": bytes.len(),
    }))
}
