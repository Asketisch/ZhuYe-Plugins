//! `zhuye_dev_flow` —— 对标 grill-me / grill-with-docs / handoff 的开发流程插件。
//!
//! 两段模型自己容易做不好的流程：动手之前把需求问透（访谈台账 + 就绪闸门），以及上下文用完之前
//! 把状态交出去（带证据的进度记录 + 交接文档）。规则都是确定性的，不调用模型。

pub mod config;
pub mod kind;
pub mod render;
pub mod store;
pub mod vague;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    mutating_tool, opt_bool, opt_str, readonly_tool, req_str, tool_json_result,
};

pub use crate::kind::{Dimension, KINDS, dimensions};
pub use crate::vague::is_vague;

use crate::config::FlowConfig;
use crate::store::{Evidence, Note, Question, Source, Topic};

/// 进度记录的种类。`done` 必须带证据；做了但没验证的记 `progress`。
pub const NOTE_KINDS: &[&str] = &["context", "progress", "done", "blocked", "decision", "next"];
const MAX_TEXT_CHARS: usize = 2000;
const MAX_QUOTE_CHARS: usize = 200;
/// 引用来源时逐行读取的文件上限，避免把几百 MB 的日志整个读进来。
const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
const EVIDENCE_SHAPE: &str = "`evidence` 必须是数组，每一项要么是 {\"path\", \"line\"}（代码位置），要么是 {\"command\", \"exit_code\"}（跑过的命令）";

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    let topic = json!({ "type": "string", "description": "主题 id（flow_start 返回或自动编号）" });
    json!({
        "tools": [
            mutating_tool(
                "flow_start",
                "开一个主题：说明任务类型、标题与目标，拿到这类任务必须问到的维度清单和每个维度的第一个问题。",
                json!({
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": KINDS, "description": "任务类型，决定访谈维度" },
                        "title": { "type": "string", "description": "一句话标题" },
                        "goal": { "type": "string", "description": "要做成什么；含糊的目标会被拒绝" },
                        "id": { "type": "string", "description": "主题 id（小写字母、数字、-、_）；不给则自动编号" }
                    },
                    "required": ["kind", "title", "goal"]
                }),
                false
            ),
            mutating_tool(
                "flow_record",
                "把一个问答记进台账：问过但还没答的记成 open，之后可以凭 question_id 补答；含糊的回答会被拒绝；也可以带着默认假设推迟。",
                json!({
                    "type": "object",
                    "properties": {
                        "topic": topic,
                        "dimension": { "type": "string", "description": "新问题属于哪个维度（flow_start 列出的 id）" },
                        "question": { "type": "string", "description": "问用户的原话" },
                        "question_id": { "type": "string", "description": "给已有问题补回答时用，代替 question + dimension" },
                        "answer": { "type": "string", "description": "用户的回答；与 assumption 互斥" },
                        "blocking": { "type": "boolean", "default": true, "description": "没回答时是否挡住就绪" },
                        "assumption": { "type": "string", "description": "推迟这个问题时先按什么假设做" },
                        "reason": { "type": "string", "description": "推迟的原因" },
                        "sources": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "回答依据的文档位置，写成 `路径:行号`；会把那一行原文记进台账"
                        }
                    },
                    "required": ["topic"]
                }),
                false
            ),
            readonly_tool(
                "flow_status",
                "查看访谈状态：哪些维度还没碰、还有几个阻塞性问题没答、推迟过的假设；不给 topic 时列出全部主题。",
                json!({
                    "type": "object",
                    "properties": { "topic": topic }
                })
            ),
            readonly_tool(
                "flow_brief",
                "从台账生成需求简报（目标、带来源的决定、假设、未闭合的问题、覆盖情况）；默认只在访谈就绪后生成。",
                json!({
                    "type": "object",
                    "properties": {
                        "topic": topic,
                        "require_ready": { "type": "boolean", "default": true, "description": "为 false 时未就绪也出草稿" }
                    },
                    "required": ["topic"]
                })
            ),
            mutating_tool(
                "flow_note",
                "记一条进度：context / progress / done / blocked / decision / next。done 必须带通过了的证据（命令退出码 0 或真实存在的代码位置）。",
                json!({
                    "type": "object",
                    "properties": {
                        "topic": topic,
                        "kind": { "type": "string", "enum": NOTE_KINDS },
                        "text": { "type": "string", "description": "这条记录的内容" },
                        "evidence": {
                            "type": "array",
                            "items": { "type": "object" },
                            "description": "证据：{path, line} 或 {command, exit_code}"
                        }
                    },
                    "required": ["topic", "kind", "text"]
                }),
                false
            ),
            readonly_tool(
                "flow_handoff",
                "从台账生成交接文档：目标、有证据的完成项、进行中、受阻、决定与假设、下一步、未闭合的问题，并指出交接本身缺了什么。",
                json!({
                    "type": "object",
                    "properties": { "topic": topic },
                    "required": ["topic"]
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用（以当前工作目录为工作区根）。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &FlowConfig) -> Value {
    dispatch_tool_at(
        name,
        args,
        cfg,
        &std::env::current_dir().unwrap_or_else(|_| ".".into()),
    )
}

/// 分发 MCP 工具调用（显式工作区根，便于测试）。
pub fn dispatch_tool_at(name: &str, args: &Value, cfg: &FlowConfig, workspace: &Path) -> Value {
    let res: Result<Value, String> = match name {
        "flow_start" => start(workspace, cfg, args),
        "flow_record" => record(workspace, cfg, args),
        "flow_status" => status(workspace, args),
        "flow_brief" => brief(workspace, args),
        "flow_note" => note(workspace, cfg, args),
        "flow_handoff" => handoff(workspace, args),
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}

fn start(workspace: &Path, cfg: &FlowConfig, args: &Value) -> Result<Value, String> {
    let kind = req_str(args, "kind")?;
    dimensions(kind)
        .ok_or_else(|| format!("未知的 kind `{kind}`（可用 {}）", KINDS.join(" / ")))?;
    let title = req_str(args, "title")?;
    let goal = req_str(args, "goal")?;
    if is_vague(goal, cfg.min_answer_chars as usize) {
        return Err("目标太含糊：说清楚要给谁做成什么样，别把决定留到写代码的时候".to_string());
    }
    let id = match opt_str(args, "id") {
        Some(raw) => store::validate_id(raw)?.to_string(),
        None => store::next_id(workspace),
    };
    if store::exists(workspace, &id) {
        return Err(format!(
            "主题 `{id}` 已存在；换一个 id，或者用 flow_record / flow_status 接着它继续"
        ));
    }
    let mut topic = Topic {
        id,
        title: title.to_string(),
        kind: kind.to_string(),
        goal: goal.to_string(),
        created_at: now_secs(),
        updated_at: 0,
        questions: Vec::new(),
        notes: Vec::new(),
    };
    store::save(workspace, &mut topic)?;
    Ok(render::status_view(&topic))
}

fn record(workspace: &Path, cfg: &FlowConfig, args: &Value) -> Result<Value, String> {
    let mut topic = store::load(workspace, req_str(args, "topic")?)?;
    let blocking = args.get("blocking").and_then(Value::as_bool);
    let question_id = opt_str(args, "question_id");
    let new_question = opt_str(args, "question");
    let dimension = opt_str(args, "dimension");
    if question_id.is_none() && (new_question.is_none() || dimension.is_none()) {
        return Err(
            "要么用 `question` + `dimension` 记一个新问题，要么用 `question_id` 给已有问题补回答"
                .to_string(),
        );
    }
    // 先在内存里改完再落盘：任何一步校验失败都不会留下半条记录
    let position = match question_id {
        Some(existing) => topic
            .questions
            .iter()
            .position(|question| question.id == existing)
            .ok_or_else(|| format!("问题不存在: {existing}"))?,
        None => {
            let known = dimensions(&topic.kind).unwrap_or_default();
            let known_ids: Vec<&str> = known.iter().map(|item| item.id).collect();
            let dimension_id = dimension.unwrap_or_default();
            known
                .iter()
                .find(|item| item.id == dimension_id)
                .ok_or_else(|| {
                    format!(
                        "未知的维度 `{dimension_id}`（{} 的维度有：{}）",
                        topic.kind,
                        known_ids.join("、")
                    )
                })?;
            topic.questions.push(Question {
                id: topic.next_question_id(),
                dimension: dimension_id.to_string(),
                question: new_question.unwrap_or_default().to_string(),
                status: "open".to_string(),
                blocking: blocking.unwrap_or(true),
                answer: None,
                vague: false,
                sources: Vec::new(),
                assumption: None,
                reason: None,
                history: Vec::new(),
                at: now_secs(),
            });
            topic.questions.len() - 1
        }
    };

    {
        let question = &mut topic.questions[position];
        if let Some(blocking) = blocking {
            question.blocking = blocking;
        }
        let answer = opt_str(args, "answer");
        let assumption = opt_str(args, "assumption");
        let reason = opt_str(args, "reason");
        if answer.is_some() && assumption.is_some() {
            return Err(
                "回答与 assumption（推迟）互斥：要么现在回答，要么带着默认假设推迟".to_string(),
            );
        }
        // `reason` 只在推迟时才有意义：给了原因却没给假设，等于什么都没定下来
        if (reason.is_some() || assumption.is_some()) && assumption.is_none() {
            return Err(
                "推迟问题必须同时给出 `assumption`（先按什么假设做）与 `reason`（为什么现在不问）"
                    .to_string(),
            );
        }
        if let Some(assumption) = assumption {
            let Some(reason) = reason else {
                return Err("推迟问题必须同时给出 `assumption`（先按什么假设做）与 `reason`（为什么现在不问）".to_string());
            };
            question.history.extend(question.answer.take());
            question.answer = None;
            question.status = "deferred".to_string();
            question.assumption = Some(assumption.to_string());
            question.reason = Some(reason.to_string());
        } else if let Some(answer) = answer {
            let vague = is_vague(answer, cfg.min_answer_chars as usize);
            if vague && !cfg.allow_vague {
                return Err(format!(
                    "回答太含糊，先别记：去掉含糊词与标点之后几乎没有实质内容（至少 {} 个有效字符）。回去把这一点问清楚，或者用 assumption + reason 明确推迟",
                    cfg.min_answer_chars
                ));
            }
            if let Some(previous) = question.answer.take() {
                question.history.push(previous);
            }
            question.answer = Some(answer.to_string());
            question.status = "answered".to_string();
            question.vague = vague;
            question.assumption = None;
            question.reason = None;
        } else if question_id.is_some() && blocking.is_none() {
            return Err(
                "既没有 `answer` 也没有 `assumption`：这条记录不会改变任何东西".to_string(),
            );
        }
        if let Some(raw_sources) = args.get("sources") {
            let items = raw_sources
                .as_array()
                .ok_or_else(|| "`sources` 必须是字符串数组，每一项写成 `路径:行号`".to_string())?;
            question.sources = items
                .iter()
                .map(|item| resolve_source(workspace, item))
                .collect::<Result<Vec<Source>, String>>()?;
        }
    }

    store::save(workspace, &mut topic)?;
    let mut out = render::status_view(&topic);
    out["question"] = render::question_view(&topic.questions[position]);
    Ok(out)
}

fn status(workspace: &Path, args: &Value) -> Result<Value, String> {
    match opt_str(args, "topic") {
        Some(id) => Ok(render::status_view(&store::load(
            workspace,
            store::validate_id(id)?,
        )?)),
        None => {
            let topics: Vec<Value> = store::list(workspace)
                .iter()
                .map(|topic| {
                    json!({
                        "id": topic.id,
                        "title": topic.title,
                        "kind": topic.kind,
                        "ready": render::readiness(topic).ready,
                        "open_blocking": topic.open_blocking(),
                        "questions": topic.questions.len(),
                        "notes": topic.notes.len(),
                        "updated_at": topic.updated_at,
                    })
                })
                .collect();
            Ok(json!({ "topics": topics }))
        }
    }
}

fn brief(workspace: &Path, args: &Value) -> Result<Value, String> {
    let topic = store::load(workspace, store::validate_id(req_str(args, "topic")?)?)?;
    let readiness = render::readiness(&topic);
    if opt_bool(args, "require_ready", true) && !readiness.ready {
        return Err(format!(
            "访谈还没结束：{}。确要草稿请传 require_ready=false",
            readiness.blockers.join("；")
        ));
    }
    Ok(json!({
        "ready": readiness.ready,
        "open_questions": topic.open_questions(),
        "markdown": render::brief_markdown(&topic),
    }))
}

fn note(workspace: &Path, cfg: &FlowConfig, args: &Value) -> Result<Value, String> {
    let mut topic = store::load(workspace, req_str(args, "topic")?)?;
    let kind = req_str(args, "kind")?;
    if !NOTE_KINDS.contains(&kind) {
        return Err(format!(
            "未知的 kind `{kind}`（可用 {}）",
            NOTE_KINDS.join(" / ")
        ));
    }
    let text = req_str(args, "text")?;
    if topic.notes.len() >= cfg.max_notes as usize {
        return Err(format!(
            "这个主题的记录已达 max_notes（{}）条上限；交接之后用新的主题继续",
            cfg.max_notes
        ));
    }
    let evidence = parse_evidence(args.get("evidence"))?;
    if kind == "done" {
        // 完成必须有能复核的证据：模型凭记忆写的「已完成」经常是「写完了但没跑过」
        if evidence.is_empty() {
            return Err(
                "done 必须带证据：每条完成声明都要能指回一条通过的命令或一段代码位置；做了但还没验证的请记成 progress"
                    .to_string(),
            );
        }
        for item in &evidence {
            if let (Some(command), Some(code)) = (&item.command, &item.exit_code)
                && *code != 0
            {
                return Err(format!(
                    "命令 `{command}` 的退出码是 {code}，不能算完成；没过的先记成 blocked 或 progress"
                ));
            }
        }
    }
    // 代码位置必须真实存在：接手的人要能直接打开
    for item in &evidence {
        if let Some(raw) = &item.path {
            let path = resolve_in(&canonical_root(workspace), raw)?;
            if !path.is_file() {
                return Err(format!("证据指向的文件不存在：{raw}"));
            }
            if let Some(line) = item.line {
                let total = line_count(&path)?;
                if line == 0 || line > total {
                    return Err(format!("证据 {raw} 只有 {total} 行，没有第 {line} 行"));
                }
            }
        }
    }

    let entry = Note {
        id: topic.next_note_id(),
        kind: kind.to_string(),
        text: clip(text, MAX_TEXT_CHARS),
        evidence,
        at: now_secs(),
    };
    topic.notes.push(entry);
    store::save(workspace, &mut topic)?;
    let last = topic.notes.last();
    Ok(json!({
        "note": {
            "id": last.map(|entry| entry.id.as_str()),
            "kind": last.map(|entry| entry.kind.as_str()),
            "chars": last.map_or(0, |entry| entry.text.chars().count()),
        },
        "notes": topic.notes.len(),
    }))
}

fn handoff(workspace: &Path, args: &Value) -> Result<Value, String> {
    let topic = store::load(workspace, store::validate_id(req_str(args, "topic")?)?)?;
    let (markdown, issues) = render::handoff(&topic);
    Ok(json!({
        "complete": issues.is_empty(),
        "issues": issues,
        "open_questions": topic.open_questions(),
        "markdown": markdown,
    }))
}

/// `evidence` 的每一项要么是 `{path, line?}`，要么是 `{command, exit_code}`。
fn parse_evidence(value: Option<&Value>) -> Result<Vec<Evidence>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let items = value.as_array().ok_or_else(|| EVIDENCE_SHAPE.to_string())?;
    items
        .iter()
        .map(|item| {
            let object = item.as_object().ok_or_else(|| EVIDENCE_SHAPE.to_string())?;
            let text = |key: &str| {
                object
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
            };
            let (command, path) = (text("command"), text("path"));
            let number = |key: &str| object.get(key).and_then(Value::as_i64);
            let evidence = Evidence {
                command: command.clone(),
                exit_code: number("exit_code"),
                path: path.clone(),
                line: number("line")
                    .filter(|line| *line >= 0)
                    .map(|line| line as usize),
            };
            let well_formed = match (&command, &path) {
                (Some(_), None) => evidence.exit_code.is_some() && evidence.line.is_none(),
                (None, Some(_)) => evidence.exit_code.is_none(),
                _ => false,
            };
            if well_formed {
                Ok(evidence)
            } else {
                Err(EVIDENCE_SHAPE.to_string())
            }
        })
        .collect()
}

/// `路径:行号` → 来源（记下那一行的原文）。文件必须在工作区内、真实存在、且真有这一行。
fn resolve_source(workspace: &Path, item: &Value) -> Result<Source, String> {
    let spec = item
        .as_str()
        .map(str::trim)
        .filter(|spec| !spec.is_empty())
        .ok_or_else(|| {
            format!("`sources` 的每一项都要是 `路径:行号` 这样的字符串，收到的是 {item}")
        })?;
    // 按最后一个冒号切：Windows 的盘符冒号在前面，不会被误切
    let (raw_path, line) = match spec.rfind(':') {
        Some(at) if spec[at + 1..].bytes().all(|byte| byte.is_ascii_digit()) => {
            (&spec[..at], spec[at + 1..].parse::<usize>().unwrap_or(0))
        }
        _ => (spec, 1),
    };
    if line == 0 {
        return Err(format!("来源 {spec} 的行号要从 1 开始"));
    }
    let path = resolve_in(&canonical_root(workspace), raw_path)?;
    let size = std::fs::metadata(&path)
        .map_err(|_| format!("来源 {spec} 读不出来（不存在，或者不是普通文件）"))?
        .len();
    if size > MAX_SOURCE_BYTES {
        return Err(format!("来源 {spec} 超过 16 MiB，不适合逐行引用"));
    }
    let text =
        std::fs::read_to_string(&path).map_err(|_| format!("来源 {spec} 不是 UTF-8 文本"))?;
    let quote = text
        .lines()
        .nth(line - 1)
        .map(|line| clip(line.trim(), MAX_QUOTE_CHARS))
        .ok_or_else(|| format!("来源 {spec}：这个文件只有 {} 行", text.lines().count()))?;
    Ok(Source {
        path: rel_path(workspace, &path),
        line,
        quote,
    })
}

/// 规范化后的工作区根；拿不到时原样返回。
fn canonical_root(workspace: &Path) -> PathBuf {
    workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf())
}

/// 把用户给的路径解析成工作区内的绝对路径。目标还不存在时取最近一级存在的祖先做规范化，
/// 再把剩下的部分接回去比较。
fn resolve_in(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let absolute = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.join(raw)
    };
    let mut ancestor = absolute.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !ancestor.exists() {
        match (ancestor.parent(), ancestor.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                ancestor = parent;
            }
            _ => break,
        }
    }
    let mut normalized = ancestor
        .canonicalize()
        .map_err(|e| format!("无法规范化路径 {}: {e}", absolute.display()))?;
    for part in tail.into_iter().rev() {
        if part == ".." {
            normalized.pop();
        } else if part != "." {
            normalized.push(part);
        }
    }
    if !normalized.starts_with(root) {
        return Err(format!(
            "安全限制：路径 {raw} 超出当前工作区 {}",
            root.display()
        ));
    }
    Ok(absolute)
}

/// 相对工作区的路径，统一用 `/` 分隔；实在相对不了就原样返回。
fn rel_path(base: &Path, path: &Path) -> String {
    let slash = |path: &Path| path.to_string_lossy().replace('\\', "/");
    if let Ok(relative) = path.strip_prefix(base) {
        return slash(relative);
    }
    if let (Ok(base), Ok(path)) = (base.canonicalize(), path.canonicalize())
        && let Ok(relative) = path.strip_prefix(&base)
    {
        return slash(relative);
    }
    slash(path)
}

fn line_count(path: &Path) -> Result<usize, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
    Ok(text.lines().count())
}

fn clip(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
