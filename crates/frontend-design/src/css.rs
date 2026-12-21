//! 宽容的样式声明解析：CSS / SCSS / LESS，以及单文件组件里截出来的 `<style>` 块和内联 `style`。
//!
//! 解析结果是全量持有的（`String`），这样注释可以在解析前整体抹掉，调用方不必为生命周期操心。

use std::ops::Range;

use crate::color::{Rgba, extract_colors, parse_color};

/// 一条声明，例如 `outline: none`。
#[derive(Debug, Clone)]
pub struct Declaration {
    /// 属性名（小写），自定义属性保留 `--` 前缀，SCSS 变量保留 `$`。
    pub property: String,
    /// 值（已去空白、抹掉注释、去掉结尾的 `!important`）。
    pub value: String,
    /// 值整体就是一个颜色时的解析结果。
    pub solid: Option<Rgba>,
    /// 值里出现的全部颜色字面量：`(在 value 里的字节区间, 颜色)`。
    pub colors: Vec<(Range<usize>, Rgba)>,
    /// 声明所在行（从 1 开始）。
    pub line: usize,
}

impl Declaration {
    pub fn new(property: &str, value: &str, line: usize) -> Self {
        Self {
            property: property.to_ascii_lowercase(),
            value: value.to_string(),
            solid: parse_color(value),
            colors: extract_colors(value),
            line,
        }
    }

    pub fn is(&self, property: &str) -> bool {
        self.property == property
    }
}

/// 一个规则块及其声明；嵌套时 `parents` 由外到内记录外层选择器与 at-rule 前言。
#[derive(Debug, Clone)]
pub struct Rule {
    /// 选择器或 at-rule 前言（已去空白）。
    pub selector: String,
    /// 规则所在的行（前言第一个非空白字符处）。
    pub line: usize,
    pub parents: Vec<String>,
    pub declarations: Vec<Declaration>,
}

impl Rule {
    /// 该规则里最后一条同名声明（同一规则里后写的生效）。
    pub fn get(&self, property: &str) -> Option<&Declaration> {
        self.declarations
            .iter()
            .rev()
            .find(|declaration| declaration.is(property))
    }
}

struct OpenBlock {
    selector: String,
    line: usize,
    parents: Vec<String>,
    declarations: Vec<Declaration>,
}

pub fn parse_css(src: &str) -> Vec<Rule> {
    parse_css_at(src, 0)
}

/// 解析样式文本。`line_base` 是这段文本之前已经占掉的行数：
/// 解析单文件组件里截出来的 `<style>` 块时用它把行号还原成整个文件里的行号。
pub fn parse_css_at(src: &str, line_base: usize) -> Vec<Rule> {
    let text = blank_comments(src);
    let bytes = text.as_bytes();
    let newlines: Vec<usize> = bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .map(|(at, _)| at)
        .collect();
    let line_of = |pos: usize| newlines.partition_point(|&at| at < pos) + 1 + line_base;

    let mut rules: Vec<Rule> = Vec::new();
    let mut stack: Vec<OpenBlock> = Vec::new();
    // 顶层的 SCSS 变量（`$primary: #333;`）不在任何规则里，单独收成一个规则
    let mut variables: Vec<Declaration> = Vec::new();
    let mut buf_start = 0usize;
    let mut paren = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;

    macro_rules! statement {
        ($end:expr) => {{
            let raw = &text[buf_start..$end];
            let start = buf_start + (raw.len() - raw.trim_start().len());
            let stmt = text[start..$end].trim_end();
            if !stmt.is_empty()
                && let Some(declaration) = statement_declaration(stmt, line_of(start))
            {
                match stack.last_mut() {
                    Some(block) => block.declarations.push(declaration),
                    None if declaration.property.starts_with('$') => variables.push(declaration),
                    None => {}
                }
            }
        }};
    }

    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(active) = quote {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == active {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'{' if paren == 0 => {
                let raw = &text[buf_start..i];
                let start = buf_start + (raw.len() - raw.trim_start().len());
                stack.push(OpenBlock {
                    selector: raw.trim().to_string(),
                    line: line_of(start),
                    parents: stack.iter().map(|block| block.selector.clone()).collect(),
                    declarations: Vec::new(),
                });
                buf_start = i + 1;
            }
            b';' if paren == 0 => {
                statement!(i);
                buf_start = i + 1;
            }
            b'}' if paren == 0 => {
                statement!(i);
                if let Some(block) = stack.pop()
                    && !block.declarations.is_empty()
                {
                    rules.push(Rule {
                        selector: block.selector,
                        line: block.line,
                        parents: block.parents,
                        declarations: block.declarations,
                    });
                }
                buf_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if buf_start < bytes.len() {
        statement!(bytes.len());
    }
    if !variables.is_empty() {
        rules.push(Rule {
            selector: "$variables".to_string(),
            line: 0,
            parents: Vec::new(),
            declarations: variables,
        });
    }
    rules
}

/// 解析内联 `style="..."` 属性里的声明；行号取元素所在行。
pub fn parse_inline_style(style: &str, line: usize) -> Vec<Declaration> {
    split_top_level(style, |byte| byte == b';')
        .iter()
        .filter_map(|stmt| statement_declaration(stmt.trim(), line))
        .collect()
}

/// 按顶层分隔符切分，跳过括号与引号里的内容，丢掉空片段。
pub fn split_top_level(value: &str, is_separator: impl Fn(u8) -> bool) -> Vec<&str> {
    let bytes = value.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut start = 0usize;
    for (at, &byte) in bytes.iter().enumerate() {
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            _ if depth == 0 && is_separator(byte) => {
                if at > start {
                    parts.push(&value[start..at]);
                }
                start = at + 1;
            }
            _ => {}
        }
    }
    if start < bytes.len() {
        parts.push(&value[start..]);
    }
    parts
}

fn statement_declaration(stmt: &str, line: usize) -> Option<Declaration> {
    // 顶层才有声明，所以走到这里的语句不会是选择器；值里的冒号都在第一个冒号之后
    let colon = stmt.find(':')?;
    let (property, value) = (stmt[..colon].trim(), stmt[colon + 1..].trim());
    if property.is_empty() || property.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return None;
    }
    let value = match value.to_ascii_lowercase().rfind("!important") {
        Some(at) => value[..at].trim(),
        None => value,
    };
    Some(Declaration::new(property, value, line))
}

/// 把注释换成等长的空格（保留换行），这样行号与字节偏移都不变。
///
/// SCSS / LESS 的 `//` 只在语句开头，或当前语句已经过了冒号（声明值 / 选择器）时才当作行注释，
/// 这样 `url(http://x)` 里的 `//` 不会被误伤。
fn blank_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut paren = 0usize;
    let mut quote: Option<u8> = None;
    let mut saw_colon = false;
    let mut last: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(active) = quote {
            let ch = src[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            if byte == b'\\' {
                let escaped = src[i..].chars().next().unwrap_or(' ');
                out.push(escaped);
                i += escaped.len_utf8();
            } else if byte == active {
                quote = None;
            }
            continue;
        }
        let block_comment = byte == b'/' && bytes.get(i + 1) == Some(&b'*');
        // 语句开头（上一个有效字符是 `{` `;` `}` 或还没有字符），或当前语句已经过了冒号
        let statement_start = last.is_none_or(|previous| matches!(previous, b'{' | b';' | b'}'));
        let line_comment = byte == b'/'
            && bytes.get(i + 1) == Some(&b'/')
            && paren == 0
            && (statement_start || saw_colon);
        if block_comment || line_comment {
            let end = if block_comment {
                (i + 2..bytes.len().saturating_sub(1))
                    .find(|&at| bytes[at] == b'*' && bytes[at + 1] == b'/')
                    .map_or(bytes.len(), |at| at + 2)
            } else {
                src[i..].find('\n').map_or(bytes.len(), |at| i + at)
            };
            out.extend(
                bytes[i..end]
                    .iter()
                    .map(|&byte| if byte == b'\n' { '\n' } else { ' ' }),
            );
            i = end;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b':' => saw_colon = true,
            b'{' | b';' | b'}' => saw_colon = false,
            _ => {}
        }
        if !byte.is_ascii_whitespace() {
            last = Some(byte);
        }
        let ch = src[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decls(src: &str) -> Vec<(String, String, usize)> {
        parse_css(src)
            .iter()
            .flat_map(|rule| {
                rule.declarations
                    .iter()
                    .map(|declaration| {
                        (
                            declaration.property.clone(),
                            declaration.value.clone(),
                            declaration.line,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn comments_urls_vars_and_nested_blocks() {
        let src = ".a { /* c */ color: red !important; /* keep\n newline */ }\n// note\n@layer base {\n  \
                   .b { padding: 0; }\n}\n.a { background: url(http://x/y.png); }\n$primary: #333;\n\
                   .x { width: calc(100% - 8px); }\n.c { /* a */ color: /* b */ blue; }\n";
        let found = decls(src);
        assert!(
            found.contains(&("color".into(), "red".into(), 1)),
            "{found:?}"
        );
        assert!(
            found.contains(&("padding".into(), "0".into(), 5)),
            "{found:?}"
        );
        assert!(
            found.contains(&("background".into(), "url(http://x/y.png)".into(), 7)),
            "{found:?}"
        );
        assert!(
            found.contains(&("$primary".into(), "#333".into(), 8)),
            "{found:?}"
        );
        assert!(
            found.contains(&("width".into(), "calc(100% - 8px)".into(), 9)),
            "{found:?}"
        );
        assert!(
            found.contains(&("color".into(), "blue".into(), 10)),
            "{found:?}"
        );
    }

    #[test]
    fn nested_rules_remember_their_parents() {
        let src =
            "@media (prefers-reduced-motion: reduce) {\n  .card:hover { transition: none; }\n}\n";
        let rules = parse_css(src);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].selector, ".card:hover");
        assert_eq!(
            rules[0].parents,
            ["@media (prefers-reduced-motion: reduce)"]
        );
        assert_eq!(rules[0].line, 2);
    }

    #[test]
    fn inline_style_is_split_on_top_level_semicolons() {
        let found = parse_inline_style("color:#333;background:url(\"a;b.png\");", 4);
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].value.as_str(), found[1].value.as_str()),
            ("#333", "url(\"a;b.png\")")
        );
        assert_eq!(
            found[0].solid.map(|color| color.hex()),
            Some("#333333".into())
        );
        assert!(found[1].colors.is_empty());
    }

    #[test]
    fn top_level_split_skips_parens_and_quotes() {
        let parts = split_top_level("0  calc(1px + 2px) \"a b\"", |byte| {
            byte.is_ascii_whitespace()
        });
        assert_eq!(parts, ["0", "calc(1px + 2px)", "\"a b\""]);
        let families = split_top_level("Inter, \"Roboto Mono\", monospace", |byte| byte == b',');
        assert_eq!(families, ["Inter", " \"Roboto Mono\"", " monospace"]);
    }

    #[test]
    fn quoted_unicode_values_keep_their_bytes() {
        let found = parse_css(".a { content: \"中文 // 不是注释\"; }");
        assert_eq!(found[0].declarations[0].value, "\"中文 // 不是注释\"");
        assert_eq!(
            blank_comments("/* 注释 */ .a{color:red}").len(),
            "/* 注释 */ .a{color:red}".len()
        );
    }
}
