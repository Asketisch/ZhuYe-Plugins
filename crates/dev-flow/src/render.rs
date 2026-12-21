//! 从台账生成的只读视图：访谈状态、需求简报、交接文档。
//!
//! 全部是确定性的拼接：台账里有什么，文档里就有什么，不补写、不总结。

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::kind::{dimensions, kind_label};
use crate::store::{Evidence, Question, Topic};

/// 清单类内容最多列这么多条，其余只报数，避免长台账把输出撑到 MCP 的截断线。
const MAX_LISTED: usize = 200;

pub struct Readiness {
    pub ready: bool,
    /// 没就绪的原因，每条都是可以直接说给用户听的一句话。
    pub blockers: Vec<String>,
    pub covered: BTreeSet<String>,
    pub uncovered: Vec<&'static str>,
}

/// 就绪 = 每个维度都至少碰过，且没有没回答的阻塞性问题。
pub fn readiness(topic: &Topic) -> Readiness {
    let covered: BTreeSet<String> = topic
        .covered_dimensions()
        .into_iter()
        .map(str::to_string)
        .collect();
    let uncovered: Vec<&'static str> = dimensions(&topic.kind)
        .unwrap_or_default()
        .iter()
        .map(|dimension| dimension.id)
        .filter(|id| !covered.contains(*id))
        .collect();
    let mut blockers = Vec::new();
    let open_blocking = topic.open_blocking();
    if open_blocking > 0 {
        blockers.push(format!("还有 {open_blocking} 个阻塞性问题没回答"));
    }
    if !uncovered.is_empty() {
        blockers.push(format!(
            "还有 {} 个维度没有问题：{}",
            uncovered.len(),
            uncovered.join("、")
        ));
    }
    Readiness {
        ready: blockers.is_empty(),
        blockers,
        covered,
        uncovered,
    }
}

fn next_questions(topic: &Topic, uncovered: &[&'static str]) -> Vec<Value> {
    uncovered
        .iter()
        .filter_map(|id| {
            dimensions(&topic.kind)
                .and_then(|dims| dims.iter().find(|dimension| dimension.id == *id))
        })
        .map(|dimension| json!({ "dimension": dimension.id, "question": dimension.question }))
        .collect()
}

pub fn question_view(question: &Question) -> Value {
    json!({
        "id": question.id,
        "dimension": question.dimension,
        "status": question.status,
        "blocking": question.blocking,
        "vague": question.vague,
        "question": question.question,
        "answer": question.answer,
        "sources": question.sources,
        "assumption": question.assumption,
        "history": question.history,
    })
}

/// 一次调用就能看清「还差什么」的状态视图：`flow_start` 与 `flow_record` 都返回它。
pub fn status_view(topic: &Topic) -> Value {
    let readiness = readiness(topic);
    let listed: Vec<Value> = topic
        .questions
        .iter()
        .take(MAX_LISTED)
        .map(question_view)
        .collect();
    let assumptions: Vec<Value> = topic
        .questions
        .iter()
        .filter(|question| question.status == "deferred")
        .take(MAX_LISTED)
        .map(|question| {
            json!({
                "id": question.id,
                "question": question.question,
                "dimension": question.dimension,
                "assumption": question.assumption,
                "reason": question.reason,
            })
        })
        .collect();
    let mut out = json!({
        "topic": {
            "id": topic.id,
            "title": topic.title,
            "kind": topic.kind,
            "goal": topic.goal,
            "created_at": topic.created_at,
            "updated_at": topic.updated_at,
        },
        "ready": readiness.ready,
        "ready_blockers": readiness.blockers,
        "covered": readiness.covered,
        "uncovered": readiness.uncovered,
        "dimensions": { "covered": readiness.covered, "uncovered": readiness.uncovered },
        "next_questions": next_questions(topic, &readiness.uncovered),
        "counts": {
            "answered": topic.questions.iter().filter(|question| question.status == "answered").count(),
            "open": topic.open_questions(),
            "deferred": topic.questions.iter().filter(|question| question.status == "deferred").count(),
            "blocking_open": topic.open_blocking(),
            "vague": topic.questions.iter().filter(|question| question.vague).count(),
        },
        "open_blocking": topic.open_blocking(),
        "open_questions": topic.open_questions(),
        "assumptions": assumptions,
        "questions": listed,
        "notes": topic.notes.len(),
    });
    let omitted = topic.questions.len().saturating_sub(MAX_LISTED);
    if omitted > 0 {
        out["omitted"] =
            json!({ "questions": omitted, "note": format!("另有 {omitted} 条问题未列出") });
    }
    out
}

/// 需求简报：目标、决定（带来源）、假设、未闭合的问题、每个维度的覆盖情况。
pub fn brief_markdown(topic: &Topic) -> String {
    let readiness = readiness(topic);
    let mut out = format!("# 需求简报：{}\n\n", topic.title);
    if readiness.ready {
        out.push_str(&format!(
            "> 主题 `{}` · 类型：{} · 访谈已就绪\n\n",
            topic.id,
            kind_label(&topic.kind)
        ));
    } else {
        out.push_str(&format!(
            "> 主题 `{}` · 类型：{} · **草稿**（访谈尚未就绪：{}）\n\n",
            topic.id,
            kind_label(&topic.kind),
            readiness.blockers.join("；")
        ));
    }

    out.push_str("## 目标\n\n");
    out.push_str(&topic.goal);
    out.push_str("\n\n");

    out.push_str("## 决定\n\n");
    let answered: Vec<&Question> = topic
        .questions
        .iter()
        .filter(|question| question.status == "answered")
        .collect();
    if answered.is_empty() {
        out.push_str("（还没有）\n");
    }
    for question in answered.iter().take(MAX_LISTED) {
        let answer = question.answer.as_deref().unwrap_or_default();
        let vague = if question.vague {
            "（回答含糊）"
        } else {
            ""
        };
        out.push_str(&format!("- {answer}{vague}\n"));
        out.push_str(&format!(
            "  - 问：{}（{}）\n",
            question.question, question.dimension
        ));
        for source in &question.sources {
            out.push_str(&format!(
                "  - 来源：`{}:{}`「{}」\n",
                source.path, source.line, source.quote
            ));
        }
    }
    out.push_str(&unlisted(answered.len(), "条决定"));

    out.push_str("\n## 假设\n\n");
    let deferred: Vec<&Question> = topic
        .questions
        .iter()
        .filter(|question| question.status == "deferred")
        .collect();
    if deferred.is_empty() {
        out.push_str("（没有）\n");
    }
    for question in deferred.iter().take(MAX_LISTED) {
        out.push_str(&format!(
            "- **{}**（{}）：先按「{}」做——{}\n",
            question.question,
            question.dimension,
            question.assumption.as_deref().unwrap_or_default(),
            question.reason.as_deref().unwrap_or_default(),
        ));
    }
    out.push_str(&unlisted(deferred.len(), "条假设"));

    out.push_str("\n## 未闭合的问题\n\n");
    let open: Vec<&Question> = topic
        .questions
        .iter()
        .filter(|question| question.status == "open")
        .collect();
    if open.is_empty() {
        out.push_str("（没有）\n");
    }
    for question in open.iter().take(MAX_LISTED) {
        let weight = if question.blocking {
            "阻塞"
        } else {
            "不阻塞"
        };
        out.push_str(&format!(
            "- {}（{}，{weight}）\n",
            question.question, question.dimension
        ));
    }
    out.push_str(&unlisted(open.len(), "条未闭合的问题"));

    out.push_str("\n## 覆盖情况\n\n| 维度 | 状态 |\n|---|---|\n");
    for dimension in dimensions(&topic.kind).unwrap_or_default() {
        let status = if topic
            .questions
            .iter()
            .any(|q| q.dimension == dimension.id && q.status == "answered")
        {
            "已回答"
        } else if topic
            .questions
            .iter()
            .any(|q| q.dimension == dimension.id && q.status == "deferred")
        {
            "已推迟"
        } else {
            "未提问"
        };
        out.push_str(&format!("| {} | {status} |\n", dimension.id));
    }
    out
}

fn unlisted(total: usize, what: &str) -> String {
    let omitted = total.saturating_sub(MAX_LISTED);
    if omitted > 0 {
        format!("- （另有 {omitted} {what}未列出）\n")
    } else {
        String::new()
    }
}

fn evidence_label(evidence: &Evidence) -> String {
    match (&evidence.command, &evidence.path) {
        (Some(command), _) => format!("`{command}`（退出码 {}）", evidence.exit_code.unwrap_or(0)),
        (None, Some(path)) => match evidence.line {
            Some(line) => format!("{path}:{line}"),
            None => path.clone(),
        },
        (None, None) => String::new(),
    }
}

/// 交接文档，以及它自身的问题清单（例如没有记录下一步）。
pub fn handoff(topic: &Topic) -> (String, Vec<String>) {
    let notes_of = |kind: &str| {
        topic
            .notes
            .iter()
            .filter(|note| note.kind == kind)
            .collect::<Vec<_>>()
    };
    let (context, done, progress, blocked, decisions, next) = (
        notes_of("context"),
        notes_of("done"),
        notes_of("progress"),
        notes_of("blocked"),
        notes_of("decision"),
        notes_of("next"),
    );

    let mut issues = Vec::new();
    if next.is_empty() {
        issues.push("没有记录下一步".to_string());
    }

    let mut out = format!(
        "# 交接：{}\n\n> 主题 `{}` · 类型：{}\n\n",
        topic.title,
        topic.id,
        kind_label(&topic.kind)
    );

    out.push_str("## 目标\n\n");
    out.push_str(&topic.goal);
    out.push('\n');
    for note in context.iter().take(MAX_LISTED) {
        out.push_str(&format!("\n- {}", note.text));
    }
    out.push_str(&unlisted(context.len(), "条背景"));

    out.push_str("\n## 已完成（有证据）\n\n");
    if done.is_empty() {
        out.push_str("（无）\n");
    }
    for note in done.iter().take(MAX_LISTED) {
        let evidence: Vec<String> = note.evidence.iter().map(evidence_label).collect();
        out.push_str(&format!("- {} —— {}\n", note.text, evidence.join("；")));
    }
    out.push_str(&unlisted(done.len(), "条完成记录"));

    for (title, empty, notes, what) in [
        ("## 进行中（未验证）", "（无）", &progress, "条进行中的工作"),
        ("## 受阻", "（无）", &blocked, "条受阻记录"),
    ] {
        out.push_str(&format!("\n{title}\n\n"));
        if notes.is_empty() {
            out.push_str(&format!("{empty}\n"));
        }
        for note in notes.iter().take(MAX_LISTED) {
            out.push_str(&format!("- {}\n", note.text));
        }
        out.push_str(&unlisted(notes.len(), what));
    }

    out.push_str("\n## 决定与假设\n\n");
    if decisions.is_empty()
        && topic
            .questions
            .iter()
            .all(|question| question.status == "open")
    {
        out.push_str("（无）\n");
    }
    for note in decisions.iter().take(MAX_LISTED) {
        out.push_str(&format!("- 决定：{}\n", note.text));
    }
    for question in topic
        .questions
        .iter()
        .filter(|question| question.status == "answered")
        .take(MAX_LISTED)
    {
        out.push_str(&format!(
            "- 决定：{}（问：{}）\n",
            question.answer.as_deref().unwrap_or_default(),
            question.question
        ));
    }
    for question in topic
        .questions
        .iter()
        .filter(|question| question.status == "deferred")
        .take(MAX_LISTED)
    {
        out.push_str(&format!(
            "- 假设：{} —— 先按「{}」做\n",
            question.question,
            question.assumption.as_deref().unwrap_or_default(),
        ));
    }

    out.push_str("\n## 下一步\n\n");
    if next.is_empty() {
        out.push_str("（无）\n");
    }
    for note in next.iter().take(MAX_LISTED) {
        out.push_str(&format!("- {}\n", note.text));
    }
    out.push_str(&unlisted(next.len(), "条下一步"));

    out.push_str("\n## 未闭合的问题\n\n");
    let open: Vec<&Question> = topic
        .questions
        .iter()
        .filter(|question| question.status == "open")
        .collect();
    if open.is_empty() {
        out.push_str("（无）\n");
    }
    for question in open.iter().take(MAX_LISTED) {
        let weight = if question.blocking {
            "阻塞"
        } else {
            "不阻塞"
        };
        out.push_str(&format!(
            "- {}（{}，{weight}）\n",
            question.question, question.dimension
        ));
    }
    out.push_str(&unlisted(open.len(), "条未闭合的问题"));

    (out, issues)
}
