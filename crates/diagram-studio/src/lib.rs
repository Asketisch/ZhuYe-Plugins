//! `zhuye_diagram_studio` —— 矢量 SVG 数据图表、分层架构图与 Mermaid 语法修复 MCP 服务。

pub mod arch;
pub mod charts;
pub mod config;
pub mod mermaid;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, mutating_tool, opt_bool, opt_str, readonly_tool, req_str, resolve_path,
    tool_json_result,
};

use crate::arch::{ArchSpec, render_arch_svg, scan_repo_dependency_graph};
use crate::charts::{ChartSpec, render_chart_svg};
use crate::config::DiagramConfig;
use crate::mermaid::validate_and_repair_mermaid;

/// 暴露全部 `diagram_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "diagram_validate_mermaid",
                "离线校验 Mermaid 图表语法（flowchart/sequence/state/class/er/xychart-beta/gantt/pie），识别未加引号的括号/HTML 标签/未闭合块并返回自动修复版源码。",
                json!({
                    "type": "object",
                    "properties": {
                        "source": { "type": "string", "description": "Mermaid 源码文本" },
                        "strict": { "type": "boolean" }
                    },
                    "required": ["source"]
                }),
            ),
            mutating_tool(
                "diagram_chart_svg",
                "纯 Rust 生成高质量主题化矢量 SVG 数据图表（bar/grouped_bar/stacked_bar/line/area/scatter/pie/donut/heatmap/gantt），可选写入 .svg 文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "chart_type": { "type": "string" },
                        "title": { "type": "string" },
                        "subtitle": { "type": "string" },
                        "labels": { "type": "array", "items": { "type": "string" } },
                        "series": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "values": { "type": "array", "items": { "type": "number" } }
                                },
                                "required": ["name", "values"]
                            }
                        },
                        "matrix": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } },
                        "y_labels": { "type": "array", "items": { "type": "string" } },
                        "gantt": { "type": "array" },
                        "theme": { "type": "string", "enum": ["zhuye-dark", "zhuye-light", "minimal-print"] },
                        "unit": { "type": "string" },
                        "width": { "type": "integer" },
                        "height": { "type": "integer" },
                        "output_path": { "type": "string", "description": "可选保存 .svg 文件路径；省略时仅返回 SVG 字符串" }
                    },
                    "required": ["chart_type"]
                }),
                false,
            ),
            mutating_tool(
                "diagram_arch_svg",
                "根据节点与有向边自动拓扑分层并生成干净的矢量架构图 SVG，支持可选写盘保存。",
                json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "nodes": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string" },
                                    "label": { "type": "string" },
                                    "layer": { "type": "integer" },
                                    "subtitle": { "type": "string" }
                                },
                                "required": ["id", "label"]
                            }
                        },
                        "edges": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "from": { "type": "string" },
                                    "to": { "type": "string" },
                                    "label": { "type": "string" },
                                    "dashed": { "type": "boolean" }
                                },
                                "required": ["from", "to"]
                            }
                        },
                        "theme": { "type": "string", "enum": ["zhuye-dark", "zhuye-light", "minimal-print"] },
                        "output_path": { "type": "string" }
                    },
                    "required": ["nodes"]
                }),
                false,
            ),
            readonly_tool(
                "diagram_repo_graph",
                "自动扫描仓库内部包清单（Cargo workspace 等）生成模块依赖 Mermaid 源码与矢量 SVG 架构图。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "工作区仓库根目录绝对路径（请勿省略用 .）" }
                    },
                    "required": ["root_path"]
                }),
            ),
        ]
    })
}

/// 分派 `diagram_*` 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &DiagramConfig) -> Value {
    match name {
        "diagram_validate_mermaid" => tool_json_result(handle_validate_mermaid(args, cfg)),
        "diagram_chart_svg" => tool_json_result(handle_chart_svg(args, cfg)),
        "diagram_arch_svg" => tool_json_result(handle_arch_svg(args, cfg)),
        "diagram_repo_graph" => tool_json_result(handle_repo_graph(args, cfg)),
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

fn handle_validate_mermaid(args: &Value, cfg: &DiagramConfig) -> Result<Value, String> {
    let source = req_str(args, "source")?;
    let strict = opt_bool(args, "strict", cfg.strict_mermaid);
    Ok(validate_and_repair_mermaid(source, strict))
}

fn handle_chart_svg(args: &Value, cfg: &DiagramConfig) -> Result<Value, String> {
    let spec: ChartSpec =
        serde_json::from_value(args.clone()).map_err(|e| format!("解析图表规格失败: {e}"))?;
    let svg = render_chart_svg(&spec, &cfg.default_theme)?;
    if let Some(out) = opt_str(args, "output_path") {
        let path = resolve_path(out, false)?;
        atomic_write_bytes(&path, svg.as_bytes())?;
        return Ok(json!({
            "outputPath": path.display().to_string(),
            "bytes": svg.len(),
            "svg": svg,
        }));
    }
    Ok(json!({ "bytes": svg.len(), "svg": svg }))
}

fn handle_arch_svg(args: &Value, cfg: &DiagramConfig) -> Result<Value, String> {
    let spec: ArchSpec =
        serde_json::from_value(args.clone()).map_err(|e| format!("解析架构图规格失败: {e}"))?;
    let svg = render_arch_svg(&spec, &cfg.default_theme)?;
    if let Some(out) = opt_str(args, "output_path") {
        let path = resolve_path(out, false)?;
        atomic_write_bytes(&path, svg.as_bytes())?;
        return Ok(json!({
            "outputPath": path.display().to_string(),
            "bytes": svg.len(),
            "svg": svg,
        }));
    }
    Ok(json!({ "bytes": svg.len(), "svg": svg }))
}

fn handle_repo_graph(args: &Value, cfg: &DiagramConfig) -> Result<Value, String> {
    let root = resolve_path(req_str(args, "root_path")?, false)?;
    scan_repo_dependency_graph(&root, &cfg.default_theme)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn mermaid_linter_repairs_unquoted_parens_and_unclosed_subgraph() {
        let raw = "flowchart TD\n  subgraph core\n  A[API Gateway (v2)] --> B[Auth<br>Service]";
        let res = validate_and_repair_mermaid(raw, true);
        assert_eq!(res["valid"], json!(false));
        let fixed = res["fixedSource"].as_str().unwrap();
        assert!(fixed.contains("A[\"API Gateway (v2)\"]"));
        assert!(fixed.ends_with("\nend"));
    }

    #[test]
    fn charts_and_arch_render_valid_svg() {
        let dir = TempDir::new().unwrap();
        let cfg = DiagramConfig::default();
        let out_svg = dir.path().join("perf.svg");

        let bar = dispatch_tool(
            "diagram_chart_svg",
            &json!({
                "chart_type": "grouped_bar",
                "title": "Latency Comparison",
                "labels": ["P50", "P95", "P99"],
                "series": [
                    { "name": "v1", "values": [12.0, 45.0, 110.0] },
                    { "name": "v2", "values": [8.0, 22.0, 52.0] }
                ],
                "unit": "ms",
                "output_path": out_svg.to_str().unwrap()
            }),
            &cfg,
        );
        assert_eq!(bar["isError"], json!(false));
        let saved = std::fs::read_to_string(&out_svg).unwrap();
        assert!(saved.starts_with("<svg "));
        assert!(saved.contains("Latency Comparison"));

        let arch = dispatch_tool(
            "diagram_arch_svg",
            &json!({
                "title": "Desktop Flow",
                "nodes": [
                    { "id": "ui", "label": "GPUI Shell" },
                    { "id": "host", "label": "desktop-host" },
                    { "id": "mcp", "label": "MCP Plugin" }
                ],
                "edges": [
                    { "from": "ui", "to": "host", "label": "HostRuntime" },
                    { "from": "host", "to": "mcp", "label": "stdio JSON-RPC", "dashed": true }
                ]
            }),
            &cfg,
        );
        assert_eq!(arch["isError"], json!(false));
        assert!(
            arch["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("<svg ")
        );
    }
}
