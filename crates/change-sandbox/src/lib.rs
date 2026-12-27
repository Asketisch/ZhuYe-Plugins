//! `change-sandbox`：变更沙箱。写 / 删之前先留影，会话里的每次改动进入一条时间线，
//! 不依赖 git 也能 diff / undo / 导出补丁；需要时再在 git 里只提交这个变更集。
//!
//! 钩子永远放行：影子只用于事后恢复，从不阻断宿主的写操作。

pub mod config;
pub mod diff;
pub mod store;

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use globset::GlobSet;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    atomic_write_bytes, mutating_tool, opt_bool, opt_str, opt_str_vec, opt_u64, readonly_tool,
    req_str, run_fail_open, tool_json_result,
};

use crate::config::ShadowConfig;
use crate::store::{
    ABANDONED, ACTIVE, COMMITTED, ChangeSet, Entry, Event, MAX_DIR_FILES, Store, normalize_lexical,
    relative_key,
};

/// 触发留影的写工具。
pub const TRACKED_TOOLS: [&str; 4] = ["write", "edit", "notebook_edit", "delete"];
/// 内联在工具响应里的补丁上限。单次工具输出有 128 KiB 硬上限，超出会被运行时截成非法 JSON，
/// 所以这里的上限必须留出余量；更大的补丁用 `output_path` 写到文件。
const MAX_PATCH_BYTES: usize = 96 * 1024;
/// 列表类响应按紧凑 JSON 计的预算（运行时会再美化输出，体积还会涨）。
const MAX_LIST_BYTES: usize = 72 * 1024;
/// 列表类响应里每类清单最多列出的条数，超出只报数量。
const MAX_LIST_ITEMS: usize = 200;
/// `shadow_diff` 每行最多展示的字符数与总字节预算。
const MAX_DIFF_LINE_CHARS: usize = 500;
const MAX_DIFF_BYTES: usize = 96 * 1024;
/// 一次删除目录时最多登记的文件数；超出 `MAX_DIR_FILES` 的只记事件。
const MAX_DIR_LIST: usize = 5_000;
/// 单次钩子调用读取留影的总量上限，保证钩子在 5 秒超时内返回；超出部分只记事件。
const MAX_CALL_BYTES: u64 = 64 * 1024 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(30);
/// git 输出的保留上限；`git show` 取文件内容时放宽到 64 MiB。
const GIT_OUTPUT_CAP: usize = 256 * 1024;
const GIT_BLOB_CAP: usize = 64 * 1024 * 1024;
const EXPORT_CONTEXT: usize = 3;
/// 钩子自设的留影时间预算。宿主对命令型钩子 fail-closed：超过 `hooks.json` 的 timeout 会被判成
/// `Deny`，而这个钩子承诺从不阻断写操作，所以必须在宿主动手之前主动收尾，剩下的文件只记事件。
pub const HOOK_BUDGET: Duration = Duration::from_secs(3);

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    let cs =
        json!({ "type": "string", "description": "变更集 id（如 c-001）；留空取最近活跃的变更集" });
    let rel = json!({ "type": "string", "description": "相对工作区的文件路径" });
    json!({
        "tools": [
            readonly_tool(
                "shadow_status",
                "查看变更沙箱状态：当前变更集、改动文件分类计数、编辑次数、占用空间与 git 仓库信息。",
                json!({ "type": "object", "properties": { "change_set": cs } })
            ),
            readonly_tool(
                "shadow_list",
                "列出变更集里被改动的文件：created / modified / deleted、编辑次数、首末时间、能否还原。按路径分页，`next_offset` 非空时继续翻页。",
                json!({
                    "type": "object",
                    "properties": {
                        "change_set": cs,
                        "kind": { "type": "string", "enum": ["modified", "created", "deleted"] },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 2000, "default": 500 },
                        "offset": { "type": "integer", "minimum": 0, "default": 0 }
                    }
                })
            ),
            readonly_tool(
                "shadow_diff",
                "查看某个文件相对影子原文的行级 unified diff；新建文件以空为原文，已删除文件以空为现状。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": rel,
                        "change_set": cs,
                        "context": { "type": "integer", "minimum": 0, "maximum": 20, "default": 3 },
                        "max_lines": { "type": "integer", "minimum": 20, "maximum": 4000, "default": 400 }
                    },
                    "required": ["path"]
                })
            ),
            mutating_tool(
                "shadow_undo",
                "用影子原文还原文件（新建的文件则删除）；`all=true` 还原整个变更集。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": rel,
                        "all": { "type": "boolean", "default": false },
                        "change_set": cs
                    }
                }),
                true
            ),
            mutating_tool(
                "shadow_export",
                "把变更集导出为多文件 unified diff 补丁，可直接交给 patch-apply 或 git apply；补丁较大时用 output_path 写到文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "change_set": cs,
                        "paths": { "type": "array", "items": { "type": "string" }, "description": "只导出这些文件" },
                        "output_path": { "type": "string", "description": "可选：把补丁写到这个工作区路径" }
                    }
                }),
                false
            ),
            mutating_tool(
                "shadow_commit",
                "在 git 仓库内只提交变更集里的文件（spawn git，不经 shell）。",
                json!({
                    "type": "object",
                    "properties": {
                        "message": { "type": "string", "description": "提交说明" },
                        "paths": { "type": "array", "items": { "type": "string" } },
                        "change_set": cs
                    },
                    "required": ["message"]
                }),
                false
            ),
            mutating_tool(
                "shadow_abandon",
                "放弃跟踪一个变更集并释放影子对象（工作区文件保持现状）。",
                json!({ "type": "object", "properties": { "change_set": cs } }),
                true
            ),
            mutating_tool(
                "shadow_snapshot",
                "为文件显式拍还原点（钩子看不到的 sed -i / mv 之前的保险）；git 仓库里可用 from_git 取 HEAD 版本补拍原文。",
                json!({
                    "type": "object",
                    "properties": {
                        "paths": { "type": "array", "items": { "type": "string" } },
                        "from_git": { "type": "boolean", "default": false }
                    },
                    "required": ["paths"]
                }),
                false
            )
        ]
    })
}

// ───────────────────────── hook ─────────────────────────

/// 钩子进程使用的入口：带时间预算，且留影逻辑 panic 时也输出 `allow`。
pub fn run_shadow_hook(raw: &str, cfg: &ShadowConfig) -> Value {
    let deadline = Instant::now() + HOOK_BUDGET;
    run_fail_open(|| evaluate_pre_tool_hook_with_deadline(raw, cfg, deadline))
}

/// PreToolUse 钩子：永远放行，只在写 / 删之前留影。
pub fn evaluate_pre_tool_hook(raw: &str, cfg: &ShadowConfig) -> Value {
    evaluate_pre_tool_hook_with_deadline(raw, cfg, Instant::now() + HOOK_BUDGET)
}

/// 同 [`evaluate_pre_tool_hook`]，但显式给出留影的截止时刻（测试用）；过了截止时刻的文件只记事件。
pub fn evaluate_pre_tool_hook_with_deadline(
    raw: &str,
    cfg: &ShadowConfig,
    deadline: Instant,
) -> Value {
    let allow = || json!({ "decision": "allow" });
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return allow();
    };
    let tool = ev
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !TRACKED_TOOLS.contains(&tool.as_str()) {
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
    let session = ev
        .pointer("/ctx/session_id")
        .or_else(|| ev.get("session_id"))
        .and_then(Value::as_str)
        .unwrap_or("default");
    let store = Store::open(&ws, cfg);
    let path = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        ws.join(raw_path)
    };
    let path = normalize_lexical(&path);
    // 留影失败不影响写操作：静默放行
    let _ = shadow_target(&store, &tool, &path, session, deadline);
    allow()
}

/// 目标是否值得跟踪：工作区内（或关闭了 `workspace_only`）且未被排除 glob 命中。
fn classify(store: &Store, path: &Path) -> Result<Option<(String, bool)>, String> {
    match relative_key(&store.workspace, path) {
        Some(rel) => {
            if excluded(store, &rel) {
                Ok(None)
            } else {
                Ok(Some((rel, false)))
            }
        }
        None if store.cfg.workspace_only => Ok(None),
        None => {
            let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            Ok(Some((abs.to_string_lossy().replace('\\', "/"), true)))
        }
    }
}

fn excluded(store: &Store, rel: &str) -> bool {
    exclude_set(&store.cfg.exclude_globs).is_match(rel)
}

/// 编译好的排除规则，按配置字符串缓存。`classify` 对目录里的每个文件都会调一次，
/// 而编译一个 GlobSet 要毫秒级：不缓存的话，目录留影的耗时几乎全花在反复编译同一条规则上。
static EXCLUDE_SETS: LazyLock<Mutex<HashMap<String, Arc<GlobSet>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn exclude_set(globs: &str) -> Arc<GlobSet> {
    let mut cache = EXCLUDE_SETS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(
        cache
            .entry(globs.to_string())
            .or_insert_with(|| Arc::new(build_exclude_set(globs))),
    )
}

fn build_exclude_set(globs: &str) -> GlobSet {
    let mut builder = globset::GlobSetBuilder::new();
    for raw in globs.split(',') {
        let pattern = raw.trim();
        if pattern.is_empty() {
            continue;
        }
        // 写错的 Glob 直接跳过：排除规则失效只会多留影一些文件
        if let Ok(glob) = globset::GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
        {
            builder.add(glob);
        }
    }
    builder.build().unwrap_or_default()
}

/// 递归收集目录下的普通文件（不跟随符号链接），最多 `cap` 个。
fn collect_files(dir: &Path, out: &mut Vec<PathBuf>, cap: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= cap {
            return;
        }
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => collect_files(&path, out, cap),
            Ok(m) if m.is_file() => out.push(path),
            _ => {}
        }
    }
}

/// 当前变更集里已有条目的路径集合；批量留影时只解析一次时间线。
fn tracked_paths(store: &Store, cs: &ChangeSet) -> BTreeSet<String> {
    store.entries(cs).into_iter().map(|e| e.path).collect()
}

/// 为一次写 / 删记录事件；首次见到已存在的文件时先把现状存成影子原文。
#[allow(clippy::too_many_arguments)]
fn record(
    store: &Store,
    cs: &mut ChangeSet,
    tracked: &mut BTreeSet<String>,
    key: &str,
    outside: bool,
    tool: &str,
    exists: bool,
) -> Result<(), String> {
    let was_tracked = tracked.contains(key);
    let is_delete = tool == "delete";
    let ev = if !exists {
        // 目标不存在：首次记为新建，之后（删了又建）记为编辑
        Event::new(
            if was_tracked { "edit" } else { "created" },
            key,
            tool,
            outside,
        )
    } else if was_tracked {
        Event::new(
            if is_delete { "delete" } else { "edit" },
            key,
            tool,
            outside,
        )
    } else {
        let path = if outside {
            PathBuf::from(key)
        } else {
            store.workspace.join(key)
        };
        let cap = store.cfg.max_shadow_mb * 1024 * 1024;
        let meta = std::fs::metadata(&path)
            .map_err(|e| format!("无法读取 {} 元数据：{e}", path.display()))?;
        let mut ev = Event::new(
            if is_delete { "delete" } else { "snapshot" },
            key,
            tool,
            outside,
        );
        ev.size = Some(meta.len());
        if meta.len() > cap {
            // 修复原因/依据：先查 metadata().len() 跳过超大文件，防止 std::fs::read 整份读入引发 OOM。
            ev.skipped = Some(format!(
                "超过 max_shadow_mb={}，只记事件不存对象",
                store.cfg.max_shadow_mb
            ));
        } else {
            let bytes =
                std::fs::read(&path).map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
            ev.size = Some(bytes.len() as u64);
            if bytes.len() as u64 > cap {
                ev.skipped = Some(format!(
                    "超过 max_shadow_mb={}，只记事件不存对象",
                    store.cfg.max_shadow_mb
                ));
            } else {
                match store.put_object(cs, &bytes) {
                    Ok(sha) => ev.sha256 = Some(sha),
                    Err(e) => ev.skipped = Some(e),
                }
            }
        }
        ev
    };
    store.append(cs, &ev)?;
    tracked.insert(key.to_string());
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn shadow_target(
    store: &Store,
    tool: &str,
    path: &Path,
    session: &str,
    deadline: Instant,
) -> Result<(), String> {
    let is_delete = tool == "delete";
    match std::fs::symlink_metadata(path) {
        Err(_) => {
            let Some((key, outside)) = classify(store, path)? else {
                return Ok(());
            };
            if is_delete {
                // 删除一个不存在的目标：无事可记
                return Ok(());
            }
            let mut cs = store.change_set_for_session(session)?;
            let mut tracked = tracked_paths(store, &cs);
            record(store, &mut cs, &mut tracked, &key, outside, tool, false)?;
            store.save(&cs)
        }
        Ok(meta) if meta.is_dir() => {
            if !is_delete {
                return Ok(());
            }
            let mut files = Vec::new();
            collect_files(path, &mut files, MAX_DIR_LIST);
            // 先分类再开变更集：目录里没有被跟踪的文件就不留下一个空的变更集
            let targets = files
                .iter()
                .filter_map(|file| classify(store, file).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            if targets.is_empty() {
                return Ok(());
            }
            let mut cs = store.change_set_for_session(session)?;
            let mut tracked = tracked_paths(store, &cs);
            let (mut shadowed, mut read_bytes) = (0usize, 0u64);
            for (key, outside) in targets {
                // 预算用完就不再读文件：宿主把超时的钩子判成 Deny，会拦下这次写操作
                let over_time = Instant::now() >= deadline;
                let size = if over_time {
                    None
                } else {
                    let path = if outside {
                        PathBuf::from(&key)
                    } else {
                        store.workspace.join(&key)
                    };
                    std::fs::symlink_metadata(path).ok().map(|meta| meta.len())
                };
                let reason = if over_time {
                    Some("超出钩子时间预算，只记事件不存对象")
                } else if shadowed >= MAX_DIR_FILES {
                    Some("目录文件数超过单次留影上限 500，只记事件不存对象")
                } else if read_bytes.saturating_add(size.unwrap_or(0)) > MAX_CALL_BYTES {
                    Some("本次留影总量超过 64 MiB，只记事件不存对象")
                } else {
                    None
                };
                if let Some(reason) = reason {
                    // 超出上限的文件不能静默丢掉：仍进入时间线，只是标成无法还原
                    let mut ev = Event::new("delete", &key, tool, outside);
                    ev.size = size;
                    ev.skipped = Some(reason.to_string());
                    store.append(&mut cs, &ev)?;
                    tracked.insert(key);
                    continue;
                }
                read_bytes += size.unwrap_or(0);
                shadowed += 1;
                record(store, &mut cs, &mut tracked, &key, outside, tool, true)?;
            }
            store.save(&cs)
        }
        Ok(meta) if meta.is_file() => {
            let Some((key, outside)) = classify(store, path)? else {
                return Ok(());
            };
            let mut cs = store.change_set_for_session(session)?;
            let mut tracked = tracked_paths(store, &cs);
            record(store, &mut cs, &mut tracked, &key, outside, tool, true)?;
            store.save(&cs)
        }
        // 符号链接、套接字等不留影
        Ok(_) => Ok(()),
    }
}

// ───────────────────────── shared helpers ─────────────────────────

/// 把工具参数里的路径解析成变更集里的键；拒绝 `..` 与工作区之外的路径。
fn resolve_key(store: &Store, cs: &ChangeSet, raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let normalized = raw.replace('\\', "/");
    // 工作区外的文件只在关闭 workspace_only 时才会被跟踪，按原样匹配
    if store.entries(cs).iter().any(|e| e.path == normalized) {
        return Ok(normalized);
    }
    let path = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        store.workspace.join(raw)
    };
    let confined = !raw.split(['/', '\\']).any(|seg| seg == "..")
        && relative_key(&store.workspace, &path).is_some();
    if !confined {
        return Err(format!(
            "安全限制：路径 `{raw}` 超出当前工作区，只接受工作区内的路径"
        ));
    }
    relative_key(&store.workspace, &path).ok_or_else(|| format!("无法解析路径 `{raw}`"))
}

fn find_entry<'a>(cs: &ChangeSet, entries: &'a [Entry], key: &str) -> Result<&'a Entry, String> {
    entries
        .iter()
        .find(|e| e.path == key)
        .ok_or_else(|| format!("变更集 `{}` 里没有 `{key}` 的改动记录", cs.id))
}

/// 条目的 (影子原文, 当前内容)；两者都必须是 UTF-8 文本。
fn contents(store: &Store, cs: &ChangeSet, entry: &Entry) -> Result<(String, String), String> {
    let original = if entry.status == "created" {
        Vec::new()
    } else {
        let sha = entry.sha256.as_deref().ok_or_else(|| {
            format!(
                "`{}` 没有影子原文（{}），无法对比或还原",
                entry.path,
                entry.skipped.clone().unwrap_or_else(|| "未留影".into())
            )
        })?;
        store.get_object(&cs.id, sha)?
    };
    let current = if entry.status == "deleted" {
        Vec::new()
    } else {
        std::fs::read(store.target_path(entry)).unwrap_or_default()
    };
    let text = |bytes: Vec<u8>, what: &str| {
        String::from_utf8(bytes).map_err(|_| {
            format!(
                "`{}` 的{what}不是 UTF-8 文本（二进制文件不做 diff，可用 shadow_undo 还原）",
                entry.path
            )
        })
    };
    Ok((text(original, "影子原文")?, text(current, "当前内容")?))
}

/// 单次工具输出有硬上限，列表类响应按序列化后的字节数收窄；返回 `(保留的条目, 被省略的条数)`。
fn clip_list<T: serde::Serialize>(items: Vec<T>, budget: usize, cap: usize) -> (Vec<T>, usize) {
    let total = items.len();
    let (mut kept, mut bytes) = (Vec::new(), 0usize);
    for item in items {
        let size = serde_json::to_string(&item).map_or(0, |text| text.len() + 1);
        if kept.len() >= cap || (!kept.is_empty() && bytes + size > budget) {
            break;
        }
        bytes += size;
        kept.push(item);
    }
    let kept_len = kept.len();
    (kept, total - kept_len)
}

/// 把被省略的条数写进响应。
fn with_omitted(mut out: Value, omitted: usize) -> Value {
    if omitted > 0 {
        out["omitted"] = json!(omitted);
    }
    out
}

/// `shadow_diff` 里过长的一行只保留开头：压缩过的单行文件不该把整段响应挤满。
fn clip_diff_line(line: &str, max_chars: usize) -> String {
    let total = line.chars().count();
    if total <= max_chars {
        return line.to_string();
    }
    let head: String = line.chars().take(max_chars).collect();
    format!("{head}…（该行共 {total} 个字符，已省略）")
}

fn labels(entry: &Entry) -> (String, String) {
    match entry.status.as_str() {
        "created" => ("/dev/null".to_string(), format!("b/{}", entry.path)),
        "deleted" => (format!("a/{}", entry.path), "/dev/null".to_string()),
        _ => (format!("a/{}", entry.path), format!("b/{}", entry.path)),
    }
}

/// 以固定 argv 运行 git（不经 shell），带超时；返回 `(是否成功, stdout, stderr)`，输出截到 `cap` 字节。
#[allow(clippy::type_complexity)]
fn run_git(store: &Store, args: &[&str], cap: usize) -> Result<(bool, Vec<u8>, String), String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(&store.workspace)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 git：{e}"))?;
    // 读到 EOF 但只保留开头 cap 字节：读空管道才能让子进程正常退出
    fn drain(mut pipe: impl Read + Send + 'static, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let room = cap.saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                    }
                }
            }
            buf
        })
    }
    let t_out = child
        .stdout
        .take()
        .map_or_else(|| std::thread::spawn(Vec::new), |p| drain(p, cap));
    let t_err = child.stderr.take().map_or_else(
        || std::thread::spawn(Vec::new),
        |p| drain(p, GIT_OUTPUT_CAP),
    );
    let deadline = Instant::now() + GIT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                // 不等待排空线程：被终止的进程可能留下仍持有管道的孙进程
                drop((t_out, t_err));
                return Err(format!(
                    "git {} 超过 {} 秒未结束，已终止",
                    args[0],
                    GIT_TIMEOUT.as_secs()
                ));
            }
        }
    };
    let err = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).into_owned();
    Ok((status.success(), t_out.join().unwrap_or_default(), err))
}

/// `(是否在 git 工作区内, 仓库顶层目录)`；git 不可用时视为不在。
fn git_repo_info(store: &Store) -> Result<(bool, Option<String>), String> {
    Ok(
        run_git(store, &["rev-parse", "--show-toplevel"], GIT_OUTPUT_CAP).map_or(
            (false, None),
            |(ok, out, _)| {
                let top = String::from_utf8_lossy(&out).trim().to_string();
                (!top.is_empty() && ok, (!top.is_empty()).then_some(top))
            },
        ),
    )
}

// ───────────────────────── tools ─────────────────────────

fn status(store: &Store, id: Option<&str>) -> Result<Value, String> {
    let (in_repo, toplevel) = git_repo_info(store)?;
    let Some(cs) = store.resolve(id)? else {
        // 只读工具不创建状态：还没有任何变更集时给出空状态
        return Ok(json!({
            "change_set": null,
            "status": null,
            "session": null,
            "files": { "modified": 0, "created": 0, "deleted": 0 },
            "edits": 0,
            "unshadowed": 0,
            "bytes": 0,
            "objects": 0,
            "git": { "repo": in_repo, "toplevel": toplevel }
        }));
    };
    let entries = store.entries(&cs);
    let count = |kind: &str| entries.iter().filter(|e| e.status == kind).count();
    let objects = std::fs::read_dir(store.dir(&cs.id)?.join("objects")).map_or(0, |n| n.count());
    Ok(json!({
        "change_set": cs.id,
        "status": cs.status,
        "session": cs.session,
        "created_at": cs.created_at,
        "updated_at": cs.updated_at,
        "commit": cs.commit,
        "files": { "modified": count("modified"), "created": count("created"), "deleted": count("deleted") },
        "edits": entries.iter().map(|e| e.edits).sum::<usize>(),
        "unshadowed": entries.iter().filter(|e| e.skipped.is_some()).count(),
        "bytes": cs.bytes,
        "objects": objects,
        "git": { "repo": in_repo, "toplevel": toplevel }
    }))
}

fn list(
    store: &Store,
    id: Option<&str>,
    kind: Option<&str>,
    limit: u64,
    offset: u64,
) -> Result<Value, String> {
    if let Some(kind) = kind
        && !["modified", "created", "deleted"].contains(&kind)
    {
        return Err(format!(
            "`kind` 仅支持 modified / created / deleted，收到 `{kind}`"
        ));
    }
    let cs = store.require(id)?;
    let mut entries: Vec<Entry> = store
        .entries(&cs)
        .into_iter()
        .filter(|e| kind.is_none_or(|k| e.status == k))
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let total = entries.len();
    let offset = offset as usize;
    let page: Vec<Entry> = entries
        .into_iter()
        .skip(offset)
        .take(limit.clamp(1, 2000) as usize)
        .collect();
    let (files, omitted) = clip_list(page, MAX_LIST_BYTES, usize::MAX);
    let next_offset = (offset + files.len() < total).then_some(offset + files.len());
    Ok(with_omitted(
        json!({
            "change_set": cs.id,
            "total": total,
            "offset": offset,
            "returned": files.len(),
            "next_offset": next_offset,
            "files": files
        }),
        omitted,
    ))
}

fn diff_tool(store: &Store, args: &Value) -> Result<Value, String> {
    let raw = req_str(args, "path")?;
    let cs = store.require(opt_str(args, "change_set"))?;
    let key = resolve_key(store, &cs, raw)?;
    let entries = store.entries(&cs);
    let entry = find_entry(&cs, &entries, &key)?;
    let context = opt_u64(args, "context", 3).min(20) as usize;
    let max_lines = opt_u64(args, "max_lines", 400).clamp(20, 4000) as usize;
    let (old, new) = contents(store, &cs, entry)?;
    let (old_label, new_label) = labels(entry);
    let (body, added, removed) = diff::hunks(&old, &new, context);
    if body.is_empty() {
        return Ok(json!({
            "change_set": cs.id,
            "path": key,
            "status": entry.status,
            "added": 0,
            "removed": 0,
            "truncated": false,
            "diff": ""
        }));
    }
    let total_lines = body.lines().count() + 2;
    let (mut lines, mut bytes, mut truncated) = (Vec::new(), 0usize, false);
    for line in body.lines() {
        let shown = clip_diff_line(line, MAX_DIFF_LINE_CHARS);
        if lines.len() >= max_lines
            || (!lines.is_empty() && bytes + shown.len() + 1 > MAX_DIFF_BYTES)
        {
            truncated = true;
            break;
        }
        bytes += shown.len() + 1;
        lines.push(shown);
    }
    let mut text = format!("--- {old_label}\n+++ {new_label}\n{}", lines.join("\n"));
    if truncated {
        text.push_str(&format!(
            "\n…（已截断：共 {total_lines} 行；用 shadow_export 导出完整补丁）"
        ));
    }
    Ok(json!({
        "change_set": cs.id,
        "path": key,
        "status": entry.status,
        "added": added,
        "removed": removed,
        "truncated": truncated,
        "diff": text
    }))
}

fn undo(store: &Store, args: &Value) -> Result<Value, String> {
    let all = opt_bool(args, "all", false);
    let raw = opt_str(args, "path");
    if !all && raw.is_none() {
        return Err("缺少必需参数 `path`（或传 all=true 还原整个变更集）".into());
    }
    let mut cs = store.require(opt_str(args, "change_set"))?;
    if cs.status != ACTIVE {
        return Err(format!("变更集 `{}` 已 {}，不能再还原", cs.id, cs.status));
    }
    let entries = store.entries(&cs);
    let targets: Vec<Entry> = match raw.filter(|_| !all) {
        Some(raw) => vec![find_entry(&cs, &entries, &resolve_key(store, &cs, raw)?)?.clone()],
        None => entries,
    };
    let (mut restored, mut deleted) = (0usize, 0usize);
    let mut skipped = Vec::new();
    for entry in targets {
        let path = store.target_path(&entry);
        let outcome = if entry.status == "created" {
            match std::fs::remove_file(&path) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                Err(e) => {
                    skipped.push(json!({ "path": entry.path, "reason": format!("无法删除：{e}") }));
                    false
                }
            }
        } else if entry.restorable {
            let sha = entry.sha256.clone().unwrap_or_default();
            match store.get_object(&cs.id, &sha).and_then(|bytes| {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
                }
                atomic_write_bytes(&path, &bytes)
                    .map_err(|e| format!("无法写回 {}：{e}", path.display()))
            }) {
                Ok(()) => true,
                Err(e) => {
                    skipped.push(json!({ "path": entry.path, "reason": e }));
                    false
                }
            }
        } else {
            skipped.push(json!({
                "path": entry.path,
                "reason": entry.skipped.clone().unwrap_or_else(|| "没有影子原文".into())
            }));
            false
        };
        if outcome {
            let ev = Event::new("restored", &entry.path, "shadow_undo", entry.outside);
            store.append(&mut cs, &ev)?;
            if entry.status == "created" {
                deleted += 1;
            } else {
                restored += 1;
            }
        }
    }
    store.save(&cs)?;
    let (skipped, omitted) = clip_list(skipped, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    Ok(with_omitted(
        json!({
            "change_set": cs.id,
            "restored": restored,
            "deleted": deleted,
            "skipped": skipped
        }),
        omitted,
    ))
}

fn export(store: &Store, args: &Value) -> Result<Value, String> {
    let cs = store.require(opt_str(args, "change_set"))?;
    let only = opt_str_vec(args, "paths");
    let mut entries: Vec<Entry> = store
        .entries(&cs)
        .into_iter()
        .filter(|e| only.is_empty() || only.contains(&e.path))
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut patch = String::new();
    let (mut binary, mut outside) = (Vec::new(), Vec::new());
    let mut files = 0usize;
    for entry in &entries {
        if entry.outside {
            outside.push(entry.path.clone());
            continue;
        }
        // 非 UTF-8 内容不进补丁：还原请用 shadow_undo
        let Ok((old, new)) = contents(store, &cs, entry) else {
            binary.push(entry.path.clone());
            continue;
        };
        let (old_label, new_label) = labels(entry);
        let text = diff::unified(&old, &new, EXPORT_CONTEXT, &old_label, &new_label);
        if text.is_empty() {
            continue;
        }
        patch.push_str(&format!("diff --git a/{} b/{}\n", entry.path, entry.path));
        // 新建 / 删除文件带上 git 的 mode 行：否则 git apply 会把 /dev/null 当成字面路径
        match entry.status.as_str() {
            "created" => patch.push_str("new file mode 100644\n"),
            "deleted" => patch.push_str("deleted file mode 100644\n"),
            _ => {}
        }
        patch.push_str(&text);
        files += 1;
    }
    if let Some(raw) = opt_str(args, "output_path") {
        let path = if Path::new(raw).is_absolute() {
            PathBuf::from(raw)
        } else {
            store.workspace.join(raw)
        };
        let inside = !raw.split(['/', '\\']).any(|seg| seg == "..")
            && relative_key(&store.workspace, &path).is_some();
        if !inside {
            return Err(format!(
                "安全限制：路径 `{raw}` 超出当前工作区，补丁只能写在工作区内"
            ));
        }
        let path = normalize_lexical(&path);
        atomic_write_bytes(&path, patch.as_bytes())
            .map_err(|e| format!("无法写入补丁 {}：{e}", path.display()))?;
        let (binary, mut omitted) = clip_list(binary, MAX_LIST_BYTES, MAX_LIST_ITEMS);
        let (outside, more) = clip_list(outside, MAX_LIST_BYTES, MAX_LIST_ITEMS);
        omitted += more;
        return Ok(with_omitted(
            json!({
                "change_set": cs.id, "files": files, "binary": binary, "outside": outside,
                "output_path": path, "bytes": patch.len()
            }),
            omitted,
        ));
    }
    if patch.len() > MAX_PATCH_BYTES {
        return Err(format!(
            "补丁有 {} 字节，超过 {} KiB；请用 output_path 写到文件，或用 paths 分批导出",
            patch.len(),
            MAX_PATCH_BYTES / 1024
        ));
    }
    let (binary, mut omitted) = clip_list(binary, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    let (outside, more) = clip_list(outside, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    omitted += more;
    Ok(with_omitted(
        json!({
            "change_set": cs.id, "files": files, "binary": binary, "outside": outside, "patch": patch
        }),
        omitted,
    ))
}

fn commit(store: &Store, args: &Value) -> Result<Value, String> {
    let message = req_str(args, "message")?;
    let mut cs = store.require(opt_str(args, "change_set"))?;
    if cs.status == COMMITTED {
        return Err(format!(
            "变更集 `{}` 已 committed（{}），不能重复提交",
            cs.id,
            cs.commit.clone().unwrap_or_default()
        ));
    }
    if cs.status == ABANDONED {
        return Err(format!("变更集 `{}` 已 abandoned，没有可提交的改动", cs.id));
    }
    let only = opt_str_vec(args, "paths");
    let entries: Vec<Entry> = store
        .entries(&cs)
        .into_iter()
        .filter(|e| !e.outside && (only.is_empty() || only.contains(&e.path)))
        .collect();
    if entries.is_empty() {
        return Err(format!("变更集 `{}` 里没有可提交的改动", cs.id));
    }
    if !git_repo_info(store)?.0 {
        return Err("当前工作区不是 git 仓库，无法用 shadow_commit 提交".into());
    }
    // 已从磁盘消失的文件：只有 git 本来就跟踪的才需要提交删除。未被跟踪的删了就没了，
    // 留在 pathspec 里只会让 git add 报「没有匹配到任何文件」
    let (present, missing): (Vec<&str>, Vec<&str>) = entries
        .iter()
        .map(|e| e.path.as_str())
        .partition(|p| store.workspace.join(p).exists());
    let mut paths = present;
    let mut untracked = Vec::new();
    if !missing.is_empty() {
        let mut argv: Vec<&str> = vec!["ls-files", "-z", "--"];
        argv.extend(missing.iter().copied());
        let (ok, out, err) = run_git(store, &argv, GIT_OUTPUT_CAP)?;
        if !ok {
            return Err(format!("git ls-files 失败：{}", err.trim()));
        }
        let tracked: Vec<&str> = std::str::from_utf8(&out)
            .unwrap_or_default()
            .split('\0')
            .filter(|line| !line.is_empty())
            .collect();
        for path in missing {
            if tracked.contains(&path) {
                paths.push(path);
            } else {
                untracked.push(path);
            }
        }
    }
    if paths.is_empty() {
        return Err(format!(
            "变更集 `{}` 里没有 git 可提交的改动（删除的都是未跟踪文件）",
            cs.id
        ));
    }
    let mut argv: Vec<&str> = vec!["add", "-A", "--"];
    argv.extend(paths.iter().copied());
    let (ok, _, err) = run_git(store, &argv, GIT_OUTPUT_CAP)?;
    if !ok {
        return Err(format!("git add 失败：{}", err.trim()));
    }
    let committed_paths = paths.len();
    let mut argv: Vec<&str> = vec!["commit", "-q", "-m", message, "--"];
    argv.extend(paths.iter().copied());
    let (ok, _, err) = run_git(store, &argv, GIT_OUTPUT_CAP)?;
    if !ok {
        return Err(format!("git commit 失败：{}", err.trim()));
    }
    let hash = String::from_utf8_lossy(
        &run_git(store, &["rev-parse", "--short", "HEAD"], GIT_OUTPUT_CAP)?.1,
    )
    .trim()
    .to_string();
    cs.status = COMMITTED.to_string();
    cs.commit = Some(hash.clone());
    cs.updated_at = crate::store::now();
    store.save(&cs)?;
    let (files, omitted) = clip_list(paths, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    let (untracked, more) = clip_list(untracked, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    let mut out = with_omitted(
        json!({
            "change_set": cs.id,
            "commit": hash,
            "paths": committed_paths,
            "files": files
        }),
        omitted + more,
    );
    if !untracked.is_empty() {
        out["untracked_deletions"] = json!(untracked);
    }
    Ok(out)
}

fn abandon(store: &Store, id: Option<&str>) -> Result<Value, String> {
    let mut cs = store.require(id)?;
    if cs.status == ABANDONED {
        return Ok(json!({ "change_set": cs.id, "status": cs.status, "freed_bytes": 0 }));
    }
    let freed = store.drop_objects(&cs.id)?;
    cs.status = ABANDONED.to_string();
    cs.bytes = 0;
    cs.updated_at = crate::store::now();
    store.save(&cs)?;
    Ok(json!({ "change_set": cs.id, "status": cs.status, "freed_bytes": freed }))
}

fn snapshot(store: &Store, args: &Value) -> Result<Value, String> {
    let raws = opt_str_vec(args, "paths");
    if raws.is_empty() {
        return Err("缺少必需参数 `paths`".into());
    }
    let from_git = opt_bool(args, "from_git", false);
    let mut cs = store.resolve_active(opt_str(args, "change_set"))?;
    if cs.status != ACTIVE {
        return Err(format!("变更集 `{}` 已 {}，不能再留影", cs.id, cs.status));
    }
    // 路径先全部校验：任何一个越界都不留影
    let keys = raws
        .iter()
        .map(|raw| resolve_key(store, &cs, raw))
        .collect::<Result<Vec<String>, String>>()?;
    let known: Vec<String> = store.entries(&cs).into_iter().map(|e| e.path).collect();
    let mut done = Vec::new();
    let mut skipped = Vec::new();
    let cap = store.cfg.max_shadow_mb * 1024 * 1024;
    for key in keys {
        if known.contains(&key) {
            skipped.push(json!({ "path": key, "reason": "已在本变更集留影" }));
            continue;
        }
        let path = store.workspace.join(&key);
        let bytes = if from_git {
            match run_git(store, &["show", &format!("HEAD:{key}")], GIT_BLOB_CAP) {
                Ok((true, out, _)) => out,
                _ => {
                    skipped.push(json!({ "path": key, "reason": "HEAD 里没有这个文件（或不在 git 仓库中）" }));
                    continue;
                }
            }
        } else {
            match (path.is_file(), std::fs::read(&path)) {
                (true, Ok(bytes)) => bytes,
                (true, Err(e)) => {
                    skipped.push(json!({ "path": key, "reason": format!("无法读取：{e}") }));
                    continue;
                }
                _ => {
                    skipped.push(json!({ "path": key, "reason": "文件不存在或不是普通文件" }));
                    continue;
                }
            }
        };
        let mut ev = Event::new("snapshot", &key, "shadow_snapshot", false);
        ev.size = Some(bytes.len() as u64);
        if bytes.len() as u64 > cap {
            ev.skipped = Some(format!(
                "超过 max_shadow_mb={}，只记事件不存对象",
                store.cfg.max_shadow_mb
            ));
        } else {
            match store.put_object(&mut cs, &bytes) {
                Ok(sha) => ev.sha256 = Some(sha),
                Err(e) => ev.skipped = Some(e),
            }
        }
        let summary =
            json!({ "path": key, "sha256": ev.sha256, "size": ev.size, "skipped": ev.skipped });
        store.append(&mut cs, &ev)?;
        if ev.skipped.is_some() {
            skipped.push(summary);
        } else {
            done.push(summary);
        }
    }
    store.save(&cs)?;
    let (done, mut omitted) = clip_list(done, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    let (skipped, more) = clip_list(skipped, MAX_LIST_BYTES, MAX_LIST_ITEMS);
    omitted += more;
    Ok(with_omitted(
        json!({ "change_set": cs.id, "snapshotted": done, "skipped": skipped }),
        omitted,
    ))
}

/// 分发 MCP 工具调用（以当前工作目录为工作区根）。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &ShadowConfig) -> Value {
    dispatch_tool_at(
        name,
        args,
        cfg,
        &std::env::current_dir().unwrap_or_else(|_| ".".into()),
    )
}

/// 分发 MCP 工具调用（显式工作区根，便于测试）。
pub fn dispatch_tool_at(name: &str, args: &Value, cfg: &ShadowConfig, workspace: &Path) -> Value {
    let store = Store::open(workspace, cfg);
    let res: Result<Value, String> = match name {
        "shadow_status" => status(&store, opt_str(args, "change_set")),
        "shadow_list" => list(
            &store,
            opt_str(args, "change_set"),
            opt_str(args, "kind"),
            opt_u64(args, "limit", 500),
            opt_u64(args, "offset", 0),
        ),
        "shadow_diff" => diff_tool(&store, args),
        "shadow_undo" => undo(&store, args),
        "shadow_export" => export(&store, args),
        "shadow_commit" => commit(&store, args),
        "shadow_abandon" => abandon(&store, opt_str(args, "change_set")),
        "shadow_snapshot" => snapshot(&store, args),
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}
