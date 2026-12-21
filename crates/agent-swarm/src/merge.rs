//! 多报告合并：把不同评审对同一问题的描述归并为一个问题，输出共识、分歧与单一来源。
//!
//! 归并只看可复核的客观信号——文件路径 + 行号邻近 + 标题用词重合度；同一路径上的不同问题不会被并掉。

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use crate::store::{Finding, Report, ReportMeta, SEVERITIES};

/// 行号相差不超过该值视为同一位置。
const LINE_BUCKET: u64 = 5;
/// 同一路径、行号邻近时的标题用词重合度门槛。
const SIM_SAME_LOCATION: f64 = 0.2;
/// 同一路径但未给行号时的门槛。
const SIM_SAME_FILE: f64 = 0.5;
/// 没有路径时只靠标题归并，门槛最高。
const SIM_TITLE_ONLY: f64 = 0.6;
/// 工具输出里每个列表最多展开的条数（完整清单落盘到 merge.json）。
pub const LIST_CAP: usize = 50;
const STOPWORDS: &[&str] = &[
    "the", "a", "an", "in", "on", "of", "to", "is", "are", "and", "or", "not", "with", "for", "at",
    "by", "it", "this", "that", "be", "was", "were", "does", "do", "has", "have", "from",
];

/// 严重度等级（越大越严重）。
pub fn severity_level(sev: &str) -> u8 {
    SEVERITIES
        .iter()
        .position(|s| *s == sev)
        .map_or(0, |i| (SEVERITIES.len() - i) as u8)
}

fn normalize_path(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.to_string()
}

/// 去掉常见英文后缀，让 `limiting` / `limits` 与 `limit` 落到同一个词。
fn stem(tok: &str) -> String {
    let lower = tok.to_lowercase();
    for (suffix, min) in [
        ("ingly", 5),
        ("ing", 4),
        ("ed", 4),
        ("ies", 4),
        ("tion", 5),
        ("s", 4),
    ] {
        if let Some(root) = lower.strip_suffix(suffix)
            && root.chars().count() >= min
        {
            return root.to_string();
        }
    }
    lower
}

/// 中日韩统一表意文字 / 假名 / 谚文：没有词边界，按单字计。
fn is_cjk(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}')
}

fn push_word(out: &mut HashSet<String>, word: &str) {
    if word.chars().count() > 1 {
        let t = stem(word);
        if !STOPWORDS.contains(&t.as_str()) {
            out.insert(t);
        }
    }
}

/// 标题的用词集合：英文按词干，中文按单字。
fn tokens(s: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut word = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            word.push(ch);
            continue;
        }
        push_word(&mut out, &word);
        word.clear();
        if is_cjk(ch) {
            out.insert(ch.to_string());
        }
    }
    push_word(&mut out, &word);
    out
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.iter().filter(|t| b.contains(*t)).count();
    let union = a.len() + b.len() - inter;
    inter as f64 / union.max(1) as f64
}

/// 两条发现是否指向同一问题（用词集合由调用方预先算好）。
fn same_issue_with(a: &Finding, b: &Finding, ta: &HashSet<String>, tb: &HashSet<String>) -> bool {
    let (pa, pb) = (normalize_path(&a.path), normalize_path(&b.path));
    if pa != pb {
        return false;
    }
    let sim = jaccard(ta, tb);
    if pa.is_empty() {
        return sim >= SIM_TITLE_ONLY;
    }
    if a.line > 0 && b.line > 0 {
        a.line.abs_diff(b.line) <= LINE_BUCKET && sim >= SIM_SAME_LOCATION
    } else {
        sim >= SIM_SAME_FILE
    }
}

/// 两条发现是否指向同一问题。
pub fn same_issue(a: &Finding, b: &Finding) -> bool {
    same_issue_with(a, b, &tokens(&a.title), &tokens(&b.title))
}

/// 某份报告对某个问题的立场。
#[derive(Debug, Clone, Serialize)]
pub struct Position {
    pub report: String,
    pub severity: String,
    pub title: String,
    pub line: u64,
    pub description: String,
}

/// 归并后的一个问题。
#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub id: String,
    pub title: String,
    pub severity: String,
    pub path: String,
    pub line: u64,
    pub count: usize,
    pub raised_by: String,
    pub reports: Vec<String>,
    /// 各方严重度相差两档及以上：合并了，但立场分歧必须显式保留。
    pub conflict: bool,
    pub positions: Vec<Position>,
}

/// 合并结果。
#[derive(Debug, Default)]
pub struct Merged {
    pub reports: usize,
    pub findings_total: usize,
    /// 至少两份报告提出。
    pub consensus: Vec<Issue>,
    /// 仅一份报告提出，尚未复核。
    pub singles: Vec<Issue>,
}

fn build_issue(
    nodes: &[usize],
    report_of: &[usize],
    metas: &[ReportMeta],
    findings: &[&Finding],
) -> Issue {
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_key(|i| report_of[nodes[*i]]);
    let positions: Vec<Position> = order
        .iter()
        .map(|i| {
            let n = nodes[*i];
            let f = findings[n];
            Position {
                report: metas[report_of[n]].id.clone(),
                severity: f.severity.clone(),
                title: f.title.clone(),
                line: f.line,
                description: f.description.chars().take(300).collect(),
            }
        })
        .collect();
    let mut reports: Vec<String> = Vec::new();
    for p in &positions {
        if reports.last().is_none_or(|r: &String| r != &p.report) {
            reports.push(p.report.clone());
        }
    }
    let top = positions.iter().max_by_key(|p| severity_level(&p.severity));
    let levels = positions.iter().map(|p| severity_level(&p.severity));
    let high = levels.clone().max().unwrap_or(0);
    let low = levels.clone().min().unwrap_or(0);
    let first = findings[nodes[0]];
    Issue {
        id: String::new(),
        title: top.map(|p| p.title.clone()).unwrap_or_default(),
        severity: top.map(|p| p.severity.clone()).unwrap_or_default(),
        path: normalize_path(&first.path),
        line: first
            .line
            .max(positions.iter().map(|p| p.line).max().unwrap_or(0)),
        count: reports.len(),
        raised_by: String::new(),
        reports,
        conflict: high.abs_diff(low) >= 2,
        positions,
    }
}

/// 跨报告归并。同一份报告里的发现彼此不合并（它们被视作不同问题）。
pub fn merge(reports: &[(ReportMeta, Report)]) -> Merged {
    let metas: Vec<ReportMeta> = reports.iter().map(|(m, _)| m.clone()).collect();
    let mut findings: Vec<&Finding> = Vec::new();
    let mut report_of: Vec<usize> = Vec::new();
    for (ri, (_, rep)) in reports.iter().enumerate() {
        for f in &rep.findings {
            findings.push(f);
            report_of.push(ri);
        }
    }
    let n = findings.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], i: usize) -> usize {
        if parent[i] != i {
            let root = find(parent, parent[i]);
            parent[i] = root;
        }
        parent[i]
    }
    // 先按归一路径分桶，只在桶内两两比较；标题用词集合只算一次
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    let title_tokens: Vec<HashSet<String>> = findings.iter().map(|f| tokens(&f.title)).collect();
    for (i, f) in findings.iter().enumerate() {
        buckets.entry(normalize_path(&f.path)).or_default().push(i);
    }
    for bucket in buckets.values() {
        for (x, &a) in bucket.iter().enumerate() {
            for &b in &bucket[x + 1..] {
                if report_of[a] != report_of[b]
                    && same_issue_with(findings[a], findings[b], &title_tokens[a], &title_tokens[b])
                {
                    let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                    if ra != rb {
                        parent[rb] = ra;
                    }
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }
    let total = metas.len();
    let finish = |mut issues: Vec<Issue>| -> Vec<Issue> {
        issues.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| severity_level(&b.severity).cmp(&severity_level(&a.severity)))
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.title.cmp(&b.title))
        });
        for (i, issue) in issues.iter_mut().enumerate() {
            issue.id = format!("i-{:03}", i + 1);
            issue.raised_by = format!("{}/{}", issue.count, total);
        }
        issues
    };
    let (mut consensus, mut singles) = (Vec::new(), Vec::new());
    for nodes in groups.into_values() {
        let issue = build_issue(&nodes, &report_of, &metas, &findings);
        if issue.count >= 2 {
            consensus.push(issue);
        } else {
            singles.push(issue);
        }
    }
    Merged {
        reports: total,
        findings_total: n,
        consensus: finish(consensus),
        singles: finish(singles),
    }
}

/// 把合并结果转成 JSON：`consensus` / `singles` 各自截到 `cap` 条，并给出未截断的总数。
pub fn to_json(merged: &Merged, cap: usize) -> Value {
    let list = |items: &[Issue]| -> Vec<Value> {
        items
            .iter()
            .take(cap)
            .map(|i| serde_json::to_value(i).unwrap_or(Value::Null))
            .collect()
    };
    serde_json::json!({
        "reports": merged.reports,
        "findings_total": merged.findings_total,
        "issues": merged.consensus.len() + merged.singles.len(),
        "consensus_total": merged.consensus.len(),
        "singles_total": merged.singles.len(),
        "consensus": list(&merged.consensus),
        "singles": list(&merged.singles),
    })
}

fn location(path: &str, line: u64) -> String {
    if path.is_empty() {
        "（未指明文件）".to_string()
    } else if line > 0 {
        format!("{path}:{line}")
    } else {
        path.to_string()
    }
}

fn issue_line(issue: &Issue) -> String {
    format!(
        "- **{}** {} — {} — {}（{}）",
        issue.severity,
        issue.title,
        location(&issue.path, issue.line),
        issue.raised_by,
        issue.reports.join(", ")
    )
}

/// 分歧立场：按严重度分组列出各方，例如 `high（b-001） vs low（b-002）`。
fn disagreement(issue: &Issue) -> Option<String> {
    if !issue.conflict {
        return None;
    }
    let mut sides: Vec<(String, Vec<String>)> = Vec::new();
    for p in &issue.positions {
        match sides.iter_mut().find(|(s, _)| *s == p.severity) {
            Some((_, ids)) => ids.push(p.report.clone()),
            None => sides.push((p.severity.clone(), vec![p.report.clone()])),
        }
    }
    sides.sort_by_key(|(s, _)| std::cmp::Reverse(severity_level(s)));
    Some(format!(
        "  ⚠ 分歧：{}",
        sides
            .iter()
            .map(|(s, ids)| format!("{s}（{}）", ids.join("、")))
            .collect::<Vec<_>>()
            .join(" vs ")
    ))
}

/// 生成 Markdown 摘要；超过 `max_bytes` 时在行边界截断并标注，返回 `(正文, 是否截断)`。
pub fn digest(
    run_id: &str,
    incomplete: &[(&ReportMeta, &Report)],
    merged: &Merged,
    max_bytes: usize,
) -> (String, bool) {
    let mut lines: Vec<String> = vec![
        format!("## Swarm 摘要 · {run_id}"),
        format!(
            "{} 份报告 · {} 条原始发现 → {} 个问题（共识 {}，单一来源 {}）",
            merged.reports,
            merged.findings_total,
            merged.consensus.len() + merged.singles.len(),
            merged.consensus.len(),
            merged.singles.len()
        ),
        String::new(),
    ];
    if merged.consensus.is_empty() {
        lines.push("### 共识".into());
        lines.push("（没有任何问题被两份以上的报告同时提出）".into());
        lines.push(String::new());
    } else {
        lines.push("### 共识（至少 2 份报告提出）".into());
        for issue in &merged.consensus {
            lines.push(issue_line(issue));
            lines.extend(disagreement(issue));
        }
        lines.push(String::new());
    }
    if !merged.singles.is_empty() {
        lines.push("### 单一来源（仅 1 份报告提出，尚未复核）".into());
        for issue in &merged.singles {
            lines.push(issue_line(issue));
        }
        lines.push(String::new());
    }
    if !incomplete.is_empty() {
        lines.push("### 未完成".into());
        for (meta, _) in incomplete {
            lines.push(format!("- {}：{}（{}）", meta.id, meta.status, meta.title));
        }
        lines.push(String::new());
    }
    lines.push("完整清单见运行目录下的 merge.json".into());

    let marker = format!("\n…（已截断：摘要上限 {max_bytes} 字节；完整清单见 merge.json）\n");
    let mut out = String::new();
    for line in lines {
        if out.len() + line.len() + 1 + marker.len() > max_bytes {
            out.push_str(&marker);
            return (out, true);
        }
        out.push_str(&line);
        out.push('\n');
    }
    (out, false)
}
