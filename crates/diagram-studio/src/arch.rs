//! 分层架构拓扑图 SVG 渲染与仓库模块依赖自动探测（Cargo / npm / Go）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::config::{palette_for, xml_esc};

#[derive(Debug, Clone, Deserialize)]
pub struct ArchNode {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub layer: Option<usize>,
    #[serde(default)]
    pub subtitle: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArchEdge {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub dashed: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArchSpec {
    #[serde(default)]
    pub title: Option<String>,
    pub nodes: Vec<ArchNode>,
    #[serde(default)]
    pub edges: Vec<ArchEdge>,
    #[serde(default)]
    pub theme: Option<String>,
}

/// 将节点与边渲染为分层从左到右排列的架构 SVG。
pub fn render_arch_svg(spec: &ArchSpec, default_theme: &str) -> Result<String, String> {
    if spec.nodes.is_empty() {
        return Err("架构图至少需要一个 node".to_string());
    }
    let pal = palette_for(spec.theme.as_deref().unwrap_or(default_theme));

    // 若未手工指定 layer，则按拓扑最长入路径分层。
    let mut layer_of: BTreeMap<String, usize> = spec
        .nodes
        .iter()
        .map(|n| (n.id.clone(), n.layer.unwrap_or(0)))
        .collect();
    if spec.nodes.iter().all(|n| n.layer.is_none()) {
        for _ in 0..spec.nodes.len().min(16) {
            let mut changed = false;
            for e in &spec.edges {
                if e.from == e.to {
                    continue;
                }
                let src_l = layer_of.get(&e.from).copied().unwrap_or(0);
                let dst_l = layer_of.get(&e.to).copied().unwrap_or(0);
                if dst_l <= src_l && src_l < 10 {
                    layer_of.insert(e.to.clone(), src_l + 1);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    let mut columns: BTreeMap<usize, Vec<&ArchNode>> = BTreeMap::new();
    for node in &spec.nodes {
        let l = layer_of.get(&node.id).copied().unwrap_or(0);
        columns.entry(l).or_default().push(node);
    }

    let box_w = 190.0f64;
    let box_h = 62.0f64;
    let col_gap = 78.0f64;
    let row_gap = 28.0f64;
    let top_pad = if spec.title.is_some() { 68.0 } else { 32.0 };
    let left_pad = 36.0;

    let max_rows = columns.values().map(Vec::len).max().unwrap_or(1);
    let n_cols = columns.len().max(1);
    let width = left_pad * 2.0 + (n_cols as f64) * box_w + ((n_cols - 1) as f64) * col_gap;
    let height = top_pad + 36.0 + (max_rows as f64) * box_h + ((max_rows - 1) as f64) * row_gap;

    let mut positions: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for (ci, (_, nodes)) in columns.iter().enumerate() {
        let x = left_pad + (ci as f64) * (box_w + col_gap);
        for (ri, node) in nodes.iter().enumerate() {
            let y = top_pad + (ri as f64) * (box_h + row_gap);
            positions.insert(node.id.clone(), (x, y));
        }
    }

    let mut svg = String::new();
    if let Some(title) = spec.title.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = writeln!(
            svg,
            "<text x=\"36\" y=\"38\" fill=\"{}\" font-size=\"18\" font-weight=\"700\">{}</text>",
            pal.fg,
            xml_esc(title)
        );
    }

    for edge in &spec.edges {
        if let (Some(&(sx, sy)), Some(&(tx, ty))) =
            (positions.get(&edge.from), positions.get(&edge.to))
        {
            let (x1, y1) = (sx + box_w, sy + box_h / 2.0);
            let (x2, y2) = (tx, ty + box_h / 2.0);
            let mx = (x1 + x2) / 2.0;
            let dash = if edge.dashed {
                " stroke-dasharray=\"5,4\""
            } else {
                ""
            };
            let _ = writeln!(
                svg,
                "<path d=\"M {x1:.1} {y1:.1} C {mx:.1} {y1:.1}, {mx:.1} {y2:.1}, {x2:.1} {y2:.1}\" \
                 fill=\"none\" stroke=\"{}\" stroke-width=\"1.8\"{dash} marker-end=\"url(#arrow)\"/>",
                pal.fg_muted
            );
            if let Some(lbl) = edge.label.as_deref().filter(|s| !s.trim().is_empty()) {
                let _ = writeln!(
                    svg,
                    "<text x=\"{mx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"10\">{}</text>",
                    (y1 + y2) / 2.0 - 6.0,
                    pal.fg_muted,
                    xml_esc(lbl)
                );
            }
        }
    }

    for (idx, node) in spec.nodes.iter().enumerate() {
        let &(x, y) = &positions[&node.id];
        let accent = pal.series[layer_of.get(&node.id).copied().unwrap_or(idx) % pal.series.len()];
        let _ = writeln!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{box_w}\" height=\"{box_h}\" rx=\"10\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
            pal.surface, pal.border
        );
        let _ = writeln!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"5\" height=\"{box_h}\" rx=\"2\" fill=\"{accent}\"/>"
        );
        let _ = writeln!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{}\" font-size=\"13\" font-weight=\"600\">{}</text>",
            x + 16.0,
            y + if node.subtitle.is_some() { 26.0 } else { 36.0 },
            pal.fg,
            xml_esc(&node.label)
        );
        if let Some(sub) = node.subtitle.as_deref().filter(|s| !s.trim().is_empty()) {
            let _ = writeln!(
                svg,
                "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"{}\" font-size=\"10\">{}</text>",
                x + 16.0,
                y + 45.0,
                pal.fg_muted,
                xml_esc(sub)
            );
        }
    }

    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\" style=\"font-family:Inter,-apple-system,BlinkMacSystemFont,Segoe UI,sans-serif\">\n\
         <defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\">\
         <path d=\"M 0 1 L 10 5 L 0 9 z\" fill=\"{}\"/></marker></defs>\n\
         <rect width=\"100%\" height=\"100%\" rx=\"12\" fill=\"{}\"/>\n\
         {svg}</svg>\n",
        pal.fg_muted, pal.bg
    ))
}

/// 扫描仓库 Cargo/npm workspace 内部模块依赖并输出 Mermaid + SVG 架构图。
pub fn scan_repo_dependency_graph(root: &Path, default_theme: &str) -> Result<Value, String> {
    let cargo_root = root.join("Cargo.toml");
    let mut nodes: Vec<ArchNode> = Vec::new();
    let mut edges: Vec<ArchEdge> = Vec::new();
    let mut pkg_names: BTreeSet<String> = BTreeSet::new();
    let mut parsed_manifests: Vec<(String, toml::Value)> = Vec::new();

    if cargo_root.is_file() {
        for entry in WalkDir::new(root)
            .max_depth(4)
            .into_iter()
            .filter_entry(|e| {
                let n = e.file_name().to_string_lossy();
                n != "target" && n != "node_modules" && n != ".git"
            })
            .flatten()
        {
            if entry.file_name() == "Cargo.toml"
                && entry.path().is_file()
                && let Ok(text) = std::fs::read_to_string(entry.path())
                && let Ok(val) = toml::from_str::<toml::Value>(&text)
                && let Some(pkg) = val
                    .get("package")
                    .and_then(|p| p.get("name"))
                    .and_then(|n| n.as_str())
            {
                pkg_names.insert(pkg.to_string());
                parsed_manifests.push((pkg.to_string(), val));
            }
        }
        for (pkg, val) in &parsed_manifests {
            nodes.push(ArchNode {
                id: sanitize_id(pkg),
                label: pkg.clone(),
                layer: None,
                subtitle: Some("Rust crate".to_string()),
            });
            for sec in ["dependencies", "dev-dependencies"] {
                if let Some(tbl) = val.get(sec).and_then(|d| d.as_table()) {
                    for dep in tbl.keys() {
                        if pkg_names.contains(dep) && dep != pkg {
                            edges.push(ArchEdge {
                                from: sanitize_id(pkg),
                                to: sanitize_id(dep),
                                label: None,
                                dashed: sec == "dev-dependencies",
                            });
                        }
                    }
                }
            }
        }
    }

    if nodes.is_empty() {
        return Err(format!(
            "在 {} 下未检测到支持自动构图的 Cargo/workspace 包清单",
            root.display()
        ));
    }

    let mut mermaid = String::from("flowchart LR\n");
    for n in &nodes {
        let _ = writeln!(mermaid, "  {}[\"{}\"]", n.id, n.label.replace('"', "'"));
    }
    for e in &edges {
        let arrow = if e.dashed { "-.->" } else { "-->" };
        let _ = writeln!(mermaid, "  {} {arrow} {}", e.from, e.to);
    }

    let svg = render_arch_svg(
        &ArchSpec {
            title: Some("Workspace Crate Dependencies".to_string()),
            nodes: nodes.clone(),
            edges: edges.clone(),
            theme: None,
        },
        default_theme,
    )?;

    Ok(json!({
        "packageCount": nodes.len(),
        "edgeCount": edges.len(),
        "mermaid": mermaid,
        "svg": svg,
    }))
}

fn sanitize_id(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}
