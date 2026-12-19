//! 多语言轻量符号与调用/依赖关系提取器。

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

static RS_DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(fn|struct|enum|trait|type)\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("rs def regex")
});
static TS_DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(function|class|interface|type|enum)\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("ts def regex")
});
static PY_DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:async\s+)?(def|class)\s+([A-Za-z_][A-Za-z0-9_]*)").expect("py def regex")
});
static GO_DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(func|type)\s+(?:\([^)]*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)").expect("go def regex")
});
static CALL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]{2,})\s*\(").expect("call regex"));

const CALL_NOISE: &[&str] = &[
    "if",
    "for",
    "while",
    "match",
    "switch",
    "return",
    "catch",
    "sizeof",
    "Some",
    "None",
    "Ok",
    "Err",
    "vec",
    "format",
    "println",
    "eprintln",
    "assert",
    "assert_eq",
    "assert_ne",
    "panic",
    "require",
    "import",
    "super",
    "self",
    "this",
    "new",
    "print",
    "len",
    "range",
    "str",
    "int",
    "dict",
    "list",
    "set",
    "tuple",
    "type",
    "typeof",
    "await",
    "async",
    "function",
    "fn",
];

#[derive(Debug, Clone)]
pub struct ExtractedSymbol {
    pub name: String,
    pub kind: String,
    pub line: usize,
    pub signature: String,
}

#[derive(Debug, Clone)]
pub struct ExtractedEdge {
    pub src_sym: String,
    pub dst_sym: String,
    pub kind: String,
}

pub fn detect_lang(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "rs" => Some("Rust"),
        "ts" | "tsx" | "mts" | "cts" => Some("TypeScript"),
        "js" | "jsx" | "mjs" | "cjs" => Some("JavaScript"),
        "py" => Some("Python"),
        "go" => Some("Go"),
        _ => None,
    }
}

/// 从单个源文件提取符号定义与函数调用边（将调用归属于当前所在符号作用域）。
pub fn extract_file_graph(lang: &str, content: &str) -> (Vec<ExtractedSymbol>, Vec<ExtractedEdge>) {
    let def_re = match lang {
        "Rust" => &*RS_DEF_RE,
        "TypeScript" | "JavaScript" => &*TS_DEF_RE,
        "Python" => &*PY_DEF_RE,
        "Go" => &*GO_DEF_RE,
        _ => return (Vec::new(), Vec::new()),
    };

    let mut symbols = Vec::new();
    let mut edges = Vec::new();
    let mut seen_edges: HashSet<(String, String)> = HashSet::new();
    let mut current_sym = String::from("<module>");

    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*') {
            continue;
        }
        let line_no = idx + 1;
        let call_scan_slice = if let Some(cap) = def_re.captures(line) {
            let kind = cap[1].to_string();
            let name = cap[2].to_string();
            let sig: String = trimmed.chars().take(120).collect();
            symbols.push(ExtractedSymbol {
                name: name.clone(),
                kind: kind.clone(),
                line: line_no,
                signature: sig,
            });
            if matches!(kind.as_str(), "fn" | "function" | "def" | "func") {
                current_sym = name;
            }
            // 同行函数体（如 `pub fn a() { b(); }` 或 Python `def a(): b()`）也需提取调用边。
            let after_def = &line[cap.get(0).map_or(0, |m| m.end())..];
            if let Some(brace_pos) = after_def.find('{') {
                &after_def[brace_pos + 1..]
            } else if lang == "Python"
                && let Some(colon_pos) = after_def.find(':')
            {
                &after_def[colon_pos + 1..]
            } else {
                continue;
            }
        } else {
            line
        };
        for cap in CALL_RE.captures_iter(call_scan_slice) {
            let callee = &cap[1];
            if callee == current_sym || CALL_NOISE.contains(&callee) {
                continue;
            }
            let key = (current_sym.clone(), callee.to_string());
            if seen_edges.insert(key.clone()) {
                edges.push(ExtractedEdge {
                    src_sym: key.0,
                    dst_sym: key.1,
                    kind: "calls".to_string(),
                });
            }
        }
    }
    (symbols, edges)
}
