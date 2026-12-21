use serde_json::{Value, json};
use tempfile::TempDir;
use zhuye_agent_swarm::config::SwarmConfig;
use zhuye_agent_swarm::{dispatch_tool_at, tools_json};

fn text(v: &Value) -> String {
    v["content"][0]["text"].as_str().unwrap().to_string()
}

fn parse(v: &Value) -> Value {
    serde_json::from_str(&text(v)).unwrap()
}

fn call(ws: &TempDir, name: &str, args: Value) -> Value {
    dispatch_tool_at(name, &args, &SwarmConfig::default(), ws.path())
}

fn call_cfg(ws: &TempDir, cfg: &SwarmConfig, name: &str, args: Value) -> Value {
    dispatch_tool_at(name, &args, cfg, ws.path())
}

/// 成功调用并解析 JSON 结果。
fn ok(ws: &TempDir, name: &str, args: Value) -> Value {
    let v = call(ws, name, args);
    assert_ne!(v["isError"], true, "{name} => {}", text(&v));
    parse(&v)
}

/// 期望失败并返回错误文本。
fn fails(ws: &TempDir, name: &str, args: Value) -> String {
    let v = call(ws, name, args);
    assert_eq!(
        v["isError"],
        true,
        "{name} unexpectedly succeeded: {}",
        text(&v)
    );
    text(&v)
}

fn runs_dir(ws: &TempDir) -> std::path::PathBuf {
    ws.path().join(".zhuye/swarm/runs")
}

fn finding(sev: &str, title: &str, path: &str, line: u64) -> Value {
    json!({ "severity": sev, "title": title, "path": path, "line": line, "description": "d" })
}

fn report(status: &str, findings: Vec<Value>) -> Value {
    json!({ "status": status, "title": "r", "findings": findings, "summary": "s" })
}

fn submit(ws: &TempDir, run: &str, brief: &str, rep: Value) -> Value {
    ok(
        ws,
        "swarm_report_submit",
        json!({ "run_id": run, "brief_id": brief, "report": rep }),
    )
}

fn brief(ws: &TempDir, run: &str, role: &str, title: &str) -> String {
    ok(
        ws,
        "swarm_brief_add",
        json!({
            "run_id": run,
            "role": role,
            "title": title,
            "instructions": "逐行审查认证模块，定位注入、越权与令牌校验缺陷。",
        }),
    )["brief_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn create(ws: &TempDir, run: &str, pattern: &str) -> Value {
    ok(
        ws,
        "swarm_run_create",
        json!({ "run_id": run, "title": "认证模块评审", "pattern": pattern }),
    )
}

#[test]
fn tool_catalog_has_seven_prefixed_tools() {
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "swarm_brief_add",
            "swarm_list",
            "swarm_merge",
            "swarm_report_submit",
            "swarm_run_create",
            "swarm_status",
            "swarm_verify",
        ]
    );
    assert!(tools.iter().all(|t| t["inputSchema"].is_object()));
    // 只有查看类工具只读；会落盘的创建 / 简报 / 报告 / 合并 / 核验都是写工具
    let mut read_only: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    read_only.sort_unstable();
    assert_eq!(read_only, ["swarm_list", "swarm_status"]);
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["destructiveHint"] == false)
    );
}

#[test]
fn run_create_validates_and_is_idempotent() {
    let ws = tempfile::tempdir().unwrap();
    for bad in [
        "",
        "a",
        "../x",
        "a/b",
        "A B",
        "x.y",
        "-lead",
        "with_underscore",
    ] {
        let e = fails(
            &ws,
            "swarm_run_create",
            json!({ "run_id": bad, "title": "t", "pattern": "review" }),
        );
        assert!(e.contains("run_id"), "{bad:?} => {e}");
    }
    let long = "a".repeat(64);
    assert!(
        fails(
            &ws,
            "swarm_run_create",
            json!({ "run_id": long, "title": "t", "pattern": "review" })
        )
        .contains("run_id")
    );
    assert!(
        fails(
            &ws,
            "swarm_run_create",
            json!({ "run_id": "ok-run", "title": "t", "pattern": "storm" })
        )
        .contains("pattern")
    );
    assert!(
        fails(
            &ws,
            "swarm_run_create",
            json!({ "run_id": "ok-run", "pattern": "review" })
        )
        .contains("title")
    );

    let created = create(&ws, "auth-review", "review");
    assert_eq!(created["created"], true);
    assert_eq!(created["status"], "open");
    assert_eq!(created["max_parallel"], 4);
    assert!(runs_dir(&ws).join("auth-review/run.json").is_file());

    let again = create(&ws, "auth-review", "review");
    assert_eq!(again["created"], false, "{again}");
    assert_eq!(again["status"], "open");
}

#[test]
fn brief_is_validated_and_prompt_is_self_contained() {
    let ws = tempfile::tempdir().unwrap();
    create(&ws, "auth-review", "review");
    let base = json!({
        "run_id": "auth-review",
        "role": "reviewer",
        "title": "审查 src/auth",
        "instructions": "逐行审查认证模块，定位注入、越权与令牌校验缺陷。",
        "context": "上一轮发现 token 校验缺失。",
        "files": ["src/auth.rs", "src/token.rs"],
    });
    for (patch, needle) in [
        (json!({ "role": "wizard" }), "role"),
        (json!({ "title": " " }), "title"),
        (json!({ "instructions": "太短" }), "instructions"),
        (json!({ "files": ["a".repeat(2000)] }), "files"),
    ] {
        let mut args = base.clone();
        for (k, v) in patch.as_object().unwrap() {
            args[k] = v.clone();
        }
        let e = fails(&ws, "swarm_brief_add", args);
        assert!(e.contains(needle), "{needle} => {e}");
    }
    assert!(fails(
        &ws,
        "swarm_brief_add",
        json!({ "run_id": "nope", "role": "reviewer", "title": "t", "instructions": "x".repeat(40) })
    )
    .contains("nope"));

    let b = ok(&ws, "swarm_brief_add", base);
    assert_eq!(b["brief_id"], "b-001");
    assert_eq!(b["pending"], 1);
    let prompt = b["prompt"].as_str().unwrap();
    assert!(prompt.contains("逐行审查认证模块"), "{prompt}");
    assert!(prompt.contains("上一轮发现 token 校验缺失"), "{prompt}");
    assert!(prompt.contains("src/token.rs"), "{prompt}");
    assert!(
        prompt.contains("findings"),
        "prompt must state the report contract: {prompt}"
    );
    assert!(prompt.contains("不要编造"), "{prompt}");
    let report_path = b["report_path"].as_str().unwrap();
    assert!(
        std::path::Path::new(report_path).is_absolute(),
        "{report_path}"
    );
    assert!(
        report_path
            .replace('\\', "/")
            .ends_with(".zhuye/swarm/runs/auth-review/reports/b-001.json")
    );
    assert!(
        prompt.contains(report_path),
        "prompt must name the report path: {prompt}"
    );
    // 只读角色被明确禁止改动文件
    assert!(prompt.contains("不要修改任何文件"), "{prompt}");

    let b2 = brief(&ws, "auth-review", "scout", "侦察目录结构");
    assert_eq!(b2, "b-002");

    let st = ok(&ws, "swarm_status", json!({ "run_id": "auth-review" }));
    assert_eq!(st["briefs"]["total"], 2);
    assert_eq!(st["briefs"]["pending"], 2);
    assert_eq!(st["status"], "open");

    submit(&ws, "auth-review", "b-001", report("done", vec![]));
    let st = ok(&ws, "swarm_status", json!({ "run_id": "auth-review" }));
    assert_eq!(st["briefs"]["pending"], 1, "{st}");
    assert_eq!(st["briefs"]["submitted"], 1, "{st}");
}

#[test]
fn implementer_brief_allows_scoped_edits_but_others_stay_read_only() {
    let ws = tempfile::tempdir().unwrap();
    // 六个角色各发一份简报，放宽并发上限以免被 max_parallel 拦住
    ok(
        &ws,
        "swarm_run_create",
        json!({ "run_id": "impl-run", "title": "t", "pattern": "pipeline", "max_parallel": 8 }),
    );
    let args = |role: &str| {
        json!({
            "run_id": "impl-run",
            "role": role,
            "title": "t",
            "instructions": "实现令牌过期检查并补充单元测试覆盖。",
        })
    };
    for role in ["scout", "reviewer", "researcher", "oracle", "advisor"] {
        let p = ok(&ws, "swarm_brief_add", args(role))["prompt"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(p.contains("不要修改任何文件"), "{role}: {p}");
    }
    let p = ok(&ws, "swarm_brief_add", args("implementer"))["prompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!p.contains("不要修改任何文件"), "{p}");
    assert!(p.contains("只修改任务明确要求的文件"), "{p}");
}

#[test]
fn max_parallel_caps_pending_briefs() {
    let ws = tempfile::tempdir().unwrap();
    ok(
        &ws,
        "swarm_run_create",
        json!({ "run_id": "cap", "title": "t", "pattern": "fanout", "max_parallel": 1 }),
    );
    brief(&ws, "cap", "scout", "a");
    let e = fails(
        &ws,
        "swarm_brief_add",
        json!({
            "run_id": "cap",
            "role": "scout",
            "title": "b",
            "instructions": "x".repeat(40),
        }),
    );
    assert!(e.contains("并发上限"), "{e}");
    // 提交报告释放名额
    submit(&ws, "cap", "b-001", report("done", vec![]));
    assert_eq!(brief(&ws, "cap", "scout", "b"), "b-002");

    // 配置里的默认并发上限同样生效
    let ws2 = tempfile::tempdir().unwrap();
    let cfg = SwarmConfig {
        max_parallel: 2,
        ..SwarmConfig::default()
    };
    let v = call_cfg(
        &ws2,
        &cfg,
        "swarm_run_create",
        json!({ "run_id": "two", "title": "t", "pattern": "fanout" }),
    );
    assert_ne!(v["isError"], true);
    assert_eq!(parse(&v)["max_parallel"], 2);
}

#[test]
fn pipeline_stages_wait_for_the_previous_stage() {
    let ws = tempfile::tempdir().unwrap();
    create(&ws, "pipe", "pipeline");
    let args = |title: &str, stage: u64| {
        json!({
            "run_id": "pipe",
            "role": "reviewer",
            "title": title,
            "stage": stage,
            "instructions": "逐行审查认证模块，定位注入、越权与令牌校验缺陷。",
        })
    };
    assert_eq!(
        ok(&ws, "swarm_brief_add", args("s1", 1))["brief_id"],
        "b-001"
    );
    let e = fails(&ws, "swarm_brief_add", args("s2-too-early", 2));
    assert!(e.contains("stage"), "{e}");
    assert!(e.contains("b-001"), "names the blocking brief: {e}");
    submit(&ws, "pipe", "b-001", report("done", vec![]));
    assert_eq!(
        ok(&ws, "swarm_brief_add", args("s2", 2))["brief_id"],
        "b-002"
    );
    assert_eq!(
        ok(&ws, "swarm_brief_add", args("s2-bis", 2))["brief_id"],
        "b-003"
    );
    let e = fails(&ws, "swarm_brief_add", args("s4-skip", 4));
    assert!(e.contains("stage"), "{e}");
    let e = fails(&ws, "swarm_brief_add", args("s0", 0));
    assert!(e.contains("stage"), "{e}");

    // 非 pipeline 模式不接受分阶段
    create(&ws, "plain", "review");
    let e = fails(
        &ws,
        "swarm_brief_add",
        json!({
            "run_id": "plain",
            "role": "reviewer",
            "title": "t",
            "stage": 2,
            "instructions": "逐行审查认证模块，定位注入、越权与令牌校验缺陷。",
        }),
    );
    assert!(e.contains("pipeline"), "{e}");
}

#[test]
fn report_submit_validates_header_and_persists() {
    let ws = tempfile::tempdir().unwrap();
    create(&ws, "auth-review", "review");
    brief(&ws, "auth-review", "reviewer", "a");
    let sub = |body: Value| json!({ "run_id": "auth-review", "brief_id": "b-001", "report": body });
    for (body, needle) in [
        (json!({ "findings": [] }), "status"),
        (json!({ "status": "finished", "findings": [] }), "status"),
        (json!({ "status": "done" }), "findings"),
        (json!({ "status": "done", "findings": "none" }), "findings"),
        (
            json!({ "status": "done", "findings": [{ "severity": "high" }] }),
            "title",
        ),
        (
            json!({ "status": "done", "findings": [{ "title": "t", "severity": "huge" }] }),
            "severity",
        ),
    ] {
        let e = fails(&ws, "swarm_report_submit", sub(body));
        assert!(e.contains(needle), "{needle} => {e}");
    }
    assert!(fails(
        &ws,
        "swarm_report_submit",
        json!({ "run_id": "auth-review", "brief_id": "b-999", "report": report("done", vec![]) })
    )
    .contains("b-999"));
    // 既没有 brief_id 也没有 role 的临时报告无法归属
    assert!(
        fails(
            &ws,
            "swarm_report_submit",
            json!({ "run_id": "auth-review", "report": report("done", vec![]) })
        )
        .contains("role")
    );

    let saved = submit(
        &ws,
        "auth-review",
        "b-001",
        report(
            "done",
            vec![
                finding("high", "SQL injection in login", "src/auth.rs", 40),
                finding("low", "Weak default", "src/config.rs", 0),
            ],
        ),
    );
    assert_eq!(saved["report_id"], "b-001");
    assert_eq!(saved["findings"], 2);
    let file = runs_dir(&ws).join("auth-review/reports/b-001.json");
    let on_disk: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(on_disk["status"], "done");
    assert_eq!(on_disk["findings"].as_array().unwrap().len(), 2);
    assert_eq!(
        on_disk["severity"],
        json!({ "high": 1, "low": 1 }),
        "severity tallies are stored with the report: {on_disk}"
    );

    // 报告也可以由子代理直接写盘后按路径提交
    let adhoc = ws.path().join("subagent-report.json");
    std::fs::write(
        &adhoc,
        report("partial", vec![finding("medium", "m", "src/auth.rs", 7)]).to_string(),
    )
    .unwrap();
    brief(&ws, "auth-review", "researcher", "b");
    let by_path = ok(
        &ws,
        "swarm_report_submit",
        json!({ "run_id": "auth-review", "brief_id": "b-002", "path": adhoc.to_string_lossy() }),
    );
    assert_eq!(by_path["status"], "partial");
    assert_eq!(by_path["findings"], 1);

    // 重复提交覆盖同一份报告，而不是产生第二份
    let again = submit(&ws, "auth-review", "b-001", report("blocked", vec![]));
    assert_eq!(again["status"], "blocked");
    let st = ok(&ws, "swarm_status", json!({ "run_id": "auth-review" }));
    assert_eq!(st["reports"]["total"], 2, "{st}");
    assert_eq!(st["reports"]["by_status"]["blocked"], 1, "{st}");
    assert_eq!(st["reports"]["by_status"]["partial"], 1, "{st}");
}

#[test]
fn merge_builds_consensus_singles_and_keeps_disagreements() {
    let ws = tempfile::tempdir().unwrap();
    create(&ws, "auth-review", "review");
    for t in ["a", "b", "c"] {
        brief(&ws, "auth-review", "reviewer", t);
    }
    // 三份报告对同一问题的描述各不相同，行号相近 → 合并为 3/3
    submit(
        &ws,
        "auth-review",
        "b-001",
        report(
            "done",
            vec![
                finding("high", "SQL injection in login", "src/auth.rs", 40),
                finding("medium", "Token not rotated", "src/token.rs", 10),
                finding("high", "Wide conflict issue", "src/a.rs", 100),
            ],
        ),
    );
    submit(
        &ws,
        "auth-review",
        "b-002",
        report(
            "done",
            vec![
                finding(
                    "high",
                    "Sql injection in the login handler",
                    "src/auth.rs",
                    42,
                ),
                finding("low", "Wide conflict issue", "src/a.rs", 103),
            ],
        ),
    );
    submit(
        &ws,
        "auth-review",
        "b-003",
        report(
            "partial",
            vec![
                finding("medium", "login has SQL injection", "./src/auth.rs", 45),
                // 同名问题但落在另一个文件：不是同一件事
                finding("medium", "Token not rotated", "src/other.rs", 10),
            ],
        ),
    );

    let m = ok(&ws, "swarm_merge", json!({ "run_id": "auth-review" }));
    assert_eq!(m["reports"], 3, "{m}");
    assert_eq!(m["findings_total"], 7, "{m}");
    assert_eq!(m["issues"], 4, "{m}");
    let top = &m["consensus"][0];
    assert_eq!(top["count"], 3);
    assert_eq!(top["raised_by"], "3/3");
    assert_eq!(top["severity"], "high");
    assert_eq!(top["path"], "src/auth.rs");
    assert_eq!(top["reports"].as_array().unwrap().len(), 3);
    assert_eq!(top["conflict"], false, "{top}");

    // 同一位置上严重度相差两档：合并为一个问题，但双方立场都保留
    let conflict_issue = m["consensus"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["path"] == "src/a.rs")
        .expect("wide issue merged");
    assert_eq!(conflict_issue["count"], 2);
    assert_eq!(conflict_issue["conflict"], true, "{conflict_issue}");
    let positions = conflict_issue["positions"].as_array().unwrap();
    assert_eq!(positions.len(), 2);
    assert_eq!(
        (
            positions[0]["report"].as_str().unwrap(),
            positions[1]["report"].as_str().unwrap()
        ),
        ("b-001", "b-002")
    );
    assert_eq!(
        (
            positions[0]["severity"].as_str().unwrap(),
            positions[1]["severity"].as_str().unwrap()
        ),
        ("high", "low")
    );

    // 只有一份报告提出的问题进入 singles，保留来源
    let singles = m["singles"].as_array().unwrap();
    assert_eq!(singles.len(), 2, "{singles:?}");
    let token: Vec<&Value> = singles
        .iter()
        .filter(|s| s["title"].as_str().unwrap().contains("Token"))
        .collect();
    assert_eq!(
        token.len(),
        2,
        "same title on different files stays separate: {singles:?}"
    );
    assert!(
        token
            .iter()
            .all(|s| s["count"] == 1 && s["raised_by"] == "1/3"),
        "{singles:?}"
    );
    assert_eq!(singles[0]["reports"].as_array().unwrap().len(), 1);

    // 仍未完成的报告被点名
    assert_eq!(m["incomplete"].as_array().unwrap().len(), 1, "{m}");
    assert_eq!(m["incomplete"][0]["report"], "b-003");

    let digest = m["digest"].as_str().unwrap();
    assert!(digest.contains("3/3"), "{digest}");
    assert!(
        digest.contains("b-001") && digest.contains("b-002"),
        "digest cites reports: {digest}"
    );
    assert!(digest.contains("分歧"), "{digest}");
    assert!(digest.contains("partial"), "{digest}");

    let merged: Value = serde_json::from_slice(
        &std::fs::read(runs_dir(&ws).join("auth-review/merge.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(merged["issues"], 4);
    assert!(merged["merged_at"].as_str().is_some_and(|t| !t.is_empty()));
    let st = ok(&ws, "swarm_status", json!({ "run_id": "auth-review" }));
    assert_eq!(st["status"], "merged");
    assert_eq!(st["merge"]["consensus"], 2, "{st}");
    assert_eq!(st["merge"]["singles"], 2, "{st}");

    // 没有报告时无法合并
    create(&ws, "empty", "review");
    assert!(fails(&ws, "swarm_merge", json!({ "run_id": "empty" })).contains("报告"));
}

#[test]
fn findings_without_path_merge_on_title_similarity_only() {
    let ws = tempfile::tempdir().unwrap();
    create(&ws, "nopath", "review");
    brief(&ws, "nopath", "reviewer", "a");
    brief(&ws, "nopath", "researcher", "b");
    submit(
        &ws,
        "nopath",
        "b-001",
        report(
            "done",
            vec![
                finding("high", "Missing rate limit on login endpoint", "", 0),
                finding("low", "Unrelated note about docs", "", 0),
            ],
        ),
    );
    submit(
        &ws,
        "nopath",
        "b-002",
        report(
            "done",
            vec![finding(
                "medium",
                "Login endpoint lacks rate limiting",
                "",
                0,
            )],
        ),
    );
    let m = ok(&ws, "swarm_merge", json!({ "run_id": "nopath" }));
    assert_eq!(m["issues"], 2, "{m}");
    assert_eq!(m["consensus"].as_array().unwrap().len(), 1, "{m}");
    assert_eq!(m["singles"].as_array().unwrap().len(), 1, "{m}");
}

#[test]
fn digest_respects_the_configured_byte_cap() {
    let ws = tempfile::tempdir().unwrap();
    let cfg = SwarmConfig {
        digest_max_kb: 4,
        ..SwarmConfig::default()
    };
    let v = call_cfg(
        &ws,
        &cfg,
        "swarm_run_create",
        json!({ "run_id": "big", "title": "t", "pattern": "review" }),
    );
    assert_ne!(v["isError"], true);
    let findings: Vec<Value> = (0..300)
        .map(|i| {
            finding(
                "low",
                &format!("Finding number {i} with a fairly long descriptive title"),
                "src/a.rs",
                i * 50,
            )
        })
        .collect();
    call_cfg(
        &ws,
        &cfg,
        "swarm_report_submit",
        json!({ "run_id": "big", "role": "reviewer", "report": report("done", findings) }),
    );
    let v = call_cfg(&ws, &cfg, "swarm_merge", json!({ "run_id": "big" }));
    assert_ne!(v["isError"], true);
    let m = parse(&v);
    let digest = m["digest"].as_str().unwrap();
    assert!(digest.len() <= 4 * 1024, "{} bytes", digest.len());
    assert!(digest.contains("已截断"), "{digest}");
    assert_eq!(m["digest_truncated"], true);
    // 合并结果本身有界，完整清单落盘
    let full: Value =
        serde_json::from_slice(&std::fs::read(runs_dir(&ws).join("big/merge.json")).unwrap())
            .unwrap();
    assert_eq!(full["issues"], 300);
    assert_eq!(
        full["singles"].as_array().unwrap().len(),
        300,
        "merge.json keeps every issue"
    );
}

#[test]
fn verify_requires_evidence_for_every_claim() {
    let ws = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(ws.path().join("src")).unwrap();
    std::fs::write(
        ws.path().join("src/lib.rs"),
        "fn main() {\n    todo!()\n}\n",
    )
    .unwrap();
    create(&ws, "verify", "review");
    let rep = json!({
        "status": "done",
        "title": "oracle",
        "findings": [],
        "claims": [
            { "claim": "tests pass", "command": "cargo test", "exit_code": 0 },
            { "claim": "unsafe block exists", "file": "src/lib.rs", "line": 2 },
            { "claim": "an assertion without any evidence" },
            { "claim": "points at a missing file", "file": "src/nope.rs", "line": 1 },
            { "claim": "line beyond the file", "file": "src/lib.rs", "line": 999 },
            { "claim": "", "command": "true", "exit_code": 0 },
            { "claim": "failing command is still evidence", "command": "cargo clippy", "exit_code": 101 },
        ],
    });
    let sub = ok(
        &ws,
        "swarm_report_submit",
        json!({ "run_id": "verify", "role": "oracle", "report": rep }),
    );
    let report_id = sub["report_id"].as_str().unwrap().to_string();
    assert!(report_id.starts_with("r-"), "{sub}");

    let v = ok(&ws, "swarm_verify", json!({ "run_id": "verify" }));
    assert_eq!(v["claims"], 7, "{v}");
    assert_eq!(v["verified"], 3, "{v}");
    assert_eq!(v["unverified"], 4, "{v}");
    let reasons: Vec<String> = v["reports"][0]["unverified"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["reason"].as_str().unwrap().to_string())
        .collect();
    assert!(reasons.iter().any(|r| r.contains("证据")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.contains("不存在")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.contains("行号")), "{reasons:?}");
    assert!(reasons.iter().any(|r| r.contains("claim")), "{reasons:?}");
    assert!(runs_dir(&ws).join("verify/verification.json").is_file());

    let st = ok(&ws, "swarm_status", json!({ "run_id": "verify" }));
    assert_eq!(st["verification"]["verified"], 3, "{st}");
    assert_eq!(st["verification"]["unverified"], 4, "{st}");

    // 修正后的报告重新核验通过；核验是幂等的
    let mut fixed = rep.clone();
    fixed["claims"] = json!([{ "claim": "tests pass", "command": "cargo test", "exit_code": 0 }]);
    ok(
        &ws,
        "swarm_report_submit",
        json!({ "run_id": "verify", "report_id": report_id, "report": fixed }),
    );
    let v = ok(&ws, "swarm_verify", json!({ "run_id": "verify" }));
    assert_eq!(
        (
            v["claims"].as_u64(),
            v["verified"].as_u64(),
            v["unverified"].as_u64()
        ),
        (Some(1), Some(1), Some(0))
    );
    let v2 = ok(&ws, "swarm_verify", json!({ "run_id": "verify" }));
    assert_eq!(v["verified"], v2["verified"]);
}

#[test]
fn status_and_list_aggregate_runs() {
    let ws = tempfile::tempdir().unwrap();
    assert!(fails(&ws, "swarm_status", json!({ "run_id": "ghost" })).contains("ghost"));
    assert_eq!(
        ok(&ws, "swarm_list", json!({}))["runs"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    create(&ws, "first", "review");
    create(&ws, "second", "fanout");
    brief(&ws, "second", "reviewer", "a");
    submit(
        &ws,
        "second",
        "b-001",
        report(
            "done",
            vec![
                finding("high", "h", "a.rs", 1),
                finding("high", "h2", "a.rs", 2),
                finding("low", "l", "b.rs", 3),
            ],
        ),
    );
    let st = ok(&ws, "swarm_status", json!({ "run_id": "second" }));
    assert_eq!(st["title"], "认证模块评审");
    assert_eq!(st["pattern"], "fanout");
    assert_eq!(st["reports"]["total"], 1);
    assert_eq!(st["reports"]["by_status"]["done"], 1, "{st}");
    assert_eq!(st["findings"]["high"], 2, "{st}");
    assert_eq!(st["findings"]["low"], 1, "{st}");
    assert_eq!(st["briefs"]["total"], 1);
    assert_eq!(st["briefs"]["submitted"], 1);
    assert_eq!(st["reports"]["items"][0]["report"], "b-001", "{st}");
    assert_eq!(st["reports"]["items"][0]["claims"], 0, "{st}");

    // 列表按最近更新倒序
    let list = ok(&ws, "swarm_list", json!({}));
    let ids: Vec<&str> = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["run_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["second", "first"]);
    assert_eq!(list["runs"][0]["reports"], 1);
    assert_eq!(list["total"], 2);

    // run_id 在每个工具上都做同样的校验
    assert!(fails(&ws, "swarm_status", json!({ "run_id": "../first" })).contains("run_id"));
    assert!(fails(&ws, "swarm_merge", json!({ "run_id": "../first" })).contains("run_id"));
    assert!(fails(&ws, "swarm_verify", json!({ "run_id": "a/b" })).contains("run_id"));
}

#[test]
fn retention_prunes_oldest_runs_beyond_keep_runs() {
    let ws = tempfile::tempdir().unwrap();
    let cfg = SwarmConfig {
        keep_runs: 2,
        ..SwarmConfig::default()
    };
    let v = call_cfg(
        &ws,
        &cfg,
        "swarm_run_create",
        json!({ "run_id": "one", "title": "t", "pattern": "review" }),
    );
    assert_ne!(v["isError"], true);
    let v = call_cfg(
        &ws,
        &cfg,
        "swarm_run_create",
        json!({ "run_id": "two", "title": "t", "pattern": "review" }),
    );
    assert_ne!(v["isError"], true);
    assert!(runs_dir(&ws).join("one").is_dir());
    let v = call_cfg(
        &ws,
        &cfg,
        "swarm_run_create",
        json!({ "run_id": "three", "title": "t", "pattern": "review" }),
    );
    assert_ne!(v["isError"], true);
    assert_eq!(parse(&v)["pruned"], json!(["one"]), "{}", text(&v));
    assert!(!runs_dir(&ws).join("one").exists());
    let list = ok(&ws, "swarm_list", json!({}));
    let ids: Vec<&str> = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["run_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["three", "two"]);
}

#[test]
fn corrupt_state_is_reported_and_never_panics() {
    let ws = tempfile::tempdir().unwrap();
    create(&ws, "broken", "review");
    std::fs::write(runs_dir(&ws).join("broken/run.json"), b"{not json").unwrap();
    let e = fails(&ws, "swarm_status", json!({ "run_id": "broken" }));
    assert!(e.contains("损坏"), "{e}");
    // 列表跳过损坏的运行，而不是整体失败
    assert_eq!(ok(&ws, "swarm_list", json!({}))["total"], 0);
    // 重新创建会恢复可用状态
    let v = call(
        &ws,
        "swarm_run_create",
        json!({ "run_id": "broken", "title": "again", "pattern": "review" }),
    );
    assert_eq!(parse(&v)["title"], "again", "{}", text(&v));

    // 目录里混入无关内容也不影响
    std::fs::create_dir_all(runs_dir(&ws).join("junk")).unwrap();
    assert_eq!(ok(&ws, "swarm_list", json!({}))["total"], 1);

    let v = call(&ws, "swarm_nope", json!({}));
    assert_eq!(v["isError"], true);
    assert!(text(&v).contains("swarm_nope"));
}

#[test]
fn default_dispatch_uses_the_workspace_under_cwd() {
    // `dispatch_tool` 以当前工作目录为工作区根；这里只验证它不会 panic 且返回合法结果
    let v = zhuye_agent_swarm::dispatch_tool("swarm_list", &json!({}), &SwarmConfig::default());
    assert_ne!(v["isError"], true, "{}", text(&v));
    assert!(parse(&v)["runs"].is_array());
}
