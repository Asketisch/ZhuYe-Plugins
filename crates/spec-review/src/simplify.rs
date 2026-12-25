//! `pi-simplify` + `ponytail` 风格最小改动与复杂度膨胀审计。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use crate::config::SpecReviewConfig;

static DEBUG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(dbg!\(|console\.log\(|debugger;|binding\.pry|pdb\.set_trace\()")
        .expect("debug regex")
});
static MARKER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(TODO|FIXME|HACK|XXX)\b").expect("marker regex"));
static FN_START_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:fn|function|def|func)\s+([A-Za-z_][A-Za-z0-9_]*)")
        .expect("fn start regex")
});
static UNSAFE_SUPPRESS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\.unwrap\(\)|except\s*:\s*pass|catch\s*\([^)]*\)\s*\{\s*\})")
        .expect("suppress regex")
});

/// 单条简化建议。
#[derive(Debug, Clone, Serialize)]
pub struct SimplifyFinding {
    pub file: String,
    pub line: usize,
    pub rule: &'static str,
    pub severity: &'static str,
    pub message: String,
    pub suggestion: &'static str,
}

/// 审计当前 `git diff`（或 `diff_text` 测试输入）中的冗余、调试残留、过度嵌套与重复代码块。
pub fn simplify_audit(
    repo_root: &Path,
    base_ref: Option<&str>,
    explicit_diff: Option<&str>,
    cfg: &SpecReviewConfig,
) -> Result<Value, String> {
    let diff = if let Some(d) = explicit_diff {
        d.to_string()
    } else {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(repo_root).arg("diff").arg("--unified=0");
        if let Some(b) = base_ref.filter(|s| !s.trim().is_empty()) {
            // 阻断以 `-` 开头或含空白/控制字符的 ref 被 git 解析为选项。
            if b.starts_with('-') || b.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(format!("无效的 Git ref：`{b}`"));
            }
            cmd.arg("--end-of-options").arg(b).arg("--");
        }
        let out = cmd
            .output()
            .map_err(|e| format!("执行 git diff 失败: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git diff 失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let mut findings = Vec::new();
    let mut current_file = String::new();
    let mut cur_line = 0usize;
    let mut added_lines = 0usize;
    let mut touched_src_files: HashSet<String> = HashSet::new();
    let mut touched_test_files: HashSet<String> = HashSet::new();
    let mut line_dups: HashMap<String, Vec<(String, usize)>> = HashMap::new();
    let mut cur_fn: Option<(String, usize, usize)> = None; // (name, start_line, count)

    let flush_fn = |f: &mut Option<(String, usize, usize)>,
                    file: &str,
                    max_len: usize,
                    out: &mut Vec<SimplifyFinding>| {
        if let Some((name, start, count)) = f.take()
            && count > max_len
        {
            out.push(SimplifyFinding {
                file: file.to_string(),
                line: start,
                rule: "long_added_function",
                severity: "medium",
                message: format!("新增函数 `{name}` 连续新增 {count} 行（阈值 {max_len}）"),
                suggestion: "评估是否可拆分为职责单一的小函数或复用现有 helper",
            });
        }
    };

    for raw in diff.lines() {
        if let Some(rest) = raw.strip_prefix("+++ b/") {
            flush_fn(
                &mut cur_fn,
                &current_file,
                cfg.max_function_lines,
                &mut findings,
            );
            current_file = rest.trim().to_string();
            if is_test_file(&current_file) {
                touched_test_files.insert(current_file.clone());
            } else if is_source_file(&current_file) {
                touched_src_files.insert(current_file.clone());
            }
            continue;
        }
        if raw.starts_with("@@ ") {
            if let Some(plus_part) = raw.split('+').nth(1) {
                let start = plus_part
                    .split([',', ' '])
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1);
                cur_line = start;
            }
            continue;
        }
        if raw.starts_with("+++") || !raw.starts_with('+') {
            continue;
        }
        let text = &raw[1..];
        added_lines += 1;
        let line_no = cur_line;
        cur_line += 1;

        if let Some(cap) = FN_START_RE.captures(text) {
            flush_fn(
                &mut cur_fn,
                &current_file,
                cfg.max_function_lines,
                &mut findings,
            );
            cur_fn = Some((cap[1].to_string(), line_no, 1));
        } else if let Some((_, _, cnt)) = cur_fn.as_mut() {
            *cnt += 1;
        }

        if DEBUG_RE.is_match(text) && !is_test_file(&current_file) {
            findings.push(SimplifyFinding {
                file: current_file.clone(),
                line: line_no,
                rule: "debug_leftover",
                severity: "medium",
                message: format!("疑似调试残留: `{}`", text.trim()),
                suggestion: "提交前移除临时调试语句或改为结构化日志",
            });
        }
        if MARKER_RE.is_match(text) {
            findings.push(SimplifyFinding {
                file: current_file.clone(),
                line: line_no,
                rule: "todo_marker",
                severity: "info",
                message: format!("新增待办标记: `{}`", text.trim()),
                suggestion: "确保本轮闭环或在规格任务清单中显式追踪",
            });
        }
        if UNSAFE_SUPPRESS_RE.is_match(text) && !is_test_file(&current_file) {
            findings.push(SimplifyFinding {
                file: current_file.clone(),
                line: line_no,
                rule: "unsafe_error_suppression",
                severity: "medium",
                message: format!("疑似吞错/易 panic 写法: `{}`", text.trim()),
                suggestion: "优先显式传播错误或提供带上下文的失败分支",
            });
        }
        let indent = leading_indent_level(text);
        if indent >= 4 && !text.trim().is_empty() && !is_test_file(&current_file) {
            findings.push(SimplifyFinding {
                file: current_file.clone(),
                line: line_no,
                rule: "deep_nesting",
                severity: "info",
                message: format!("缩进层级较深（≈{indent} 层）"),
                suggestion: "考虑使用提前返回（early return）或抽离子函数降低认知负荷",
            });
        }
        let norm = text.trim();
        if norm.len() >= 36
            && !norm.starts_with("//")
            && !norm.starts_with('#')
            && !norm.starts_with("use ")
        {
            line_dups
                .entry(norm.to_string())
                .or_default()
                .push((current_file.clone(), line_no));
        }
    }
    flush_fn(
        &mut cur_fn,
        &current_file,
        cfg.max_function_lines,
        &mut findings,
    );

    for (snippet, locs) in line_dups {
        if locs.len() >= 3 {
            findings.push(SimplifyFinding {
                file: locs[0].0.clone(),
                line: locs[0].1,
                rule: "repeated_added_line",
                severity: "info",
                message: format!(
                    "相似长语句在新增 diff 中重复 {} 次：`{}`",
                    locs.len(),
                    snippet
                ),
                suggestion: "评估是否可提取共享常量或 helper，避免复制粘贴",
            });
        }
    }

    let missing_tests =
        added_lines >= 40 && !touched_src_files.is_empty() && touched_test_files.is_empty();
    if missing_tests {
        findings.push(SimplifyFinding {
            file: "<diff>".to_string(),
            line: 0,
            rule: "missing_test_change",
            severity: "medium",
            message: format!(
                "新增 {added_lines} 行源码改动（{} 个文件），但未检测到对应测试文件更新",
                touched_src_files.len()
            ),
            suggestion: "补齐单元/回归测试并确认修复前真实 FAIL",
        });
    }

    // 限制噪声数量，保持简洁
    findings.truncate(60);

    Ok(json!({
        "added_lines": added_lines,
        "source_files_touched": touched_src_files.len(),
        "test_files_touched": touched_test_files.len(),
        "finding_count": findings.len(),
        "findings": findings,
    }))
}

fn leading_indent_level(line: &str) -> usize {
    let mut cols = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => break,
        }
    }
    cols / 4
}

fn is_test_file(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("/tests/")
        || p.ends_with("_test.rs")
        || p.ends_with("_tests.rs")
        || p.contains(".test.")
        || p.contains(".spec.")
}

fn is_source_file(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go"
    )
}
