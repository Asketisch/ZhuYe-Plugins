//! 内置零依赖检查：对任何文本文件都会跑，不依赖项目配置或外部工具。
//!
//! 只报告能从文本本身确定的事实（行尾、缩进、冲突标记、JSON / TOML 语法），不猜测风格偏好。

use serde::{Deserialize, Serialize};

pub const TOOL: &str = "builtin";
/// 行尾空白逐行列出的上限，超出部分只报数量。
const MAX_WHITESPACE_LINES: usize = 5;

/// 一条诊断。`line` / `column` 从 1 开始，0 表示整文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub tool: String,
    pub code: String,
    /// `error` / `warning` / `info`
    pub severity: String,
    pub line: u64,
    pub column: u64,
    pub message: String,
    /// 格式化器能自动修掉。
    pub fixable: bool,
}

impl Diagnostic {
    pub fn new(
        tool: &str,
        code: &str,
        severity: &str,
        line: u64,
        column: u64,
        message: impl Into<String>,
        fixable: bool,
    ) -> Self {
        Self {
            tool: tool.to_string(),
            code: code.to_string(),
            severity: severity.to_string(),
            line,
            column,
            message: message.into(),
            fixable,
        }
    }

    /// 不含正文的身份：同一条诊断无论措辞怎么变都算「已报告过」。
    pub fn fingerprint(&self) -> String {
        format!("{}|{}|{}|{}", self.tool, self.code, self.line, self.column)
    }

    /// 按位置排序用的键。
    pub fn sort_key(&self) -> (u64, u64, String) {
        (
            self.line,
            self.column,
            format!("{}|{}", self.tool, self.code),
        )
    }
}

/// 小写、不含点的扩展名。
pub fn extension(file: &str) -> String {
    std::path::Path::new(file)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn line_of_offset(text: &str, offset: usize) -> u64 {
    text[..offset.min(text.len())].matches('\n').count() as u64 + 1
}

fn mixed_indentation(text: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut first_style: Option<bool> = None; // true = 空格，false = 制表符
    for (i, line) in text.lines().enumerate() {
        let leading: String = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        if leading.is_empty() || line.trim().is_empty() {
            continue;
        }
        let n = i as u64 + 1;
        if leading.contains(' ') && leading.contains('\t') {
            out.push(Diagnostic::new(
                TOOL,
                "mixed-indentation",
                "warning",
                n,
                1,
                "同一行缩进里空格与制表符混用",
                true,
            ));
            continue;
        }
        let style = leading.starts_with(' ');
        match first_style {
            None => first_style = Some(style),
            Some(first) if first != style => {
                out.push(Diagnostic::new(
                    TOOL,
                    "mixed-indentation",
                    "warning",
                    n,
                    1,
                    format!(
                        "缩进风格不一致：文件前面用{}，这里用{}",
                        if first { "空格" } else { "制表符" },
                        if style { "空格" } else { "制表符" }
                    ),
                    true,
                ));
                // 只在风格首次变化处提示一次
                break;
            }
            Some(_) => {}
        }
    }
    out
}

fn conflict_markers(text: &str) -> Vec<Diagnostic> {
    let lines: Vec<&str> = text.lines().collect();
    let has_branch = lines
        .iter()
        .any(|l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> "));
    let mut out = Vec::new();
    if !has_branch {
        return out;
    }
    for (i, line) in lines.iter().enumerate() {
        let kind = if line.starts_with("<<<<<<< ") || line.starts_with("<<<<<<<\t") {
            Some("<<<<<<<")
        } else if line.starts_with(">>>>>>> ") || line.starts_with(">>>>>>>\t") {
            Some(">>>>>>>")
        } else if *line == "=======" {
            Some("=======")
        } else {
            None
        };
        if let Some(marker) = kind {
            out.push(Diagnostic::new(
                TOOL,
                "merge-conflict-marker",
                "error",
                i as u64 + 1,
                1,
                format!("未解决的合并冲突标记 `{marker}`"),
                false,
            ));
        }
    }
    out
}

fn json_syntax(name: &str, text: &str) -> Option<Diagnostic> {
    // tsconfig / jsconfig 按 JSONC 约定允许注释与尾逗号
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("tsconfig") || lower.starts_with("jsconfig") {
        return None;
    }
    let err = serde_json::from_str::<serde_json::Value>(text).err()?;
    Some(Diagnostic::new(
        TOOL,
        "json-syntax",
        "error",
        err.line() as u64,
        err.column() as u64,
        format!("JSON 语法错误：{err}"),
        false,
    ))
}

fn toml_syntax(text: &str) -> Option<Diagnostic> {
    let err = toml::from_str::<toml::Value>(text).err()?;
    let offset = err.span().map_or(0, |s| s.start);
    Some(Diagnostic::new(
        TOOL,
        "toml-syntax",
        "error",
        line_of_offset(text, offset),
        0,
        format!("TOML 语法错误：{}", err.message()),
        false,
    ))
}

/// 内置检查入口：按「换行 → 行尾 → 缩进 → 冲突标记 → 语法」的顺序给出诊断。
pub fn builtin_checks(file: &str, text: &str) -> Vec<Diagnostic> {
    if text.is_empty() {
        return Vec::new();
    }
    let ext = extension(file);
    let mut out = Vec::new();

    if !text.ends_with('\n') {
        let last = text.lines().count().max(1) as u64;
        out.push(Diagnostic::new(
            TOOL,
            "missing-final-newline",
            "warning",
            last,
            0,
            "文件末尾缺少换行",
            true,
        ));
    }

    let crlf = text.matches("\r\n").count();
    let bare_lf = text.matches('\n').count() - crlf;
    if crlf > 0 && bare_lf > 0 {
        let first = text
            .split_inclusive('\n')
            .position(|l| l.ends_with('\n') && !l.ends_with("\r\n"))
            .map_or(0, |i| i as u64 + 1);
        out.push(Diagnostic::new(
            TOOL,
            "mixed-line-endings",
            "warning",
            first,
            0,
            format!("换行符混用：{crlf} 行 CRLF、{bare_lf} 行 LF"),
            true,
        ));
    }

    // Markdown 的行尾双空格是硬换行
    if ext != "md" && ext != "markdown" && ext != "text" {
        let mut offenders: Vec<u64> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| *l != l.trim_end_matches([' ', '\t']))
            .map(|(i, _)| i as u64 + 1)
            .collect();
        let total = offenders.len();
        offenders.truncate(MAX_WHITESPACE_LINES);
        for (idx, line) in offenders.iter().enumerate() {
            let rest = total.saturating_sub(MAX_WHITESPACE_LINES);
            let message = if idx + 1 == MAX_WHITESPACE_LINES && total > MAX_WHITESPACE_LINES {
                format!("行尾空白（另有 {rest} 行）")
            } else {
                "行尾空白".to_string()
            };
            out.push(Diagnostic::new(
                TOOL,
                "trailing-whitespace",
                "warning",
                *line,
                0,
                message,
                true,
            ));
        }
    }

    out.extend(mixed_indentation(text));
    out.extend(conflict_markers(text));
    if ext == "json"
        && let Some(d) = json_syntax(file, text)
    {
        out.push(d);
    }
    if ext == "toml"
        && let Some(d) = toml_syntax(text)
    {
        out.push(d);
    }
    out
}
