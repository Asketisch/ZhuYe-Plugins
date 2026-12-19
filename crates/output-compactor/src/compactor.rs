//! 多阶段工具输出压缩流水线（ANSI 剥离、`\r` 进度条归一化、按命令类型精简、错误锚点保留）。

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::config::CompactorConfig;

static ANSI_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_])")
        .expect("ansi regex valid")
});

static GREP_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([^:\s][^:]*):(\d+):(.*)$").expect("grep regex valid"));

static ERROR_ANCHOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\berror(\[E\d+\])?:|\bfailed\b|\bfailure\b|\bpanic(ked)?\b|\bexception\b|\btraceback\b|\bassert(ion)?\b|\bfatal\b|exit status|permission denied)",
    )
    .expect("error anchor regex valid")
});

/// 压缩结果。
#[derive(Debug, Clone, Serialize)]
pub struct CompactResult {
    pub category: String,
    pub bytes_before: usize,
    pub bytes_after: usize,
    pub lines_before: usize,
    pub lines_after: usize,
    pub saved_bytes: usize,
    pub saved_pct: f64,
    pub est_tokens_saved: usize,
    pub should_rewrite: bool,
    pub text: String,
}

/// 剥离 ANSI 控制序列。
pub fn strip_ansi(input: &str) -> String {
    ANSI_RE.replace_all(input, "").into_owned()
}

/// 归一化进度条回车 `\r`，每行只保留最后一次覆盖帧。
pub fn normalize_carriage_returns(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for (idx, raw_line) in input.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((_, last)) = line.rsplit_once('\r') {
            out.push_str(last);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// 基于命令字符串与输出特征识别命令类别。
pub fn detect_category(cmd: &str, clean_text: &str) -> &'static str {
    let c = cmd.to_ascii_lowercase();
    if c.contains("git status") || clean_text.starts_with("On branch ") {
        return "git_status";
    }
    if c.contains("git diff")
        || clean_text.contains("\ndiff --git ")
        || clean_text.starts_with("diff --git ")
    {
        return "git_diff";
    }
    if c.contains("git log") {
        return "git_log";
    }
    if c.contains("cargo test")
        || c.contains("pytest")
        || c.contains("go test")
        || c.contains("vitest")
        || c.contains("jest")
        || c.contains("unittest")
        || clean_text.contains("test result:")
    {
        return "test_runner";
    }
    if c.contains("cargo check")
        || c.contains("cargo build")
        || c.contains("cargo clippy")
        || c.contains("rustc")
        || c.contains("tsc")
        || c.contains("eslint")
        || c.contains("ruff")
    {
        return "build_lint";
    }
    if c.starts_with("rg ")
        || c.starts_with("grep ")
        || c.contains(" rg ")
        || c.contains(" grep ")
        || is_grep_like(clean_text)
    {
        return "grep_search";
    }
    if c.starts_with("find ") || c.starts_with("ls ") || c.starts_with("tree ") {
        return "fs_list";
    }
    "generic"
}

fn is_grep_like(text: &str) -> bool {
    let sample: Vec<&str> = text.lines().take(20).collect();
    if sample.len() < 8 {
        return false;
    }
    let matches = sample.iter().filter(|l| GREP_LINE_RE.is_match(l)).count();
    matches * 10 >= sample.len() * 7
}

/// 对文本执行多阶段压缩。
pub fn compact_output(cmd: &str, raw: &str, cfg: &CompactorConfig) -> CompactResult {
    let bytes_before = raw.len();
    let lines_before = raw.lines().count();
    let cleaned = normalize_carriage_returns(&strip_ansi(raw));
    let category = detect_category(cmd, &cleaned);
    let max_lines = cfg.max_output_lines;

    let body = match category {
        "git_status" => compact_git_status(&cleaned, max_lines),
        "git_diff" => compact_git_diff(&cleaned, max_lines),
        "git_log" => compact_git_log(&cleaned, max_lines),
        "test_runner" => compact_test_output(&cleaned, max_lines),
        "build_lint" => compact_build_output(&cleaned, max_lines),
        "grep_search" => compact_grep_output(&cleaned, max_lines),
        "fs_list" => compact_generic(&cleaned, max_lines, false),
        _ => compact_generic(&cleaned, max_lines, cfg.preserve_errors),
    };

    let text = collapse_duplicates(&body);
    let bytes_after = text.len();
    let lines_after = text.lines().count();
    let saved_bytes = bytes_before.saturating_sub(bytes_after);
    let saved_pct = if bytes_before == 0 {
        0.0
    } else {
        (saved_bytes as f64 / bytes_before as f64) * 100.0
    };
    // 粗略估算节省的 token（ASCII ~4 字节/token，保守按 3.5 近似）
    let est_tokens_saved = (saved_bytes as f64 / 3.8).round() as usize;
    let should_rewrite = bytes_before >= cfg.min_compress_bytes
        && bytes_after + 140 < bytes_before
        && saved_pct >= 15.0;

    CompactResult {
        category: category.to_string(),
        bytes_before,
        bytes_after,
        lines_before,
        lines_after,
        saved_bytes,
        saved_pct: (saved_pct * 10.0).round() / 10.0,
        est_tokens_saved,
        should_rewrite,
        text,
    }
}

fn compact_git_status(text: &str, max_lines: usize) -> String {
    let mut header = Vec::new();
    let mut files = Vec::new();
    let mut untracked = Vec::new();
    let mut in_untracked = false;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("(use \"git ") || t.starts_with("no changes added") {
            continue;
        }
        if t.starts_with("On branch ")
            || t.starts_with("Your branch ")
            || t.starts_with("HEAD detached")
        {
            header.push(t.to_string());
            continue;
        }
        if t.starts_with("Untracked files:") {
            in_untracked = true;
            continue;
        }
        if t.starts_with("Changes ") {
            in_untracked = false;
            files.push(t.to_string());
            continue;
        }
        if in_untracked {
            untracked.push(t.to_string());
        } else {
            files.push(line.to_string());
        }
    }
    let mut out = header;
    let file_cap = max_lines.saturating_sub(25).max(15);
    if files.len() > file_cap {
        out.extend(files.iter().take(file_cap).cloned());
        out.push(format!("... (省略 {} 条状态行)", files.len() - file_cap));
    } else {
        out.extend(files);
    }
    if !untracked.is_empty() {
        let cap = 15.min(untracked.len());
        out.push(format!("Untracked ({}):", untracked.len()));
        for u in untracked.iter().take(cap) {
            out.push(format!("  {u}"));
        }
        if untracked.len() > cap {
            out.push(format!("  ... (另 {} 个未跟踪文件)", untracked.len() - cap));
        }
    }
    out.join("\n")
}

fn compact_git_diff(text: &str, max_lines: usize) -> String {
    let mut out = Vec::new();
    let mut current_file = String::new();
    let mut skip_lockfile = false;
    let mut lock_add = 0usize;
    let mut lock_del = 0usize;

    let flush_lock = |out: &mut Vec<String>, file: &str, add: usize, del: usize| {
        if !file.is_empty() {
            out.push(format!("  [lockfile diff 已摘要: +{add}/-{del} 行]"));
        }
    };

    for line in text.lines() {
        if line.starts_with("diff --git ") {
            if skip_lockfile {
                flush_lock(&mut out, &current_file, lock_add, lock_del);
            }
            lock_add = 0;
            lock_del = 0;
            current_file = line.split_whitespace().last().unwrap_or("").to_string();
            skip_lockfile = is_lockfile_path(&current_file);
            out.push(line.to_string());
            continue;
        }
        if skip_lockfile {
            if line.starts_with('+') && !line.starts_with("+++") {
                lock_add += 1;
            } else if line.starts_with('-') && !line.starts_with("---") {
                lock_del += 1;
            }
            continue;
        }
        if line.starts_with("index ") {
            continue;
        }
        if line.starts_with("@@")
            || line.starts_with("+++")
            || line.starts_with("---")
            || line.starts_with('+')
            || line.starts_with('-')
            || out
                .last()
                .is_some_and(|l| l.starts_with('+') || l.starts_with('-'))
        {
            out.push(line.to_string());
        }
    }
    if skip_lockfile {
        flush_lock(&mut out, &current_file, lock_add, lock_del);
    }
    cap_head_tail(&out, max_lines)
}

fn is_lockfile_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with("cargo.lock")
        || p.ends_with("package-lock.json")
        || p.ends_with("pnpm-lock.yaml")
        || p.ends_with("yarn.lock")
        || p.ends_with("poetry.lock")
        || p.ends_with("uv.lock")
        || p.ends_with("go.sum")
}

fn compact_git_log(text: &str, max_lines: usize) -> String {
    let mut out = Vec::new();
    let mut commit = String::new();
    let mut author = String::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("commit ") {
            commit = rest.chars().take(10).collect();
            author.clear();
        } else if let Some(rest) = t.strip_prefix("Author:") {
            author = rest.split('<').next().unwrap_or(rest).trim().to_string();
        } else if t.starts_with("Date:") || t.is_empty() {
            continue;
        } else if !commit.is_empty() {
            out.push(format!("{commit} ({author}) {t}"));
            commit.clear();
        } else {
            out.push(t.to_string());
        }
    }
    cap_head_tail(&out, max_lines)
}

fn compact_test_output(text: &str, max_lines: usize) -> String {
    let mut kept = Vec::new();
    let mut suppressed_pass = 0usize;
    let mut in_failure_block = false;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            if in_failure_block {
                kept.push(String::new());
            }
            continue;
        }
        if (t.starts_with("Compiling ")
            || t.starts_with("Downloading ")
            || t.starts_with("Checking ")
            || (t.starts_with("test ") && t.ends_with(" ... ok"))
            || t.ends_with(" PASSED"))
            && !in_failure_block
        {
            suppressed_pass += 1;
            continue;
        }
        if t.contains("failures:")
            || t.contains("FAILED")
            || t.contains("ERROR")
            || t.contains("panicked at")
            || t.starts_with("--- FAIL:")
            || t.starts_with("FAIL ")
        {
            in_failure_block = true;
        }
        if t.starts_with("test result:") || t.starts_with("Finished ") {
            in_failure_block = false;
            kept.push(line.to_string());
            continue;
        }
        kept.push(line.to_string());
    }
    if suppressed_pass > 0 {
        kept.insert(
            0,
            format!("[已省略 {suppressed_pass} 行编译/通过噪声，保留全部失败与汇总]"),
        );
    }
    cap_head_tail(&kept, max_lines)
}

fn compact_build_output(text: &str, max_lines: usize) -> String {
    let mut lines = Vec::new();
    let mut warn_counts: HashMap<String, usize> = HashMap::new();
    let mut skipped_progress = 0usize;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Compiling ") || t.starts_with("Downloading ") || t.starts_with("Fresh ") {
            skipped_progress += 1;
            continue;
        }
        if t.starts_with("warning:") {
            let count = warn_counts.entry(t.to_string()).or_default();
            *count += 1;
            if *count > 1 {
                continue;
            }
        }
        lines.push(line.to_string());
    }
    let mut out = Vec::new();
    if skipped_progress > 0 {
        out.push(format!("[已折叠 {skipped_progress} 行构建进度]"));
    }
    out.extend(lines);
    let dup_warns: Vec<String> = warn_counts
        .into_iter()
        .filter(|(_, c)| *c > 1)
        .map(|(w, c)| format!("  - ({c}×) {w}"))
        .collect();
    if !dup_warns.is_empty() {
        out.push("[重复警告汇总]".to_string());
        out.extend(dup_warns.into_iter().take(15));
    }
    cap_head_tail(&out, max_lines)
}

fn compact_grep_output(text: &str, max_lines: usize) -> String {
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut other = Vec::new();
    for line in text.lines() {
        if let Some(caps) = GREP_LINE_RE.captures(line) {
            let file = caps[1].to_string();
            let lineno = &caps[2];
            let body = caps[3].trim();
            let preview = if body.len() > 140 {
                let mut end = 140;
                while !body.is_char_boundary(end) {
                    end -= 1;
                }
                format!("{}…", &body[..end])
            } else {
                body.to_string()
            };
            grouped
                .entry(file)
                .or_default()
                .push(format!("  L{lineno}: {preview}"));
        } else if !line.trim().is_empty() {
            other.push(line.to_string());
        }
    }
    if grouped.is_empty() {
        return compact_generic(text, max_lines, true);
    }
    let mut out = Vec::new();
    let per_file_cap = if grouped.len() > 20 { 3 } else { 8 };
    for (file, hits) in grouped {
        out.push(format!("{file} ({} hits):", hits.len()));
        for h in hits.iter().take(per_file_cap) {
            out.push(h.clone());
        }
        if hits.len() > per_file_cap {
            out.push(format!("  ... (另 {} 处命中)", hits.len() - per_file_cap));
        }
    }
    out.extend(other);
    cap_head_tail(&out, max_lines)
}

fn compact_generic(text: &str, max_lines: usize, preserve_errors: bool) -> String {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    if lines.len() <= max_lines {
        return lines.join("\n");
    }
    let head_n = (max_lines / 3).max(10);
    let tail_n = (max_lines / 3).max(10);
    let mut out = Vec::new();
    out.extend(lines[..head_n].iter().cloned());

    let middle = &lines[head_n..lines.len().saturating_sub(tail_n)];
    if preserve_errors {
        let err_budget = max_lines.saturating_sub(head_n + tail_n).max(5);
        let err_lines: Vec<String> = middle
            .iter()
            .enumerate()
            .filter(|(_, l)| ERROR_ANCHOR_RE.is_match(l))
            .take(err_budget)
            .map(|(i, l)| format!("[L{}] {l}", head_n + i + 1))
            .collect();
        out.push(format!(
            "... [已折叠中间 {} 行；提取 {} 条关键错误/状态锚点] ...",
            middle.len(),
            err_lines.len()
        ));
        out.extend(err_lines);
    } else {
        out.push(format!("... [已折叠中间 {} 行] ...", middle.len()));
    }

    let tail_start = lines.len().saturating_sub(tail_n);
    out.extend(lines[tail_start..].iter().cloned());
    out.join("\n")
}

fn collapse_duplicates(text: &str) -> String {
    let mut out = Vec::new();
    let mut prev: Option<&str> = None;
    let mut repeat = 0usize;
    for line in text.lines() {
        if prev == Some(line) && !line.trim().is_empty() {
            repeat += 1;
            continue;
        }
        if repeat > 0 {
            out.push(format!("  ... (上一行重复 {repeat} 次)"));
            repeat = 0;
        }
        out.push(line.to_string());
        prev = Some(line);
    }
    if repeat > 0 {
        out.push(format!("  ... (上一行重复 {repeat} 次)"));
    }
    out.join("\n")
}

fn cap_head_tail(lines: &[String], max_lines: usize) -> String {
    if lines.len() <= max_lines {
        return lines.join("\n");
    }
    let head = (max_lines * 2) / 3;
    let tail = max_lines.saturating_sub(head).max(8);
    let mut out = Vec::with_capacity(max_lines + 2);
    out.extend(lines[..head].iter().cloned());
    let omitted = lines.len().saturating_sub(head + tail);
    out.push(format!(
        "... [已折叠 {omitted} 行，原始全文见 FTS5 归档] ..."
    ));
    out.extend(lines[lines.len().saturating_sub(tail)..].iter().cloned());
    out.join("\n")
}
