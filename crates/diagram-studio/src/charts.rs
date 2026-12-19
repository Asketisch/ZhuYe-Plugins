//! 纯 Rust 矢量 SVG 数据图表引擎（Bar / Grouped / Stacked / Line / Area / Scatter / Pie / Donut / Heatmap / Gantt）。

use std::fmt::Write as _;

use serde::Deserialize;

use crate::config::{SvgPalette, palette_for, xml_esc};

#[derive(Debug, Clone, Deserialize)]
pub struct ChartSeries {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GanttItem {
    pub label: String,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChartSpec {
    pub chart_type: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub series: Vec<ChartSeries>,
    #[serde(default)]
    pub matrix: Vec<Vec<f64>>,
    #[serde(default)]
    pub y_labels: Vec<String>,
    #[serde(default)]
    pub gantt: Vec<GanttItem>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
}

/// 将 `ChartSpec` 渲染为完整自适应矢量 SVG 文档。
pub fn render_chart_svg(spec: &ChartSpec, default_theme: &str) -> Result<String, String> {
    let pal = palette_for(spec.theme.as_deref().unwrap_or(default_theme));
    let w = spec.width.unwrap_or(820).clamp(320, 2400) as f64;
    let h = spec.height.unwrap_or(460).clamp(240, 1800) as f64;
    let kind = spec.chart_type.trim().to_ascii_lowercase();

    let mut body = String::new();
    let mut top_pad = 36.0;
    if let Some(title) = spec.title.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = writeln!(
            body,
            "<text x=\"28\" y=\"34\" fill=\"{}\" font-size=\"18\" font-weight=\"700\">{}</text>",
            pal.fg,
            xml_esc(title)
        );
        top_pad = 58.0;
    }
    if let Some(sub) = spec.subtitle.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = writeln!(
            body,
            "<text x=\"28\" y=\"{}\" fill=\"{}\" font-size=\"12\">{}</text>",
            top_pad - 2.0,
            pal.fg_muted,
            xml_esc(sub)
        );
        top_pad += 20.0;
    }

    match kind.as_str() {
        "bar" | "grouped_bar" | "stacked_bar" | "line" | "area" | "scatter" => {
            render_cartesian(&mut body, spec, &kind, &pal, w, h, top_pad)?;
        }
        "pie" | "donut" => {
            render_pie(&mut body, spec, kind == "donut", &pal, w, h, top_pad)?;
        }
        "heatmap" => {
            render_heatmap(&mut body, spec, &pal, w, h, top_pad)?;
        }
        "gantt" => {
            render_gantt(&mut body, spec, &pal, w, h, top_pad)?;
        }
        other => {
            return Err(format!(
                "不支持的图表类型 `{other}`（支持 bar / grouped_bar / stacked_bar / line / area / scatter / pie / donut / heatmap / gantt）"
            ));
        }
    }

    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" style=\"font-family:Inter,-apple-system,BlinkMacSystemFont,Segoe UI,sans-serif\">\n\
         <rect width=\"100%\" height=\"100%\" rx=\"12\" fill=\"{}\"/>\n\
         {body}</svg>\n",
        pal.bg
    ))
}

fn render_cartesian(
    out: &mut String,
    spec: &ChartSpec,
    kind: &str,
    pal: &SvgPalette,
    w: f64,
    h: f64,
    top: f64,
) -> Result<(), String> {
    if spec.series.is_empty() {
        return Err("直角坐标系图表至少需要一个 series".to_string());
    }
    let n_cats = spec.labels.len().max(
        spec.series
            .iter()
            .map(|s| s.values.len())
            .max()
            .unwrap_or(0),
    );
    if n_cats == 0 {
        return Err("图表数据点不能为空".to_string());
    }

    let left = 68.0;
    let right = w - 28.0;
    let bottom = h - 56.0;
    let plot_w = (right - left).max(80.0);
    let plot_h = (bottom - top - 26.0).max(80.0);
    let plot_top = top + 24.0;

    let mut max_val = 0.0f64;
    if kind == "stacked_bar" {
        for i in 0..n_cats {
            let sum: f64 = spec
                .series
                .iter()
                .map(|s| s.values.get(i).copied().unwrap_or(0.0).max(0.0))
                .sum();
            max_val = max_val.max(sum);
        }
    } else {
        for s in &spec.series {
            for &v in &s.values {
                max_val = max_val.max(v);
            }
        }
    }
    if max_val <= 0.0 {
        max_val = 1.0;
    }
    let y_max = max_val * 1.12;
    let unit = spec.unit.as_deref().unwrap_or("");

    for tick in 0..=4 {
        let ratio = (tick as f64) / 4.0;
        let y = bottom - ratio * plot_h;
        let val = ratio * y_max;
        let _ = writeln!(
            out,
            "<line x1=\"{left}\" y1=\"{y:.1}\" x2=\"{right}\" y2=\"{y:.1}\" stroke=\"{}\" stroke-dasharray=\"3,3\"/>",
            pal.grid
        );
        let _ = writeln!(
            out,
            "<text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"{}\" font-size=\"11\">{}{}</text>",
            left - 8.0,
            y + 4.0,
            pal.fg_muted,
            format_compact_num(val),
            xml_esc(unit)
        );
    }

    let slot_w = plot_w / (n_cats as f64);
    for i in 0..n_cats {
        let lbl = spec
            .labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("#{}", i + 1));
        let cx = left + (i as f64 + 0.5) * slot_w;
        let _ = writeln!(
            out,
            "<text x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"11\">{}</text>",
            bottom + 18.0,
            pal.fg_muted,
            xml_esc(&lbl)
        );
    }

    match kind {
        "bar" | "grouped_bar" => {
            let s_cnt = spec.series.len() as f64;
            let group_w = slot_w * 0.72;
            let bar_w = (group_w / s_cnt).max(4.0);
            for (si, ser) in spec.series.iter().enumerate() {
                let col = pal.series[si % pal.series.len()];
                for i in 0..n_cats {
                    let v = ser.values.get(i).copied().unwrap_or(0.0).max(0.0);
                    let bh = (v / y_max) * plot_h;
                    let x =
                        left + (i as f64) * slot_w + (slot_w - group_w) / 2.0 + (si as f64) * bar_w;
                    let y = bottom - bh;
                    let _ = writeln!(
                        out,
                        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{:.1}\" height=\"{bh:.1}\" rx=\"3\" fill=\"{col}\"/>",
                        (bar_w - 2.0).max(2.0)
                    );
                }
            }
        }
        "stacked_bar" => {
            let bar_w = (slot_w * 0.56).max(6.0);
            for i in 0..n_cats {
                let mut acc_h = 0.0;
                let x = left + (i as f64) * slot_w + (slot_w - bar_w) / 2.0;
                for (si, ser) in spec.series.iter().enumerate() {
                    let v = ser.values.get(i).copied().unwrap_or(0.0).max(0.0);
                    let bh = (v / y_max) * plot_h;
                    let y = bottom - acc_h - bh;
                    acc_h += bh;
                    let col = pal.series[si % pal.series.len()];
                    let _ = writeln!(
                        out,
                        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bar_w:.1}\" height=\"{bh:.1}\" fill=\"{col}\"/>"
                    );
                }
            }
        }
        "line" | "area" | "scatter" => {
            for (si, ser) in spec.series.iter().enumerate() {
                let col = pal.series[si % pal.series.len()];
                let mut pts: Vec<(f64, f64)> = Vec::new();
                for (i, &v) in ser.values.iter().enumerate() {
                    let x = if n_cats == 1 {
                        left + plot_w / 2.0
                    } else {
                        left + (i as f64) * slot_w + slot_w / 2.0
                    };
                    let y = bottom - (v.max(0.0) / y_max) * plot_h;
                    pts.push((x, y));
                }
                if kind == "area" && pts.len() >= 2 {
                    let mut d = format!("M {:.1} {bottom:.1}", pts[0].0);
                    for &(px, py) in &pts {
                        let _ = write!(d, " L {px:.1} {py:.1}");
                    }
                    let _ = write!(d, " L {:.1} {bottom:.1} Z", pts[pts.len() - 1].0);
                    let _ = writeln!(
                        out,
                        "<path d=\"{d}\" fill=\"{col}\" fill-opacity=\"0.18\"/>"
                    );
                }
                if (kind == "line" || kind == "area") && pts.len() >= 2 {
                    let poly: String = pts
                        .iter()
                        .map(|(px, py)| format!("{px:.1},{py:.1}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _ = writeln!(
                        out,
                        "<polyline points=\"{poly}\" fill=\"none\" stroke=\"{col}\" stroke-width=\"2.5\" stroke-linejoin=\"round\"/>"
                    );
                }
                for (px, py) in pts {
                    let r = if kind == "scatter" { 4.5 } else { 3.5 };
                    let _ = writeln!(
                        out,
                        "<circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"{r}\" fill=\"{col}\" stroke=\"{}\" stroke-width=\"1.2\"/>",
                        pal.bg
                    );
                }
            }
        }
        _ => {}
    }

    render_legend(out, &spec.series, pal, left, plot_top - 10.0);
    Ok(())
}

fn render_legend(out: &mut String, series: &[ChartSeries], pal: &SvgPalette, start_x: f64, y: f64) {
    let mut x = start_x;
    for (i, s) in series.iter().enumerate() {
        let col = pal.series[i % pal.series.len()];
        let _ = writeln!(
            out,
            "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{col}\"/>",
            y - 9.0
        );
        let _ = writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{y:.1}\" fill=\"{}\" font-size=\"11\">{}</text>",
            x + 14.0,
            pal.fg,
            xml_esc(&s.name)
        );
        x += 28.0 + (s.name.chars().count() as f64) * 7.5;
    }
}

fn render_pie(
    out: &mut String,
    spec: &ChartSpec,
    donut: bool,
    pal: &SvgPalette,
    w: f64,
    h: f64,
    top: f64,
) -> Result<(), String> {
    let values = spec
        .series
        .first()
        .map(|s| s.values.as_slice())
        .ok_or_else(|| "饼图/环形图需要提供 series[0].values".to_string())?;
    let total: f64 = values.iter().map(|v| v.max(0.0)).sum();
    if total <= 0.0 {
        return Err("饼图总值必须大于 0".to_string());
    }
    let cx = w * 0.36;
    let cy = top + (h - top - 24.0) / 2.0;
    let r = ((w * 0.30).min((h - top - 40.0) / 2.0)).max(40.0);
    let inner_r = if donut { r * 0.56 } else { 0.0 };

    let mut angle = -std::f64::consts::FRAC_PI_2;
    let legend_x = w * 0.66;
    let mut legend_y = top + 30.0;

    for (i, &val) in values.iter().enumerate() {
        let v = val.max(0.0);
        let frac = v / total;
        let sweep = frac * std::f64::consts::TAU;
        let next_angle = angle + sweep;
        let col = pal.series[i % pal.series.len()];
        let large_arc = i32::from(sweep > std::f64::consts::PI);

        let (x1, y1) = (cx + r * angle.cos(), cy + r * angle.sin());
        let (x2, y2) = (cx + r * next_angle.cos(), cy + r * next_angle.sin());
        if donut {
            let (ix1, iy1) = (
                cx + inner_r * next_angle.cos(),
                cy + inner_r * next_angle.sin(),
            );
            let (ix2, iy2) = (cx + inner_r * angle.cos(), cy + inner_r * angle.sin());
            let _ = writeln!(
                out,
                "<path d=\"M {x1:.2} {y1:.2} A {r:.2} {r:.2} 0 {large_arc} 1 {x2:.2} {y2:.2} \
                 L {ix1:.2} {iy1:.2} A {inner_r:.2} {inner_r:.2} 0 {large_arc} 0 {ix2:.2} {iy2:.2} Z\" fill=\"{col}\"/>"
            );
        } else {
            let _ = writeln!(
                out,
                "<path d=\"M {cx:.2} {cy:.2} L {x1:.2} {y1:.2} A {r:.2} {r:.2} 0 {large_arc} 1 {x2:.2} {y2:.2} Z\" fill=\"{col}\"/>"
            );
        }

        let lbl = spec
            .labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Item {}", i + 1));
        let _ = writeln!(
            out,
            "<rect x=\"{legend_x:.1}\" y=\"{:.1}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{col}\"/>",
            legend_y - 9.0
        );
        let _ = writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{legend_y:.1}\" fill=\"{}\" font-size=\"12\">{} ({:.1}%)</text>",
            legend_x + 16.0,
            pal.fg,
            xml_esc(&lbl),
            frac * 100.0
        );
        legend_y += 24.0;
        angle = next_angle;
    }
    Ok(())
}

fn render_heatmap(
    out: &mut String,
    spec: &ChartSpec,
    pal: &SvgPalette,
    w: f64,
    h: f64,
    top: f64,
) -> Result<(), String> {
    if spec.matrix.is_empty() {
        return Err("热力图需要非空 matrix 二维数组".to_string());
    }
    let rows = spec.matrix.len();
    let cols = spec.matrix.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for r in &spec.matrix {
        for &v in r {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    let span = (max_v - min_v).max(1e-9);
    let left = 110.0;
    let bottom = h - 42.0;
    let cell_w = ((w - left - 28.0) / (cols as f64)).max(12.0);
    let cell_h = ((bottom - top - 16.0) / (rows as f64)).max(14.0);

    for (ri, row) in spec.matrix.iter().enumerate() {
        let y_lbl = spec
            .y_labels
            .get(ri)
            .cloned()
            .unwrap_or_else(|| format!("R{}", ri + 1));
        let _ = writeln!(
            out,
            "<text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"{}\" font-size=\"11\">{}</text>",
            left - 8.0,
            top + (ri as f64 + 0.6) * cell_h,
            pal.fg_muted,
            xml_esc(&y_lbl)
        );
        for (ci, &v) in row.iter().enumerate() {
            let norm = ((v - min_v) / span).clamp(0.05, 1.0);
            let x = left + (ci as f64) * cell_w;
            let y = top + (ri as f64) * cell_h;
            let _ = writeln!(
                out,
                "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"4\" fill=\"{}\" fill-opacity=\"{norm:.2}\"/>",
                (cell_w - 3.0).max(4.0),
                (cell_h - 3.0).max(4.0),
                pal.series[0]
            );
            let _ = writeln!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"10\">{}</text>",
                x + cell_w / 2.0,
                y + cell_h / 2.0 + 3.0,
                pal.fg,
                format_compact_num(v)
            );
        }
    }
    for ci in 0..cols {
        let lbl = spec
            .labels
            .get(ci)
            .cloned()
            .unwrap_or_else(|| format!("C{}", ci + 1));
        let _ = writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"11\">{}</text>",
            left + (ci as f64 + 0.5) * cell_w,
            bottom + 14.0,
            pal.fg_muted,
            xml_esc(&lbl)
        );
    }
    Ok(())
}

fn render_gantt(
    out: &mut String,
    spec: &ChartSpec,
    pal: &SvgPalette,
    w: f64,
    h: f64,
    top: f64,
) -> Result<(), String> {
    if spec.gantt.is_empty() {
        return Err("甘特图需要非空 gantt 任务数组".to_string());
    }
    let min_t = spec
        .gantt
        .iter()
        .map(|g| g.start)
        .fold(f64::INFINITY, f64::min);
    let max_t = spec
        .gantt
        .iter()
        .map(|g| g.end)
        .fold(f64::NEG_INFINITY, f64::max);
    let span = (max_t - min_t).max(1.0);
    let left = 160.0;
    let right = w - 28.0;
    let plot_w = (right - left).max(80.0);
    let row_h = ((h - top - 36.0) / (spec.gantt.len() as f64)).clamp(18.0, 40.0);

    for (i, item) in spec.gantt.iter().enumerate() {
        let y = top + (i as f64) * row_h;
        let _ = writeln!(
            out,
            "<text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"{}\" font-size=\"11\">{}</text>",
            left - 10.0,
            y + row_h * 0.62,
            pal.fg,
            xml_esc(&item.label)
        );
        let x1 = left + ((item.start - min_t) / span) * plot_w;
        let bw = (((item.end - item.start).max(0.0) / span) * plot_w).max(6.0);
        let col = pal.series[i % pal.series.len()];
        let _ = writeln!(
            out,
            "<rect x=\"{x1:.1}\" y=\"{:.1}\" width=\"{bw:.1}\" height=\"{:.1}\" rx=\"4\" fill=\"{col}\"/>",
            y + 4.0,
            (row_h - 8.0).max(8.0)
        );
    }
    Ok(())
}

fn format_compact_num(v: f64) -> String {
    if v.abs() >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if v.abs() >= 1_000.0 {
        format!("{:.1}k", v / 1_000.0)
    } else if v.fract().abs() < 1e-6 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}
