//! `agent-swarm`：在宿主原生子代理之上补角色库、简报与报告账本、多评审共识合并、证据式完工核验。
//!
//! 状态存放在工作区的 `.zhuye/swarm/runs/<run_id>/`（JSON）。本库不派生子代理：
//! 它只产出可直接交给子代理的提示，并把子代理交回的报告归并成主线程需要的那一份摘要。

pub mod config;
pub mod merge;
pub mod roles;
pub mod store;
pub mod verify;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, mutating_tool, opt_str, opt_str_vec, opt_u64, readonly_tool, req_str,
    resolve_path, tool_json_result,
};

use crate::config::SwarmConfig;
use crate::store::{
    BRIEF_PENDING, BRIEF_SUBMITTED, Brief, MAX_REPORT_BYTES, PATTERN_PIPELINE, PATTERNS, Report,
    ReportMeta, Run, STATUS_MERGED, STATUS_OPEN, Store, next_adhoc_id, now, report_meta,
    validate_report, validate_run_id,
};

const MAX_TITLE: usize = 200;
const MAX_INSTRUCTIONS: usize = 16 * 1024;
const MAX_CONTEXT: usize = 32 * 1024;
const MAX_FILES: usize = 50;
const MAX_FILE_LEN: usize = 1024;
const MIN_INSTRUCTIONS_CHARS: usize = 12;
const MAX_STAGE: u64 = 32;

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    let run_id = json!({ "type": "string", "description": "运行 id：小写字母、数字与连字符，如 `auth-review`" });
    let role = || json!({ "type": "string", "enum": ["scout", "reviewer", "researcher", "oracle", "implementer", "advisor"] });
    json!({
        "tools": [
            mutating_tool(
                "swarm_run_create",
                "创建一次子代理协作运行（pattern：review 多评审 / fanout 并行分工 / pipeline 分阶段）。同一 run_id 重复调用返回既有运行。",
                json!({
                    "type": "object",
                    "properties": {
                        "run_id": run_id,
                        "title": { "type": "string", "description": "运行标题" },
                        "pattern": { "type": "string", "enum": ["review", "fanout", "pipeline"] },
                        "max_parallel": { "type": "integer", "minimum": 1, "maximum": 32, "description": "本运行的并发上限，默认取插件配置" }
                    },
                    "required": ["run_id", "title", "pattern"]
                }),
                false
            ),
            mutating_tool(
                "swarm_brief_add",
                "为子代理写一份简报，返回可直接交给它的完整提示与报告落盘路径。",
                json!({
                    "type": "object",
                    "properties": {
                        "run_id": run_id,
                        "role": role(),
                        "title": { "type": "string", "description": "一句话任务标题" },
                        "instructions": { "type": "string", "description": "要做的事、范围与完成标准（至少 12 字）" },
                        "context": { "type": "string", "description": "子代理必须知道的背景" },
                        "files": { "type": "array", "items": { "type": "string" }, "description": "关注的文件或目录" },
                        "stage": { "type": "integer", "minimum": 1, "maximum": 32, "description": "仅 pipeline 模式：所属阶段，前一阶段全部提交后才能创建下一阶段" }
                    },
                    "required": ["run_id", "role", "title", "instructions"]
                }),
                false
            ),
            mutating_tool(
                "swarm_report_submit",
                "校验子代理报告（status、findings[]）后归档到运行目录；可内联提交，也可提交子代理写好的 JSON 文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "run_id": run_id,
                        "brief_id": { "type": "string", "description": "对应的简报 id（如 b-001）" },
                        "report_id": { "type": "string", "description": "要覆盖的既有报告 id" },
                        "role": role(),
                        "report": { "type": "object", "description": "报告 JSON：{status, title, findings[], claims[], summary}" },
                        "path": { "type": "string", "description": "报告 JSON 文件路径（与 report 二选一）" }
                    },
                    "required": ["run_id"]
                }),
                false
            ),
            mutating_tool(
                "swarm_merge",
                "跨报告去重合并：同一位置的问题按 path + 行号邻近 + 标题用词重合度归并，输出共识（N/M 位提出）、分歧与单一来源，并生成有界摘要。",
                json!({
                    "type": "object",
                    "properties": {
                        "run_id": run_id,
                        "digest_max_kb": { "type": "integer", "minimum": 2, "maximum": 64, "description": "本次摘要正文的字节上限（KiB），默认取插件配置" }
                    },
                    "required": ["run_id"]
                }),
                false
            ),
            mutating_tool(
                "swarm_verify",
                "逐条核验报告里的 claim：必须带命令 + 退出码，或存在的文件 + 行号，否则列为未证实。只检查证据，不执行命令。",
                json!({ "type": "object", "properties": { "run_id": run_id }, "required": ["run_id"] }),
                false
            ),
            readonly_tool(
                "swarm_status",
                "查看一次运行的进度：简报待办、报告状态、发现严重度分布、合并与核验结论。",
                json!({ "type": "object", "properties": { "run_id": run_id }, "required": ["run_id"] })
            ),
            readonly_tool(
                "swarm_list",
                "列出工作区内全部协作运行，按最近更新倒序。",
                json!({ "type": "object", "properties": {} })
            )
        ]
    })
}

/// 分发 MCP 工具调用（以当前工作目录为工作区根）。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &SwarmConfig) -> Value {
    dispatch_tool_at(
        name,
        args,
        cfg,
        &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    )
}

/// 分发 MCP 工具调用（显式工作区根，便于测试）。
pub fn dispatch_tool_at(name: &str, args: &Value, cfg: &SwarmConfig, workspace: &Path) -> Value {
    let store = Store::open(workspace);
    let res: Result<Value, String> = match name {
        "swarm_run_create" => run_create(&store, args, cfg),
        "swarm_brief_add" => brief_add(&store, args),
        "swarm_report_submit" => report_submit(&store, args),
        "swarm_merge" => merge_run(&store, args, cfg),
        "swarm_verify" => verify_run(&store, args, workspace),
        "swarm_status" => status(&store, args),
        "swarm_list" => Ok(list(&store)),
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}

fn bounded(raw: &str, max: usize, label: &str) -> Result<String, String> {
    if raw.chars().count() > max {
        Err(format!("`{label}` 超过 {max} 个字符"))
    } else {
        Ok(raw.to_string())
    }
}

fn run_create(store: &Store, args: &Value, cfg: &SwarmConfig) -> Result<Value, String> {
    let run_id = req_str(args, "run_id")?;
    validate_run_id(run_id)?;
    let title = bounded(req_str(args, "title")?, MAX_TITLE, "title")?;
    let pattern = req_str(args, "pattern")?;
    if !PATTERNS.contains(&pattern) {
        return Err(format!(
            "`pattern` 仅支持 {}，收到 `{pattern}`",
            PATTERNS.join(" / ")
        ));
    }
    let max_parallel = opt_u64(args, "max_parallel", cfg.max_parallel as u64).clamp(1, 32) as usize;
    // 已存在且可读的运行原样返回；记录损坏时落到下方重建
    if let Ok(run) = store.load(run_id) {
        return Ok(json!({
            "run_id": run.id,
            "title": run.title,
            "pattern": run.pattern,
            "status": run.status,
            "max_parallel": run.max_parallel,
            "dir": store.run_dir(run_id)?,
            "created": false,
            "pruned": []
        }));
    }
    let stamp = now();
    let run = Run {
        id: run_id.to_string(),
        title,
        pattern: pattern.to_string(),
        status: STATUS_OPEN.to_string(),
        max_parallel,
        created_at: stamp.clone(),
        updated_at: stamp,
        briefs: Vec::new(),
        reports: Vec::new(),
        merge: None,
        verification: None,
    };
    store.save(&run)?;
    let pruned = store.prune(cfg.keep_runs)?;
    Ok(json!({
        "run_id": run.id,
        "title": run.title,
        "pattern": run.pattern,
        "status": run.status,
        "max_parallel": run.max_parallel,
        "dir": store.run_dir(run_id)?,
        "created": true,
        "pruned": pruned
    }))
}

fn brief_add(store: &Store, args: &Value) -> Result<Value, String> {
    let run_id = req_str(args, "run_id")?;
    let mut run = store.load(run_id)?;
    let role_name = req_str(args, "role")?;
    let role = roles::find(role_name)
        .ok_or_else(|| format!("`role` 仅支持 {}，收到 `{role_name}`", roles::role_list()))?;
    let title = bounded(req_str(args, "title")?, MAX_TITLE, "title")?;
    let instructions = req_str(args, "instructions")?;
    if instructions.chars().count() < MIN_INSTRUCTIONS_CHARS {
        return Err(format!(
            "`instructions` 太短：至少 {MIN_INSTRUCTIONS_CHARS} 个字符，写清范围与完成标准"
        ));
    }
    let instructions = bounded(instructions, MAX_INSTRUCTIONS, "instructions")?;
    let context = opt_str(args, "context").unwrap_or("").to_string();
    if context.len() > MAX_CONTEXT {
        return Err(format!("`context` 超过 {MAX_CONTEXT} 字节"));
    }
    let files = opt_str_vec(args, "files");
    if files.len() > MAX_FILES {
        return Err(format!("`files` 最多 {MAX_FILES} 项"));
    }
    if let Some(f) = files.iter().find(|f| f.len() > MAX_FILE_LEN) {
        return Err(format!(
            "`files` 里的路径过长：{}…",
            f.chars().take(40).collect::<String>()
        ));
    }
    let stage = opt_u64(args, "stage", 1);
    if stage == 0 || stage > MAX_STAGE {
        return Err(format!("`stage` 取值 1..={MAX_STAGE}，收到 {stage}"));
    }
    let stage = stage as u32;
    if stage > 1 && run.pattern != PATTERN_PIPELINE {
        return Err(format!(
            "`stage` 仅 pipeline 模式可用；当前运行是 `{}`",
            run.pattern
        ));
    }
    if run.pattern == PATTERN_PIPELINE {
        let max_stage = run.briefs.iter().map(|b| b.stage).max().unwrap_or(0);
        if stage > max_stage + 1 {
            return Err(format!(
                "`stage` {stage} 越级：当前最新阶段是 {max_stage}，只能创建第 {} 阶段",
                max_stage + 1
            ));
        }
        if stage > 1 {
            let blocking: Vec<&str> = run
                .briefs
                .iter()
                .filter(|b| b.stage == stage - 1 && b.status == BRIEF_PENDING)
                .map(|b| b.id.as_str())
                .collect();
            if !blocking.is_empty() {
                return Err(format!(
                    "`stage` {stage} 的前一阶段尚有未提交的简报：{}；先收齐它们的报告",
                    blocking.join(", ")
                ));
            }
        }
    }
    let pending = run
        .briefs
        .iter()
        .filter(|b| b.status == BRIEF_PENDING)
        .count();
    if pending >= run.max_parallel {
        return Err(format!(
            "待完成的简报已达并发上限 {}；先提交报告或等待在跑的子代理",
            run.max_parallel
        ));
    }

    let id = format!("b-{:03}", run.briefs.len() + 1);
    let report_path = store
        .run_dir(run_id)?
        .join("reports")
        .join(format!("{id}.json"));
    let report_path = report_path.display().to_string();
    let prompt = roles::build_prompt(
        role,
        &roles::BriefSpec {
            pattern: &run.pattern,
            title: &title,
            instructions: &instructions,
            context: &context,
            files: &files,
            report_path: &report_path,
        },
    );
    run.briefs.push(Brief {
        id: id.clone(),
        role: role.name.to_string(),
        title,
        stage,
        instructions,
        context,
        files,
        prompt: prompt.clone(),
        report_path: report_path.clone(),
        created_at: now(),
        status: BRIEF_PENDING.to_string(),
    });
    run.updated_at = now();
    store.save(&run)?;
    Ok(json!({
        "brief_id": id,
        "role": role.name,
        "stage": stage,
        "report_path": report_path,
        "prompt": prompt,
        "pending": pending + 1,
        "max_parallel": run.max_parallel
    }))
}

/// 读取子代理写好的报告文件（体积有上限）。
fn read_report_file(raw: &str) -> Result<Value, String> {
    let path = resolve_path(raw, false)?;
    let meta = std::fs::metadata(&path)
        .map_err(|e| format!("无法访问报告文件 {}: {e}", path.display()))?;
    if meta.len() > MAX_REPORT_BYTES as u64 {
        return Err(format!("报告文件超过 {MAX_REPORT_BYTES} 字节"));
    }
    let bytes =
        std::fs::read(&path).map_err(|e| format!("无法读取报告文件 {}: {e}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| format!("报告文件 {} 不是合法 JSON: {e}", path.display()))
}

fn report_submit(store: &Store, args: &Value) -> Result<Value, String> {
    let run_id = req_str(args, "run_id")?;
    let mut run = store.load(run_id)?;
    let brief_id = opt_str(args, "brief_id");
    let override_id = opt_str(args, "report_id");
    let (report_id, role): (String, String) = match (brief_id, override_id) {
        (Some(b), _) => {
            let brief = run
                .briefs
                .iter()
                .find(|x| x.id == b)
                .ok_or_else(|| format!("运行 `{run_id}` 里没有简报 `{b}`"))?;
            (b.to_string(), brief.role.clone())
        }
        (None, Some(rid)) => {
            let meta = run
                .reports
                .iter()
                .find(|r| r.id == rid)
                .ok_or_else(|| format!("运行 `{run_id}` 里没有报告 `{rid}`"))?;
            (rid.to_string(), meta.role.clone())
        }
        (None, None) => {
            let role = req_str(args, "role")?;
            if roles::find(role).is_none() {
                return Err(format!(
                    "`role` 仅支持 {}，收到 `{role}`",
                    roles::role_list()
                ));
            }
            (next_adhoc_id(&run.reports), role.to_string())
        }
    };
    let report: Report = match (args.get("report"), opt_str(args, "path")) {
        (Some(v), _) => {
            if v.to_string().len() > MAX_REPORT_BYTES {
                return Err(format!("`report` 超过 {MAX_REPORT_BYTES} 字节"));
            }
            validate_report(v)?
        }
        (None, Some(p)) => validate_report(&read_report_file(p)?)?,
        (None, None) => {
            return Err(
                "缺少 `report` 或 `path`：请内联给出报告 JSON，或给出子代理写好的报告文件路径"
                    .into(),
            );
        }
    };
    let file = store.save_report(run_id, &report_id, &report)?;
    let stamp = now();
    if let Some(b) = brief_id
        && let Some(brief) = run.briefs.iter_mut().find(|x| x.id == b)
    {
        brief.status = BRIEF_SUBMITTED.to_string();
    }
    let meta = report_meta(&report_id, brief_id, &role, &report, &stamp);
    match run.reports.iter().position(|r| r.id == report_id) {
        Some(i) => run.reports[i] = meta,
        None => run.reports.push(meta),
    }
    run.updated_at = now();
    store.save(&run)?;
    Ok(json!({
        "report_id": report_id,
        "brief_id": brief_id,
        "role": role,
        "status": report.status,
        "findings": report.findings.len(),
        "claims": report.claims.len(),
        "severity": report.severity,
        "file": file
    }))
}

fn load_reports(store: &Store, run: &Run) -> Result<Vec<(ReportMeta, Report)>, String> {
    run.reports
        .iter()
        .map(|meta| Ok((meta.clone(), store.load_report(&run.id, &meta.id)?)))
        .collect()
}

fn merge_run(store: &Store, args: &Value, cfg: &SwarmConfig) -> Result<Value, String> {
    let run_id = req_str(args, "run_id")?;
    let mut run = store.load(run_id)?;
    let cap_kb = opt_u64(args, "digest_max_kb", cfg.digest_max_kb as u64).clamp(2, 64) as usize;
    if run.reports.is_empty() {
        return Err(format!(
            "运行 `{run_id}` 还没有任何报告；先用 swarm_report_submit 收齐报告再合并"
        ));
    }
    let loaded = load_reports(store, &run)?;
    let merged = merge::merge(&loaded);
    let incomplete: Vec<(&ReportMeta, &Report)> = loaded
        .iter()
        .filter(|(_, r)| r.status != "done")
        .map(|(m, r)| (m, r))
        .collect();
    let (digest, truncated) = merge::digest(run_id, &incomplete, &merged, cap_kb * 1024);
    let stamp = now();
    let incomplete_json: Vec<Value> = incomplete
        .iter()
        .map(|(m, _)| json!({ "report": m.id, "status": m.status, "title": m.title }))
        .collect();

    // 完整清单落盘；工具输出只展开前 LIST_CAP 条
    let mut saved = merge::to_json(&merged, usize::MAX)
        .as_object()
        .cloned()
        .unwrap_or_default();
    for (k, v) in [
        ("run_id", json!(run_id)),
        ("merged_at", json!(stamp)),
        ("incomplete", json!(incomplete_json)),
        ("digest", json!(digest)),
        ("digest_truncated", json!(truncated)),
    ] {
        saved.insert(k.to_string(), v);
    }
    let path = store.run_dir(run_id)?.join("merge.json");
    let bytes =
        serde_json::to_vec_pretty(&Value::Object(saved.clone())).map_err(|e| e.to_string())?;
    atomic_write_bytes(&path, &bytes).map_err(|e| format!("无法写入合并结果: {e}"))?;

    let conflicts = merged
        .consensus
        .iter()
        .chain(&merged.singles)
        .filter(|i| i.conflict)
        .count();
    run.merge = Some(json!({
        "at": stamp,
        "reports": merged.reports,
        "issues": merged.consensus.len() + merged.singles.len(),
        "consensus": merged.consensus.len(),
        "singles": merged.singles.len(),
        "conflicts": conflicts
    }));
    run.status = STATUS_MERGED.to_string();
    run.updated_at = now();
    store.save(&run)?;

    let mut out = merge::to_json(&merged, merge::LIST_CAP)
        .as_object()
        .cloned()
        .unwrap_or_default();
    for (k, v) in [
        ("run_id", json!(run_id)),
        ("incomplete", json!(incomplete_json)),
        ("digest", json!(digest)),
        ("digest_truncated", json!(truncated)),
        ("file", json!(path)),
    ] {
        out.insert(k.to_string(), v);
    }
    Ok(Value::Object(out))
}

fn verify_run(store: &Store, args: &Value, workspace: &Path) -> Result<Value, String> {
    let run_id = req_str(args, "run_id")?;
    let mut run = store.load(run_id)?;
    let mut per_report = Vec::new();
    let (mut claims, mut verified, mut unverified) = (0usize, 0usize, 0usize);
    for meta in &run.reports {
        let report = store.load_report(run_id, &meta.id)?;
        let checks = verify::verify_report(&report, workspace);
        let passed = checks.iter().filter(|c| c.reason.is_none()).count();
        per_report.push(json!({
            "report": meta.id,
            "claims": checks.len(),
            "verified": passed,
            "unverified": verify::ClaimCheck::unverified_value(&checks),
        }));
        claims += checks.len();
        verified += passed;
        unverified += checks.len() - passed;
    }
    let stamp = now();
    let summary = json!({
        "at": stamp,
        "claims": claims,
        "verified": verified,
        "unverified": unverified
    });
    let path = store.run_dir(run_id)?.join("verification.json");
    let mut saved = summary.as_object().cloned().unwrap_or_default();
    saved.insert("run_id".into(), json!(run_id));
    saved.insert("reports".into(), json!(per_report));
    let bytes = serde_json::to_vec_pretty(&Value::Object(saved)).map_err(|e| e.to_string())?;
    atomic_write_bytes(&path, &bytes).map_err(|e| format!("无法写入核验结果: {e}"))?;
    run.verification = Some(summary);
    run.updated_at = now();
    store.save(&run)?;
    Ok(json!({
        "run_id": run_id,
        "reports": per_report,
        "claims": claims,
        "verified": verified,
        "unverified": unverified,
        "file": path
    }))
}

fn status(store: &Store, args: &Value) -> Result<Value, String> {
    let run_id = req_str(args, "run_id")?;
    let run = store.load(run_id)?;
    Ok(run_status(store, &run))
}

/// 运行全景：简报、报告、发现分布、合并与核验结论。
fn run_status(store: &Store, run: &Run) -> Value {
    let pending = run
        .briefs
        .iter()
        .filter(|b| b.status == BRIEF_PENDING)
        .count();
    let mut by_status: BTreeMap<String, usize> = BTreeMap::new();
    let mut findings: BTreeMap<String, usize> = BTreeMap::new();
    let mut items = Vec::new();
    for meta in &run.reports {
        *by_status.entry(meta.status.clone()).or_insert(0) += 1;
        let (severity, claims) = match store.load_report(&run.id, &meta.id) {
            Ok(report) => {
                for (k, n) in &report.severity {
                    *findings.entry(k.clone()).or_insert(0) += n;
                }
                (json!(report.severity), report.claims.len())
            }
            Err(_) => (Value::Null, meta.claims),
        };
        items.push(json!({
            "report": meta.id,
            "brief_id": meta.brief_id,
            "role": meta.role,
            "status": meta.status,
            "findings": meta.findings,
            "claims": claims,
            "severity": severity,
            "submitted_at": meta.submitted_at
        }));
    }
    json!({
        "run_id": run.id,
        "title": run.title,
        "pattern": run.pattern,
        "status": run.status,
        "max_parallel": run.max_parallel,
        "created_at": run.created_at,
        "updated_at": run.updated_at,
        "dir": store.run_dir(&run.id).map(|p| p.display().to_string()).unwrap_or_default(),
        "briefs": {
            "total": run.briefs.len(),
            "pending": pending,
            "submitted": run.briefs.len() - pending,
            "items": run.briefs.iter().map(|b| json!({
                "id": b.id, "role": b.role, "title": b.title, "stage": b.stage,
                "status": b.status, "report_path": b.report_path
            })).collect::<Vec<_>>()
        },
        "reports": { "total": run.reports.len(), "by_status": by_status, "items": items },
        "findings": findings,
        "merge": run.merge,
        "verification": run.verification
    })
}

fn list(store: &Store) -> Value {
    let runs = store.list();
    json!({
        "total": runs.len(),
        "runs": runs
            .iter()
            .map(|r| json!({
                "run_id": r.id,
                "title": r.title,
                "pattern": r.pattern,
                "status": r.status,
                "briefs": r.briefs.len(),
                "reports": r.reports.len(),
                "created_at": r.created_at,
                "updated_at": r.updated_at
            }))
            .collect::<Vec<_>>()
    })
}
