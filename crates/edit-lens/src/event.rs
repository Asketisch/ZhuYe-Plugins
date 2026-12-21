//! PostToolUse 钩子求值与共享的检查路径。
//!
//! 钩子永远只输出 `allow` 或 `inject`：诊断是给模型的提示，从不阻断或改写宿主的写操作。

use std::path::{Path, PathBuf};
use std::time::Duration;

use globset::{GlobBuilder, GlobSetBuilder};
use serde_json::{Value, json};

use crate::builtin::Diagnostic;
use crate::config::LensConfig;
use crate::external::{ToolEnv, relative_key, run_external};
use crate::state;

/// 触发检查的写工具。
pub const EDIT_TOOLS: [&str; 3] = ["write", "edit", "notebook_edit"];
/// 超过该体积不做检查（生成物、数据文件）。
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// 单行超过该长度视为生成物。
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// 判定二进制文件时检查的头部长度。
const SNIFF_BYTES: usize = 8 * 1024;

/// 一致命中的锁文件名（全小写，与文件名的小写形式比较）。
const LOCK_FILES: [&str; 12] = [
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "npm-shrinkwrap.json",
    "bun.lock",
    "bun.lockb",
    "cargo.lock",
    "go.sum",
    "poetry.lock",
    "uv.lock",
    "composer.lock",
    "gemfile.lock",
];
/// 一致跳过的生成物扩展名。
const GENERATED_EXT: [&str; 14] = [
    "lock", "min.js", "min.css", "map", "png", "jpg", "jpeg", "gif", "webp", "ico", "woff",
    "woff2", "ttf", "pdf",
];

/// 一次检查的完整结果。
#[derive(Debug, Default)]
pub struct CheckOutcome {
    /// 不适合检查时的原因；为 `None` 表示已检查。
    pub skipped: Option<String>,
    /// 工作区相对键（正斜杠）。
    pub relative: String,
    pub diagnostics: Vec<Diagnostic>,
    /// 相对基线的新诊断。
    pub fresh: Vec<Diagnostic>,
    /// 实际写回了文件的格式化器。
    pub fixed: Vec<String>,
    pub ran: Vec<String>,
    pub skipped_tools: Vec<String>,
}

/// 命中锁文件名单。
fn is_lock_file(name: &str) -> bool {
    LOCK_FILES.contains(&name.to_ascii_lowercase().as_str())
}

/// 命中压缩生成物的扩展名（含 `app.min.js` 这类多段扩展名）。
fn is_generated(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    GENERATED_EXT
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

/// 把逗号分隔的 glob 编译成匹配器；没有合法模式时返回 `None`。
fn ignore_matcher(globs: &str) -> Option<globset::GlobSet> {
    let mut builder = GlobSetBuilder::new();
    let mut any = false;
    for raw in globs.split(',') {
        let pattern = raw.trim();
        if pattern.is_empty() {
            continue;
        }
        match GlobBuilder::new(pattern).literal_separator(true).build() {
            Ok(glob) => {
                builder.add(glob);
                any = true;
            }
            Err(_) => continue,
        }
    }
    if !any {
        return None;
    }
    builder.build().ok()
}

/// 检查单个文件：内置检查 + 项目已装的外部工具，并按基线算出新诊断。
pub fn check_file(
    file: &Path,
    cfg: &LensConfig,
    workspace: &Path,
    fix: bool,
) -> Result<CheckOutcome, String> {
    check_file_with_env(file, cfg, workspace, fix, &[])
}

/// 同 [`check_file`]，可向外部工具注入额外环境变量（测试替身用）。
pub fn check_file_with_env(
    file: &Path,
    cfg: &LensConfig,
    workspace: &Path,
    fix: bool,
    extra_env: &[(String, String)],
) -> Result<CheckOutcome, String> {
    let skipped = |reason: &str| {
        Ok(CheckOutcome {
            skipped: Some(reason.to_string()),
            ..CheckOutcome::default()
        })
    };
    let meta = match std::fs::metadata(file) {
        Ok(m) => m,
        Err(_) => return skipped("文件不存在或不可访问"),
    };
    if !meta.is_file() {
        return skipped("不是普通文件");
    }
    if meta.len() > MAX_FILE_BYTES {
        return skipped("文件超过 2 MiB");
    }
    let Some(relative) = relative_key(workspace, file) else {
        return skipped("文件在工作区之外");
    };
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_lock_file(&name) {
        return skipped("锁文件");
    }
    if is_generated(&name) {
        return skipped("压缩生成物");
    }
    if let Some(set) = ignore_matcher(&cfg.ignore_globs)
        && set.is_match(&relative)
    {
        return skipped("被 ignore_globs 忽略");
    }
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(_) => return skipped("文件不可读"),
    };
    if bytes[..SNIFF_BYTES.min(bytes.len())].contains(&0) {
        return skipped("二进制文件");
    }
    if bytes
        .split(|b| *b == b'\n')
        .any(|line| line.len() > MAX_LINE_BYTES)
    {
        return skipped("单行超过 1 MiB（生成物）");
    }

    let text = String::from_utf8_lossy(&bytes);
    let env = ToolEnv::for_workspace(workspace, cfg);
    let external = run_external(
        file,
        &env,
        Duration::from_secs(cfg.timeout_secs),
        extra_env,
        fix,
    )?;
    // 格式化器写回后，内置检查要按新内容重算
    let reread;
    let text = if external.fixed.is_empty() {
        text
    } else {
        reread = std::fs::read(file).unwrap_or_default();
        String::from_utf8_lossy(&reread)
    };
    let mut diagnostics = crate::builtin::builtin_checks(&name, &text);
    diagnostics.extend(external.diagnostics);
    diagnostics.sort_by_key(Diagnostic::sort_key);

    // 基线随当前状态收敛：仍在的问题留在基线，修掉的移出，于是再次出现时会重新报告
    let mut baseline = state::load_baseline(workspace);
    let known = baseline.remove(&relative).unwrap_or_default();
    let fresh: Vec<Diagnostic> = diagnostics
        .iter()
        .filter(|d| !known.contains(&d.fingerprint()))
        .cloned()
        .collect();
    let current: Vec<String> = diagnostics.iter().map(Diagnostic::fingerprint).collect();
    // 没有变化就不写盘：干净的文件不会凭空创建状态目录
    if current != known {
        if current.is_empty() {
            baseline.remove(&relative);
        } else {
            baseline.insert(relative.clone(), current);
        }
        let _ = state::save_baseline(workspace, &baseline);
    }

    Ok(CheckOutcome {
        skipped: None,
        relative,
        diagnostics,
        fresh,
        fixed: external.fixed,
        ran: external.ran,
        skipped_tools: external.skipped,
    })
}

/// 钩子注入的正文：文件、新诊断（截断）、自动格式化说明。
pub fn render(outcome: &CheckOutcome, max: usize) -> String {
    let mut out = format!(
        "[edit-lens] {} — {} 条新诊断",
        outcome.relative,
        outcome.fresh.len()
    );
    for d in outcome.fresh.iter().take(max) {
        let position = if d.line == 0 {
            String::new()
        } else if d.column > 1 {
            format!(" L{}:C{}", d.line, d.column)
        } else {
            format!(" L{}", d.line)
        };
        out.push_str(&format!(
            "\n- {}{}  {}  {}",
            d.severity, position, d.code, d.message
        ));
    }
    if outcome.fresh.len() > max {
        out.push_str(&format!(
            "\n（另有 {} 条，调用 lens_check 查看全部）",
            outcome.fresh.len() - max
        ));
    }
    if !outcome.fixed.is_empty() {
        out.push_str(&format!("\n已自动格式化：{}", outcome.fixed.join("、")));
    }
    out
}

/// 钩子路径下外部工具预算的上限（秒）。`hooks.json` 给钩子 10 秒，而宿主对超时的命令型钩子
/// fail-closed：配置里的 `timeout_secs` 再大，钩子也只用到这么多；`lens_check` 工具不受此限。
pub const HOOK_BUDGET_CAP_SECS: u64 = 8;

/// 钩子实际使用的共享时间预算。
pub fn hook_budget_secs(cfg: &LensConfig) -> u64 {
    cfg.timeout_secs.min(HOOK_BUDGET_CAP_SECS)
}

/// 钩子进程使用的入口：诊断逻辑 panic 时也输出 `allow`（宿主对非零退出的钩子 fail-closed）。
pub fn run_lens_hook(raw: &str, cfg: &LensConfig) -> Value {
    zhuye_plugin_mcp::run_fail_open(|| evaluate_post_tool_hook(raw, cfg))
}

/// 钩子二进制入口。工作区只取自事件的 `ctx.workspace`：缺失时不做任何检查，也不去猜。
pub fn evaluate_post_tool_hook(raw: &str, cfg: &LensConfig) -> Value {
    evaluate_post_tool_hook_with_env(raw, cfg, &[])
}

/// 同 [`evaluate_post_tool_hook`]，可向外部工具注入额外环境变量（测试替身用）。
pub fn evaluate_post_tool_hook_with_env(
    raw: &str,
    cfg: &LensConfig,
    extra_env: &[(String, String)],
) -> Value {
    let allow = || json!({ "decision": "allow" });
    if cfg.mode == "off" {
        return allow();
    }
    // 钩子不能比宿主给它的超时活得更久
    let cfg = &LensConfig {
        timeout_secs: hook_budget_secs(cfg),
        ..cfg.clone()
    };
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return allow();
    };
    let tool = ev
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !EDIT_TOOLS.contains(&tool.as_str()) {
        return allow();
    }
    if ev.get("is_error").and_then(Value::as_bool) == Some(true) {
        return allow();
    }
    let raw_path = ev
        .pointer("/args/path")
        .or_else(|| ev.pointer("/args/file_path"))
        .or_else(|| ev.pointer("/args/notebook_path"))
        .or_else(|| ev.pointer("/arguments/path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(raw_path) = raw_path else {
        return allow();
    };
    let Some(ws) = ev
        .pointer("/ctx/workspace")
        .or_else(|| ev.get("workspace"))
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return allow();
    };
    let file = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        ws.join(raw_path)
    };
    let Ok(outcome) = check_file_with_env(&file, cfg, &ws, cfg.auto_fix, extra_env) else {
        return allow();
    };
    if outcome.skipped.is_some() || (outcome.fresh.is_empty() && outcome.fixed.is_empty()) {
        return allow();
    }
    let _ = state::append_history(
        &ws,
        &state::history_entry(
            &outcome.relative,
            "post_tool_use",
            &tool,
            outcome.diagnostics.len(),
            outcome.fresh.len(),
            &outcome.fixed,
        ),
    );
    json!({ "decision": "inject", "content": render(&outcome, cfg.max_diagnostics) })
}
