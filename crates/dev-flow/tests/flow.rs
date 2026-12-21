//! `dev-flow` 的集成测试：需求访谈台账、含糊回答的拦截、就绪闸门、带证据的进度记录与交接文档。

use std::collections::BTreeSet;

use serde_json::{Value, json};
use tempfile::TempDir;
use zhuye_dev_flow::config::FlowConfig;
use zhuye_dev_flow::{KINDS, dimensions, dispatch_tool_at, is_vague, tools_json};

const GOAL: &str = "结账请求超时后自动重试，最多三次，并且不让用户重复付款";
const SPEC: &str = "# 结账\n\n超时 5 秒后提示用户重试，不自动重试。\n";

fn new_ws() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn put(ws: &TempDir, rel: &str, body: &str) {
    let path = ws.path().join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn call_with(ws: &TempDir, cfg: &FlowConfig, name: &str, args: Value) -> Value {
    let result = dispatch_tool_at(name, &args, cfg, ws.path());
    let text = result["content"][0]["text"].as_str().unwrap().to_string();
    assert_ne!(result["isError"], true, "{name} => {text}");
    serde_json::from_str(&text).unwrap()
}

fn call(ws: &TempDir, name: &str, args: Value) -> Value {
    call_with(ws, &FlowConfig::default(), name, args)
}

fn fails_with(ws: &TempDir, cfg: &FlowConfig, name: &str, args: Value) -> String {
    let result = dispatch_tool_at(name, &args, cfg, ws.path());
    let text = result["content"][0]["text"].as_str().unwrap().to_string();
    assert_eq!(
        result["isError"], true,
        "{name} unexpectedly succeeded: {text}"
    );
    text
}

fn fails(ws: &TempDir, name: &str, args: Value) -> String {
    fails_with(ws, &FlowConfig::default(), name, args)
}

/// 记一个问题；`extra` 是除 topic / dimension / question 之外的字段。
fn record(ws: &TempDir, dimension: &str, question: &str, extra: Value) -> Value {
    let mut args = json!({ "topic": "checkout", "dimension": dimension, "question": question });
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    call(ws, "flow_record", args)
}

/// 按 kind 的每个维度都记一条已回答的问题。
fn cover_everything(ws: &TempDir, kind: &str) {
    for dimension in dimensions(kind).unwrap() {
        let answer = format!("{} 的回答：按文档里的约定处理，不额外猜测", dimension.id);
        record(
            ws,
            dimension.id,
            &format!("{} 要问什么？", dimension.id),
            json!({ "answer": answer }),
        );
    }
}

fn start_with(ws: &TempDir, kind: &str, extra: Value) -> Value {
    let mut args =
        json!({ "id": "checkout", "kind": kind, "title": "结账失败自动重试", "goal": GOAL });
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    call(ws, "flow_start", args)
}

fn start(ws: &TempDir, kind: &str) -> Value {
    start_with(ws, kind, json!({}))
}

fn note(ws: &TempDir, kind: &str, text: &str, extra: Value) -> Value {
    let mut args = json!({ "topic": "checkout", "kind": kind, "text": text });
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    call(ws, "flow_note", args)
}

// ───────── 工具与访谈维度 ─────────

#[test]
fn tool_catalog_has_six_prefixed_tools() {
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "flow_start",
            "flow_record",
            "flow_status",
            "flow_brief",
            "flow_note",
            "flow_handoff"
        ]
    );
    let readonly: Vec<&str> = tools
        .iter()
        .filter(|tool| tool["annotations"]["readOnlyHint"] == true)
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(readonly, ["flow_status", "flow_brief", "flow_handoff"]);
    assert!(
        tools
            .iter()
            .all(|tool| tool["annotations"]["destructiveHint"] == false)
    );
    // 标成只读的工具不能有写文件入口
    assert!(
        tools
            .iter()
            .filter(|tool| tool["annotations"]["readOnlyHint"] == true)
            .all(|tool| tool["inputSchema"]["properties"]
                .get("output_path")
                .is_none())
    );
}

#[test]
fn every_kind_has_its_own_interview_dimensions() {
    assert_eq!(KINDS, ["bugfix", "feature", "refactor", "spike"]);
    let feature: Vec<&str> = dimensions("feature")
        .unwrap()
        .iter()
        .map(|dimension| dimension.id)
        .collect();
    assert_eq!(
        feature,
        [
            "users",
            "trigger",
            "inputs",
            "outputs",
            "edge",
            "permissions",
            "data",
            "failure",
            "observability",
            "rollout",
            "non_goals",
        ]
    );
    assert_eq!(dimensions("bugfix").unwrap().len(), 7);
    assert_eq!(dimensions("refactor").unwrap().len(), 6);
    assert_eq!(dimensions("spike").unwrap().len(), 5);
    // 每个维度都配一个可以直接问出口的问题，同一个 kind 里互不重复
    for kind in KINDS {
        let questions: BTreeSet<&str> = dimensions(kind)
            .unwrap()
            .iter()
            .map(|dimension| dimension.question)
            .collect();
        assert_eq!(questions.len(), dimensions(kind).unwrap().len(), "{kind}");
        assert!(
            questions.iter().all(|question| question.ends_with('？')),
            "{kind}"
        );
    }
    assert!(dimensions("vibes").is_none());
}

#[test]
fn starting_a_topic_returns_the_question_checklist() {
    let ws = new_ws();
    let res = start(&ws, "feature");
    assert_eq!(res["topic"]["id"], "checkout");
    assert_eq!(res["topic"]["kind"], "feature");
    assert_eq!(
        (res["ready"].clone(), res["covered"].clone()),
        (json!(false), json!([]))
    );
    assert_eq!(res["uncovered"].as_array().unwrap().len(), 11);
    let next = res["next_questions"].as_array().unwrap();
    assert_eq!(next.len(), 11);
    assert_eq!(next[0]["dimension"], "users");
    assert!(
        next[0]["question"].as_str().unwrap().contains("谁"),
        "{next:?}"
    );
    assert!(ws.path().join(".zhuye/flow/checkout.json").is_file());
}

#[test]
fn starting_validates_kind_goal_and_id() {
    let ws = new_ws();
    let bad_kind = fails(
        &ws,
        "flow_start",
        json!({ "kind": "vibes", "title": "t", "goal": GOAL }),
    );
    assert!(
        bad_kind.contains("kind") && bad_kind.contains("feature"),
        "{bad_kind}"
    );
    assert!(
        fails(
            &ws,
            "flow_start",
            json!({ "kind": "feature", "title": "t" })
        )
        .contains("goal")
    );
    assert!(
        fails(
            &ws,
            "flow_start",
            json!({ "kind": "feature", "title": "t", "goal": "随便做做" })
        )
        .contains("含糊")
    );
    assert!(
        fails(
            &ws,
            "flow_start",
            json!({ "kind": "feature", "goal": GOAL })
        )
        .contains("title")
    );
    assert!(
        fails(
            &ws,
            "flow_start",
            json!({ "id": "../x", "kind": "feature", "title": "t", "goal": GOAL })
        )
        .contains("id")
    );
    start(&ws, "feature");
    assert!(
        fails(
            &ws,
            "flow_start",
            json!({ "id": "checkout", "kind": "feature", "title": "t", "goal": GOAL })
        )
        .contains("已存在")
    );
}

// ───────── 台账 ─────────

#[test]
fn answers_close_questions_and_cover_dimensions() {
    let ws = new_ws();
    start(&ws, "feature");
    let answered = record(
        &ws,
        "users",
        "谁来用这个重试？",
        json!({ "answer": "只有下单的普通买家会用到；客服不能替买家触发重试" }),
    );
    assert_eq!(
        (
            answered["question"]["id"].clone(),
            answered["question"]["status"].clone()
        ),
        (json!("q1"), json!("answered"))
    );
    assert_eq!(answered["covered"], json!(["users"]));
    assert_eq!(answered["uncovered"].as_array().unwrap().len(), 10);
    assert_eq!(answered["next_questions"].as_array().unwrap().len(), 10);

    // 先记下问过但还没回答的问题，之后凭 id 补答——长对话被压缩之后台账还在
    let open = record(&ws, "trigger", "从哪个入口触发重试？", json!({}));
    assert_eq!(
        (
            open["question"]["id"].clone(),
            open["question"]["status"].clone()
        ),
        (json!("q2"), json!("open"))
    );
    assert_eq!(open["open_blocking"], 1);
    // 问过但没回答不算覆盖这个维度
    assert_eq!(open["covered"], json!(["users"]));
    let closed = call(
        &ws,
        "flow_record",
        json!({ "topic": "checkout", "question_id": "q2", "answer": "只在订单详情页由买家手动点「再试一次」，不做后台自动重试" }),
    );
    assert_eq!(closed["question"]["status"], "answered");
    assert_eq!(closed["open_blocking"], 0);
    assert!(
        closed["covered"]
            .as_array()
            .unwrap()
            .iter()
            .any(|dimension| dimension == "trigger")
    );

    // 同一个问题的回答可以修订，旧回答留在历史里
    let revised = call(
        &ws,
        "flow_record",
        json!({ "topic": "checkout", "question_id": "q2", "answer": "改为订单列表和详情页都能点「再试一次」" }),
    );
    assert_eq!(revised["question"]["history"].as_array().unwrap().len(), 1);

    let status = call(&ws, "flow_status", json!({ "topic": "checkout" }));
    assert_eq!(status["ready"], false);
    assert_eq!(status["counts"]["answered"], 2);
    assert_eq!(status["questions"].as_array().unwrap().len(), 2);
    assert_eq!(status["dimensions"]["covered"], json!(["trigger", "users"]));
}

#[test]
fn readiness_needs_every_dimension_and_no_open_blocking_question() {
    let ws = new_ws();
    start(&ws, "bugfix");
    cover_everything(&ws, "bugfix");
    let status = call(&ws, "flow_status", json!({ "topic": "checkout" }));
    assert_eq!(
        (status["ready"].clone(), status["ready_blockers"].clone()),
        (json!(true), json!([]))
    );

    // 非阻塞的开放问题不挡路，但会被列出来
    record(
        &ws,
        "repro",
        "线上还有别的入口吗？",
        json!({ "blocking": false }),
    );
    let status = call(&ws, "flow_status", json!({ "topic": "checkout" }));
    assert_eq!(
        (status["ready"].clone(), status["open_questions"].clone()),
        (json!(true), json!(1))
    );

    // 阻塞性的开放问题挡路，并说明差什么
    record(&ws, "repro", "测试账号怎么拿？", json!({}));
    let status = call(&ws, "flow_status", json!({ "topic": "checkout" }));
    assert_eq!(status["ready"], false);
    assert_eq!(
        status["ready_blockers"],
        json!(["还有 1 个阻塞性问题没回答"])
    );
}

#[test]
fn vague_answers_are_rejected_unless_allowed() {
    let ws = new_ws();
    start(&ws, "feature");
    for vague in [
        "随便",
        "TBD",
        "up to you",
        "都行",
        "不确定",
        "whatever",
        "ok",
    ] {
        let err = fails(
            &ws,
            "flow_record",
            json!({
                "topic": "checkout", "dimension": "users", "question": "谁来用？", "answer": vague,
            }),
        );
        assert!(err.contains("含糊"), "{vague}: {err}");
    }
    // 含糊词只是引子、后面有具体决定的回答可以过
    let specific = record(
        &ws,
        "users",
        "谁来用？",
        json!({ "answer": "不确定要不要给客服开权限；先只给买家，客服这边上线后再评估" }),
    );
    assert_eq!(specific["question"]["vague"], false);

    assert!(is_vague("up to you", 8));
    assert!(is_vague("按默认", 8));
    assert!(!is_vague(
        "whatever — use Postgres because ops already runs it in prod",
        8
    ));

    // 打开 allow_vague 之后放行，但如实标记
    let lenient = FlowConfig {
        allow_vague: true,
        ..FlowConfig::default()
    };
    let flagged = call_with(
        &ws,
        &lenient,
        "flow_record",
        json!({ "topic": "checkout", "dimension": "trigger", "question": "从哪触发？", "answer": "随便" }),
    );
    assert_eq!(
        (
            flagged["question"]["vague"].clone(),
            flagged["question"]["status"].clone()
        ),
        (json!(true), json!("answered"))
    );
    let status = call(&ws, "flow_status", json!({ "topic": "checkout" }));
    assert_eq!(status["counts"]["vague"], 1);
}

#[test]
fn deferred_questions_need_an_assumption_and_do_not_block() {
    let ws = new_ws();
    start(&ws, "spike");
    let no_assumption = fails(
        &ws,
        "flow_record",
        json!({ "topic": "checkout", "dimension": "limit", "question": "时间盒多久？", "reason": "先不聊" }),
    );
    assert!(no_assumption.contains("assumption"), "{no_assumption}");
    let deferred = record(
        &ws,
        "limit",
        "时间盒多久？",
        json!({ "assumption": "最多两天，到点就出结论", "reason": "还没和主管确认排期" }),
    );
    assert_eq!(
        (
            deferred["question"]["status"].clone(),
            deferred["covered"].clone()
        ),
        (json!("deferred"), json!(["limit"]))
    );
    // 回答与推迟互斥
    assert!(fails(&ws, "flow_record", json!({
        "topic": "checkout", "dimension": "method", "question": "怎么验证？", "answer": "写一个最小实验", "assumption": "先不验证",
    }))
    .contains("互斥"));

    for dimension in dimensions("spike")
        .unwrap()
        .iter()
        .filter(|dimension| dimension.id != "limit")
    {
        record(
            &ws,
            dimension.id,
            &format!("{} 要问什么？", dimension.id),
            json!({ "answer": format!("{}：按最小实验的结论来定", dimension.id) }),
        );
    }
    let status = call(&ws, "flow_status", json!({ "topic": "checkout" }));
    assert_eq!(
        (
            status["ready"].clone(),
            status["counts"]["deferred"].clone()
        ),
        (json!(true), json!(1))
    );
    let assumptions = status["assumptions"].as_array().unwrap();
    assert_eq!(
        (
            assumptions[0]["question"].clone(),
            assumptions[0]["assumption"].clone()
        ),
        (json!("时间盒多久？"), json!("最多两天，到点就出结论"))
    );
}

#[test]
fn sources_capture_the_quoted_line() {
    let ws = new_ws();
    put(&ws, "docs/spec.md", SPEC);
    start(&ws, "feature");
    let res = record(
        &ws,
        "trigger",
        "自动重试还是手动？",
        json!({
            "answer": "手动：订单详情页提供「再试一次」按钮",
            "sources": ["docs/spec.md:3", "docs/spec.md"],
        }),
    );
    let sources = res["question"]["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(
        (
            sources[0]["path"].clone(),
            sources[0]["line"].clone(),
            sources[0]["quote"].clone()
        ),
        (
            json!("docs/spec.md"),
            json!(3),
            json!("超时 5 秒后提示用户重试，不自动重试。")
        )
    );
    assert_eq!(
        (sources[1]["line"].clone(), sources[1]["quote"].clone()),
        (json!(1), json!("# 结账"))
    );

    for bad in ["docs/spec.md:99", "docs/missing.md:1", "docs/spec.md:x"] {
        let err = fails(
            &ws,
            "flow_record",
            json!({
                "topic": "checkout", "dimension": "edge", "question": "并发点两次会怎样？",
                "answer": "用幂等键挡住第二次提交，返回第一次的结果", "sources": [bad],
            }),
        );
        assert!(err.contains(bad), "{bad}: {err}");
    }
    let outside = tempfile::tempdir().unwrap();
    put(&outside, "outside.md", "外部文档\n");
    let escape = fails(
        &ws,
        "flow_record",
        json!({
            "topic": "checkout", "dimension": "edge", "question": "并发点两次会怎样？",
            "answer": "用幂等键挡住第二次提交，返回第一次的结果", "sources": [outside.path().join("outside.md").to_string_lossy()],
        }),
    );
    assert!(escape.contains("工作区"), "{escape}");
}

// ───────── 简报 ─────────

#[test]
fn brief_is_gated_on_readiness_and_assembled_from_the_ledger() {
    let ws = new_ws();
    put(&ws, "docs/spec.md", SPEC);
    start(&ws, "refactor");
    let gated = fails(&ws, "flow_brief", json!({ "topic": "checkout" }));
    assert!(
        gated.contains("require_ready=false") && gated.contains("6 个维度"),
        "{gated}"
    );
    let draft = call(
        &ws,
        "flow_brief",
        json!({ "topic": "checkout", "require_ready": false }),
    );
    assert_eq!(draft["ready"], false);
    assert!(draft["markdown"].as_str().unwrap().contains("草稿"));

    record(
        &ws,
        "invariants",
        "哪些对外行为不能变？",
        json!({ "answer": "导出文件的列顺序与表头不能变", "sources": ["docs/spec.md:3"] }),
    );
    record(
        &ws,
        "scope",
        "改哪些模块？",
        json!({ "answer": "只改 export 模块和它的测试" }),
    );
    record(
        &ws,
        "rollout",
        "能否分步合入？",
        json!({ "assumption": "分三步，每步可独立回滚", "reason": "等评审后再定" }),
    );
    record(
        &ws,
        "evidence",
        "靠什么证明行为没变？",
        json!({ "answer": "导出的黄金文件逐字节对比" }),
    );
    record(
        &ws,
        "risk",
        "最容易出问题的地方？",
        json!({ "answer": "日期列的格式化在边界值上会变" }),
    );
    record(
        &ws,
        "goal",
        "为什么现在重构？",
        json!({ "answer": "导出逻辑重复了四份，改一处漏三处" }),
    );
    record(
        &ws,
        "goal",
        "还有别的动机吗？",
        json!({ "blocking": false }),
    );

    let brief = call(&ws, "flow_brief", json!({ "topic": "checkout" }));
    assert_eq!(
        (brief["ready"].clone(), brief["open_questions"].clone()),
        (json!(true), json!(1))
    );
    let markdown = brief["markdown"].as_str().unwrap();
    for section in [
        "# 需求简报：",
        "## 目标",
        "## 决定",
        "## 假设",
        "## 未闭合的问题",
        "## 覆盖情况",
    ] {
        assert!(markdown.contains(section), "缺少 {section}\n{markdown}");
    }
    assert!(!markdown.contains("草稿"));
    assert!(markdown.contains("- 导出文件的列顺序与表头不能变"));
    assert!(markdown.contains("docs/spec.md:3"));
    assert!(markdown.contains("分三步，每步可独立回滚"));
    assert!(markdown.contains("还有别的动机吗？"));
    // 覆盖情况把每个维度都列出来，推迟过的维度也标明
    assert!(markdown.contains("| rollout | 已推迟"));
    assert!(markdown.contains("| scope | 已回答"));
}

// ───────── 进度记录与交接 ─────────

#[test]
fn done_notes_need_evidence_that_actually_passes() {
    let ws = new_ws();
    put(&ws, "src/retry.rs", "pub fn retry() {}\n");
    start(&ws, "feature");
    assert!(
        fails(
            &ws,
            "flow_note",
            json!({ "topic": "checkout", "kind": "done", "text": "写完重试逻辑" })
        )
        .contains("证据")
    );
    let failing = fails(
        &ws,
        "flow_note",
        json!({
            "topic": "checkout", "kind": "done", "text": "写完重试逻辑", "evidence": [{ "command": "cargo test", "exit_code": 101 }],
        }),
    );
    assert!(failing.contains("退出码"), "{failing}");
    assert!(fails(&ws, "flow_note", json!({
        "topic": "checkout", "kind": "done", "text": "写完重试逻辑", "evidence": [{ "path": "src/missing.rs", "line": 1 }],
    }))
    .contains("src/missing.rs"));
    assert!(fails(&ws, "flow_note", json!({
        "topic": "checkout", "kind": "done", "text": "写完重试逻辑", "evidence": [{ "path": "src/retry.rs", "line": 99 }],
    }))
    .contains("99"));
    assert!(
        fails(
            &ws,
            "flow_note",
            json!({ "topic": "checkout", "kind": "shrug", "text": "x" })
        )
        .contains("kind")
    );
    assert!(
        fails(
            &ws,
            "flow_note",
            json!({
                "topic": "checkout", "kind": "done", "text": "写完重试逻辑", "evidence": "yes",
            })
        )
        .contains("evidence")
    );

    let done = note(
        &ws,
        "done",
        "重试逻辑写完，单测通过",
        json!({ "evidence": [{ "command": "cargo test -p shop retry", "exit_code": 0 }, { "path": "src/retry.rs", "line": 1 }] }),
    );
    assert_eq!(
        (done["note"]["id"].clone(), done["notes"].clone()),
        (json!("n1"), json!(1))
    );
    // 没有证据的工作只能记成 progress：做了，但不等于完成
    assert_eq!(
        note(&ws, "progress", "幂等键写到一半", json!({}))["note"]["kind"],
        "progress"
    );
    // 过长的记录被裁到上限
    assert_eq!(
        note(&ws, "context", &"长".repeat(5000), json!({}))["note"]["chars"],
        2000
    );
}

#[test]
fn handoff_reports_what_is_verified_and_what_is_left() {
    let ws = new_ws();
    start(&ws, "feature");
    let empty = call(&ws, "flow_handoff", json!({ "topic": "checkout" }));
    assert_eq!(
        (empty["complete"].clone(), empty["issues"].clone()),
        (json!(false), json!(["没有记录下一步"]))
    );

    note(
        &ws,
        "context",
        "改动集中在 src/checkout 与 tests/checkout.rs",
        json!({}),
    );
    note(
        &ws,
        "done",
        "重试逻辑完成",
        json!({ "evidence": [{ "command": "cargo test -p shop", "exit_code": 0 }] }),
    );
    note(&ws, "progress", "幂等键写到一半", json!({}));
    note(&ws, "blocked", "等支付网关的沙箱账号", json!({}));
    note(&ws, "decision", "重试上限放配置，不写死", json!({}));
    note(
        &ws,
        "next",
        "先补幂等键的测试，再跑 cargo test -p shop",
        json!({}),
    );

    let res = call(&ws, "flow_handoff", json!({ "topic": "checkout" }));
    assert_eq!(
        (res["complete"].clone(), res["issues"].clone()),
        (json!(true), json!([]))
    );
    let markdown = res["markdown"].as_str().unwrap();
    let sections = [
        "# 交接：",
        "## 目标",
        "## 已完成（有证据）",
        "## 进行中（未验证）",
        "## 受阻",
        "## 决定与假设",
        "## 下一步",
        "## 未闭合的问题",
    ];
    let mut previous: Option<usize> = None;
    for section in sections {
        let at = markdown
            .find(section)
            .unwrap_or_else(|| panic!("缺少 {section}\n{markdown}"));
        assert!(
            previous.is_none_or(|before| at > before),
            "{section} 的顺序不对\n{markdown}"
        );
        previous = Some(at);
    }
    assert!(markdown.contains("`cargo test -p shop`（退出码 0）"));
    assert!(markdown.contains("幂等键写到一半"));
    assert!(markdown.contains("重试上限放配置"));
    assert!(markdown.contains(GOAL));

    // 访谈里没收尾的问题进交接：对接手的人是信息，不算交接文档本身的缺陷
    record(&ws, "users", "客服能不能代触发？", json!({}));
    let later = call(&ws, "flow_handoff", json!({ "topic": "checkout" }));
    assert_eq!(
        (later["complete"].clone(), later["open_questions"].clone()),
        (json!(true), json!(1))
    );
    assert!(
        later["markdown"]
            .as_str()
            .unwrap()
            .contains("客服能不能代触发？")
    );
}

// ───────── 持久化、校验与输出边界 ─────────

#[test]
fn topics_persist_and_are_listed() {
    let ws = new_ws();
    let auto = call(
        &ws,
        "flow_start",
        json!({ "kind": "bugfix", "title": "登录偶发 500", "goal": GOAL }),
    );
    assert_eq!(auto["topic"]["id"], "topic-001");
    start(&ws, "feature");
    let list = call(&ws, "flow_status", json!({}));
    let ids: Vec<&str> = list["topics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|topic| topic["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["checkout", "topic-001"]);
    // 磁盘上的台账就是唯一事实源
    let again = call(&ws, "flow_status", json!({ "topic": "topic-001" }));
    assert_eq!(
        (
            again["topic"]["kind"].clone(),
            again["topic"]["goal"].clone()
        ),
        (json!("bugfix"), json!(GOAL))
    );

    assert!(
        fails(
            &ws,
            "flow_record",
            json!({ "topic": "ghost", "dimension": "users", "question": "q" })
        )
        .contains("ghost")
    );
    let bad_dimension = fails(
        &ws,
        "flow_record",
        json!({ "topic": "checkout", "dimension": "vibes", "question": "q" }),
    );
    assert!(
        bad_dimension.contains("vibes") && bad_dimension.contains("users"),
        "{bad_dimension}"
    );
    assert!(
        fails(
            &ws,
            "flow_record",
            json!({ "topic": "checkout", "question": "q" })
        )
        .contains("dimension")
    );
    assert!(
        fails(
            &ws,
            "flow_record",
            json!({ "topic": "checkout", "question_id": "q99", "answer": "一个足够长的回答内容" })
        )
        .contains("q99")
    );
    assert!(fails(&ws, "flow_handoff", json!({ "topic": "ghost" })).contains("ghost"));
    assert!(fails(&ws, "flow_brief", json!({})).contains("topic"));
    assert!(fails(&ws, "flow_nope", json!({})).contains("flow_nope"));
}

#[test]
fn notes_are_capped_and_long_documents_stay_bounded() {
    let ws = new_ws();
    start(&ws, "feature");
    let small = FlowConfig {
        max_notes: 20,
        ..FlowConfig::default()
    };
    for i in 0..20 {
        call_with(
            &ws,
            &small,
            "flow_note",
            json!({ "topic": "checkout", "kind": "context", "text": format!("背景 {i}") }),
        );
    }
    assert!(
        fails_with(
            &ws,
            &small,
            "flow_note",
            json!({ "topic": "checkout", "kind": "context", "text": "再多一条" })
        )
        .contains("max_notes")
    );

    for i in 0..210 {
        record(
            &ws,
            "users",
            &format!("第 {i} 个还没问完的细节：买家账号被风控时能不能重试？"),
            json!({ "blocking": false }),
        );
    }
    // 状态视图：清单封顶 200 条，其余如实报数
    let status_raw = dispatch_tool_at(
        "flow_status",
        &json!({ "topic": "checkout" }),
        &FlowConfig::default(),
        ws.path(),
    );
    let status_text = status_raw["content"][0]["text"].as_str().unwrap();
    assert_ne!(status_raw["isError"], true, "{status_text}");
    let status: Value = serde_json::from_str(status_text).unwrap();
    assert_eq!(
        status["questions"].as_array().unwrap().len(),
        200,
        "清单应当封顶"
    );
    assert_eq!(
        status["omitted"],
        json!({ "questions": 10, "note": "另有 10 条问题未列出" })
    );
    assert_eq!(status["open_questions"], 210);
    assert!(
        status_text.len() < 128 * 1024,
        "状态输出 {} 字节",
        status_text.len()
    );

    // 简报同理：正文只列 200 条，并说明还有多少没列出
    let brief_raw = dispatch_tool_at(
        "flow_brief",
        &json!({ "topic": "checkout", "require_ready": false }),
        &FlowConfig::default(),
        ws.path(),
    );
    let brief_text = brief_raw["content"][0]["text"].as_str().unwrap();
    assert_ne!(brief_raw["isError"], true, "{brief_text}");
    let brief: Value = serde_json::from_str(brief_text).unwrap();
    let markdown = brief["markdown"].as_str().unwrap();
    assert_eq!(markdown.matches("\n- 第 ").count(), 200, "简报应当封顶");
    assert!(
        markdown.contains("另有 10 条未闭合的问题未列出"),
        "{markdown}"
    );
    assert!(
        brief_text.len() < 128 * 1024,
        "简报输出 {} 字节",
        brief_text.len()
    );
}
