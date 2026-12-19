//! Mermaid 严格语法静态检查与常见渲染坑自动修复器。

use regex::Regex;
use serde_json::{Value, json};

const SUPPORTED_HEADERS: &[&str] = &[
    "flowchart",
    "graph",
    "sequencediagram",
    "statediagram-v2",
    "statediagram",
    "classdiagram",
    "erdiagram",
    "xychart-beta",
    "gantt",
    "pie",
];

/// 检查 Mermaid 图表文本并生成可执行修复建议与自动修复版源码。
pub fn validate_and_repair_mermaid(source: &str, strict: bool) -> Value {
    let lines: Vec<&str> = source.lines().collect();
    let mut diagnostics: Vec<Value> = Vec::new();

    let first_non_empty = lines.iter().enumerate().find(|(_, l)| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with("%%")
    });

    let Some((header_idx, header_line)) = first_non_empty else {
        return json!({
            "valid": false,
            "diagnostics": [{ "line": 1, "severity": "error", "message": "Mermaid 内容为空" }],
            "fixedSource": source,
        });
    };

    let header_kw = header_line
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_flowchart = header_kw == "flowchart" || header_kw == "graph";
    let is_sequence = header_kw == "sequencediagram";

    if !SUPPORTED_HEADERS.contains(&header_kw.as_str()) {
        diagnostics.push(json!({
            "line": header_idx + 1,
            "severity": if strict { "error" } else { "warning" },
            "message": format!("图表类型 `{header_kw}` 在严格客户端/Mermaid 光栅器中可能不受支持，推荐改用 flowchart / sequenceDiagram / stateDiagram-v2 / classDiagram / erDiagram / xychart-beta")
        }));
    }

    let html_re = Regex::new(r"(?i)</?(br|b|i|strong|em|div|span|p)\s*/?>").ok();
    let bracket_label_re = Regex::new(r#"([A-Za-z0-9_.-]+)\[([^\[\]"\n]+)\]"#).ok();

    let mut open_blocks = 0isize;
    let mut fixed_lines = Vec::with_capacity(lines.len());

    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        let mut repaired = (*raw_line).to_string();

        if trimmed.is_empty() || trimmed.starts_with("%%") {
            fixed_lines.push(repaired);
            continue;
        }

        if let Some(re) = &html_re
            && re.is_match(trimmed)
        {
            diagnostics.push(json!({
                "line": line_no,
                "severity": "warning",
                "message": "节点标签内出现 HTML 标签（如 <br>），部分原生光栅器会报错或原样显示；已自动替换为空格/换行分隔"
            }));
            repaired = re.replace_all(&repaired, " ").into_owned();
        }

        if is_flowchart {
            if trimmed.starts_with("subgraph ") || trimmed == "subgraph" {
                open_blocks += 1;
            } else if trimmed == "end" {
                open_blocks -= 1;
                if open_blocks < 0 {
                    diagnostics.push(json!({
                        "line": line_no,
                        "severity": "error",
                        "message": "多余的 `end` 语句（缺少对应的 `subgraph`）"
                    }));
                }
            }

            if let Some(re) = &bracket_label_re {
                let before = repaired.clone();
                let replaced = re.replace_all(&before, |caps: &regex::Captures<'_>| {
                    let id = &caps[1];
                    let label = &caps[2];
                    if label.contains('(')
                        || label.contains(')')
                        || label.contains(':')
                        || label.contains('/')
                        || label.contains('&')
                    {
                        let escaped = label.replace('"', "'");
                        format!("{id}[\"{escaped}\"]")
                    } else {
                        caps[0].to_string()
                    }
                });
                if replaced != before {
                    diagnostics.push(json!({
                        "line": line_no,
                        "severity": "warning",
                        "message": "节点文本含未加引号的括号/冒号/斜杠，容易触发 Mermaid 语法解析错误；已自动加双引号包裹"
                    }));
                    repaired = replaced.into_owned();
                }
            }
        } else if is_sequence {
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("alt ")
                || lower.starts_with("loop ")
                || lower.starts_with("opt ")
                || lower.starts_with("par ")
                || lower.starts_with("critical ")
            {
                open_blocks += 1;
            } else if lower == "end" {
                open_blocks -= 1;
            }
        }

        if has_unbalanced_double_quotes(&repaired) {
            diagnostics.push(json!({
                "line": line_no,
                "severity": "error",
                "message": "双引号数量不成对"
            }));
        }

        fixed_lines.push(repaired);
    }

    if open_blocks > 0 {
        diagnostics.push(json!({
            "line": lines.len(),
            "severity": "error",
            "message": format!("有 {open_blocks} 个代码块（subgraph/alt/loop）缺少闭合 `end`")
        }));
        for _ in 0..open_blocks {
            fixed_lines.push("end".to_string());
        }
    }

    let has_error = diagnostics.iter().any(|d| d["severity"] == "error");

    json!({
        "valid": !has_error && (!strict || diagnostics.is_empty()),
        "diagramType": header_kw,
        "diagnosticCount": diagnostics.len(),
        "diagnostics": diagnostics,
        "fixedSource": fixed_lines.join("\n"),
    })
}

fn has_unbalanced_double_quotes(line: &str) -> bool {
    let count = line.chars().filter(|&c| c == '"').count();
    count % 2 == 1
}
