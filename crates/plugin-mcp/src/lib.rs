//! `zhuye_plugin_mcp` —— ZhuYe-Plugins 共享 MCP stdio 运行时、工具描述构建、
//! 插件配置解析与路径安全守卫。
//!
//! 设计目标：
//! 1. 统一 JSON-RPC 2.0 over stdio 行协议（`initialize` / `tools/list` / `tools/call` / `ping`）；
//! 2. 所有响应经 `zhuye_protocol::truncate_str` 限制最大字节数（默认 128 KiB），防止大输出撑爆上下文；
//! 3. 所有诊断日志一律写 `stderr`，保证 `stdout` 纯净；
//! 4. 统一解析 `ZHUYE_PLUGIN_CONFIG_JSON` 与 `ZHUYE_HOME` 路径展开及工作区越界防护。

use std::future::Future;
use std::io::{self, BufRead, Write};
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use zhuye_protocol::truncate_str;

/// 宿主协商的 MCP 协议版本。
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// 单次工具文本输出硬上限（128 KiB）。
pub const MAX_OUTPUT_BYTES: usize = 128 * 1024;
/// 宿主透传插件配置的环境变量名。
pub const PLUGIN_CONFIG_ENV: &str = "ZHUYE_PLUGIN_CONFIG_JSON";
/// ZhuYe 数据根目录环境变量名。
pub const ZHUYE_HOME_ENV: &str = "ZHUYE_HOME";

/// 构造 `initialize` 结果。
pub fn initialize_result(server_name: &str, version: &str) -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "serverInfo": {
            "name": server_name,
            "version": version,
        },
        "capabilities": {
            "tools": {
                "listChanged": false
            }
        }
    })
}

/// 构造并发安全的只读 MCP 工具描述（设置 `annotations.readOnlyHint = true`）。
pub fn readonly_tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "annotations": {
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true
        },
        "inputSchema": input_schema
    })
}

/// 构造带副作用的 MCP 工具描述（`readOnlyHint = false`）。
pub fn mutating_tool(
    name: &str,
    description: &str,
    input_schema: Value,
    destructive: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "annotations": {
            "readOnlyHint": false,
            "destructiveHint": destructive,
            "idempotentHint": false
        },
        "inputSchema": input_schema
    })
}

/// 包装成功文本工具结果（带 UTF-8 安全字节截断）。
pub fn ok_text(text: impl AsRef<str>) -> Value {
    let raw = text.as_ref();
    let bounded = if raw.len() > MAX_OUTPUT_BYTES {
        let head = truncate_str(raw, MAX_OUTPUT_BYTES - 128);
        format!(
            "{head}\n\n... [输出已截断：原始 {} 字节，上限 {} 字节；请缩小范围或分页查询]",
            raw.len(),
            MAX_OUTPUT_BYTES
        )
    } else {
        raw.to_string()
    };
    json!({
        "content": [{ "type": "text", "text": bounded }],
        "isError": false
    })
}

/// 包装成功 JSON 工具结果（美化输出并带安全截断）。
pub fn ok_json(val: &Value) -> Value {
    match serde_json::to_string_pretty(val) {
        Ok(s) => ok_text(s),
        Err(err) => err_text(format!("JSON 序列化失败: {err}")),
    }
}

/// 包装错误文本工具结果。
pub fn err_text(message: impl AsRef<str>) -> Value {
    let raw = message.as_ref();
    let bounded = truncate_str(raw, 16 * 1024);
    json!({
        "content": [{ "type": "text", "text": bounded }],
        "isError": true
    })
}

/// 将 `Result<String, String>` 统一转为 MCP `tools/call` 结果。
pub fn tool_result(res: Result<String, String>) -> Value {
    match res {
        Ok(text) => ok_text(text),
        Err(err) => err_text(err),
    }
}

/// 将 `Result<Value, String>` 统一转为 MCP `tools/call` 结果。
pub fn tool_json_result(res: Result<Value, String>) -> Value {
    match res {
        Ok(val) => ok_json(&val),
        Err(err) => err_text(err),
    }
}

/// 命令型钩子的兜底入口。宿主对命令型钩子 fail-closed：spawn 失败、超时或非零退出都会被判成 `Deny`，
/// 所以只做观察、不应阻断工具调用的钩子必须保证自己以 0 退出并输出 `allow`，即使内部逻辑 panic。
pub fn run_fail_open<F>(inner: F) -> Value
where
    F: FnOnce() -> Value + std::panic::UnwindSafe,
{
    std::panic::catch_unwind(inner).unwrap_or_else(|_| json!({ "decision": "allow" }))
}

/// 策略感知型安全钩子的 panic 兜底入口：捕获 panic 并交由调用方按当前模式产出合法 JSON
/// （如 `off -> allow`、`warn -> inject`、`standard -> ask`、`strict/block/enforce -> deny`），
/// 避免直接退 101 无输出被宿主一律误判为无原因 `Deny`，同时绝不在严格模式下静默 fail-open。
pub fn run_hook_guarded<F, P>(inner: F, on_panic: P) -> Value
where
    F: FnOnce() -> Value + std::panic::UnwindSafe,
    P: FnOnce() -> Value,
{
    std::panic::catch_unwind(inner).unwrap_or_else(|_| on_panic())
}

/// 单行 stdio JSON-RPC 请求硬上限（16 MiB），防止恶意超长行导致 OOM。
pub const MAX_STDIO_LINE_BYTES: usize = 16 * 1024 * 1024;
/// HTTP 响应体默认读取上限（4 MiB）。
pub const DEFAULT_MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;

/// 将分块字节追加至缓冲区并实施上限控制。
///
/// 返回 `Ok(true)` 表示已达到上限（截断模式），调用方可停止继续读取响应流；
/// 当 `reject_overflow = true` 且超限时直接返回错误（适用于要求完整载荷的 JSON API）。
pub fn append_body_chunk_bounded(
    buf: &mut Vec<u8>,
    chunk: &[u8],
    max_bytes: usize,
    reject_overflow: bool,
) -> Result<bool, String> {
    if buf.len().saturating_add(chunk.len()) > max_bytes {
        if reject_overflow {
            return Err(format!("响应体超过上限 {max_bytes} 字节"));
        }
        let remain = max_bytes.saturating_sub(buf.len());
        buf.extend_from_slice(&chunk[..remain]);
        return Ok(true);
    }
    buf.extend_from_slice(chunk);
    Ok(false)
}

pub enum LineRead {
    Eof,
    Line(String),
    TooLong,
    InvalidUtf8,
}

/// 从 `BufRead` 读取单行并强制字节上限；超长时继续丢弃至换行以保持后续帧同步。
pub fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<LineRead> {
    let mut buf = Vec::new();
    let mut overflow = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            if buf.is_empty() && !overflow {
                return Ok(LineRead::Eof);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if !overflow {
                if buf.len().saturating_add(pos) > max_bytes {
                    overflow = true;
                } else {
                    buf.extend_from_slice(&available[..pos]);
                }
            }
            reader.consume(pos + 1);
            break;
        }
        let len = available.len();
        if !overflow {
            if buf.len().saturating_add(len) > max_bytes {
                // 修复原因/依据：超长行立即清空缓冲避免持续占用内存，同时排空至行尾避免污染下一条 JSON-RPC 消息。
                overflow = true;
                buf.clear();
            } else {
                buf.extend_from_slice(available);
            }
        }
        reader.consume(len);
    }
    if overflow {
        return Ok(LineRead::TooLong);
    }
    match String::from_utf8(buf) {
        Ok(s) => Ok(LineRead::Line(s)),
        Err(_) => Ok(LineRead::InvalidUtf8),
    }
}

fn write_jsonrpc_error(stdout: &mut io::Stdout, code: i32, message: &str) -> bool {
    let err = json!({
        "jsonrpc": "2.0",
        "id": Value::Null,
        "error": { "code": code, "message": message }
    });
    writeln!(stdout, "{err}").is_ok() && stdout.flush().is_ok()
}

/// 运行同步 stdio MCP 服务器主循环。
pub fn run_stdio_sync<F>(server_name: &str, version: &str, tools_list: Value, mut call_fn: F)
where
    F: FnMut(&str, &Value) -> Value,
{
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    loop {
        let line = match read_bounded_line(&mut reader, MAX_STDIO_LINE_BYTES) {
            Ok(LineRead::Line(l)) => l,
            Ok(LineRead::TooLong) => {
                if !write_jsonrpc_error(&mut stdout, -32600, "request line too large") {
                    break;
                }
                continue;
            }
            Ok(LineRead::InvalidUtf8) => {
                if !write_jsonrpc_error(&mut stdout, -32700, "invalid utf-8") {
                    break;
                }
                continue;
            }
            Ok(LineRead::Eof) | Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            if !write_jsonrpc_error(&mut stdout, -32700, "parse error") {
                break;
            }
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => initialize_result(server_name, version),
            "tools/list" => tools_list.clone(),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                call_fn(name, &args)
            }
            "ping" => json!({}),
            other => err_text(format!("method not implemented: {other}")),
        };
        let resp = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        if writeln!(stdout, "{resp}").is_err() || stdout.flush().is_err() {
            break;
        }
    }
}

/// 运行异步 stdio MCP 服务器主循环（在 `tokio::runtime` 内调用）。
pub async fn run_stdio_async<F, Fut>(
    server_name: &str,
    version: &str,
    tools_list: Value,
    mut call_fn: F,
) where
    F: FnMut(String, Value) -> Fut,
    Fut: Future<Output = Value>,
{
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    loop {
        let line = match read_bounded_line(&mut reader, MAX_STDIO_LINE_BYTES) {
            Ok(LineRead::Line(l)) => l,
            Ok(LineRead::TooLong) => {
                if !write_jsonrpc_error(&mut stdout, -32600, "request line too large") {
                    break;
                }
                continue;
            }
            Ok(LineRead::InvalidUtf8) => {
                if !write_jsonrpc_error(&mut stdout, -32700, "invalid utf-8") {
                    break;
                }
                continue;
            }
            Ok(LineRead::Eof) | Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            if !write_jsonrpc_error(&mut stdout, -32700, "parse error") {
                break;
            }
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => initialize_result(server_name, version),
            "tools/list" => tools_list.clone(),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                call_fn(name, args).await
            }
            "ping" => json!({}),
            other => err_text(format!("method not implemented: {other}")),
        };
        let resp = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        if writeln!(stdout, "{resp}").is_err() || stdout.flush().is_err() {
            break;
        }
    }
}

/// 解析 `ZHUYE_PLUGIN_CONFIG_JSON` 为强类型配置；缺省或非法时记录 stderr 并回退默认值。
pub fn load_plugin_config<T: DeserializeOwned + Default>() -> T {
    let Ok(raw) = std::env::var(PLUGIN_CONFIG_ENV) else {
        return T::default();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return T::default();
    }
    match serde_json::from_str::<T>(trimmed) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("[plugin-mcp] 解析 {PLUGIN_CONFIG_ENV} 失败，使用默认配置: {err}");
            T::default()
        }
    }
}

/// 解析有效的 `$ZHUYE_HOME` 根目录（`ZHUYE_HOME` -> `zhuye_fs::data_dir()` -> `~/.zhuye` -> 临时目录）。
pub fn zhuye_home_dir() -> PathBuf {
    if let Ok(raw) = std::env::var(ZHUYE_HOME_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(dir) = zhuye_fs::data_dir() {
        return dir;
    }
    if let Some(home) = dirs::home_dir() {
        return home.join(".zhuye");
    }
    std::env::temp_dir().join("zhuye")
}

/// 展开路径中的 `~/`、`$ZHUYE_HOME/` 与 `${ZHUYE_HOME}/` 前缀。
pub fn expand_user_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    let zhuye_home = zhuye_home_dir();
    for prefix in [
        "$ZHUYE_HOME/",
        "${ZHUYE_HOME}/",
        "$ZHUYE_HOME\\",
        "${ZHUYE_HOME}\\",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return zhuye_home.join(rest);
        }
    }
    if trimmed == "$ZHUYE_HOME" || trimmed == "${ZHUYE_HOME}" {
        return zhuye_home;
    }
    if let Some(home) = dirs::home_dir() {
        if trimmed == "~" {
            return home;
        }
        if let Some(rest) = trimmed
            .strip_prefix("~/")
            .or_else(|| trimmed.strip_prefix("~\\"))
        {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// 解析并校验目标路径。当 `workspace_only = true` 时强制限制在当前工作区目录之内。
///
/// 若传入相对路径或 `.`，而当前进程工作目录处于文件系统根目录或用户主目录（Desktop GUI 启动常见情形），
/// 将显式拒绝并返回提示，引导调用方传入工作区绝对路径。
pub fn resolve_path(raw: &str, workspace_only: bool) -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    resolve_path_with_base(raw, workspace_only, &cwd, dirs::home_dir().as_deref())
}

/// 可注入 `cwd` 与 `home` 的纯函数实现，便于测试根目录 / 用户主目录 cwd 拦截。
pub fn resolve_path_with_base(
    raw: &str,
    workspace_only: bool,
    cwd: &Path,
    home_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let expanded = expand_user_path(trimmed);
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        let is_ambiguous_cwd = cwd.parent().is_none() || home_dir == Some(cwd);
        if is_ambiguous_cwd {
            return Err(format!(
                "当前 MCP 进程工作目录位于 `{}`，拒绝解析相对路径 `{trimmed}`；请传入目标工作区/文件的绝对路径",
                cwd.display()
            ));
        }
        cwd.join(expanded)
    };
    if !workspace_only {
        return Ok(candidate);
    }
    let base_canon =
        strip_verbatim_prefix(&cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf()));
    let target_canon = strip_verbatim_prefix(&canonicalize_with_ancestor(&candidate)?);
    if !target_canon.starts_with(&base_canon) {
        return Err(format!(
            "安全限制：路径 {} 超出当前工作区 {}（可在插件配置中关闭 workspace_only）",
            candidate.display(),
            base_canon.display()
        ));
    }
    Ok(target_canon)
}

/// 剥离 Windows `std::fs::canonicalize()` 产生的 `\\?\` 扩展前缀，避免与普通路径比较或展示失配。
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// 单个路径规范化允许的最大符号链接跳转次数（对齐 POSIX `SYMLOOP_MAX`），防止循环软链死循环。
const MAX_SYMLINK_HOPS: usize = 40;

/// 对目标路径做规范化：逐段执行 `symlink_metadata` 迭代解析符号链接（带跳转上限防循环）。
///
/// 相比旧的 `exists()` 回溯实现，本实现可拦截指向工作区外部的**悬空符号链接**
/// 以及经符号链接祖先目录逃逸后新建文件的场景。
pub fn canonicalize_with_ancestor(candidate: &Path) -> Result<PathBuf, String> {
    use std::collections::VecDeque;

    let clean_candidate = strip_verbatim_prefix(candidate);
    let mut pending: VecDeque<std::ffi::OsString> = clean_candidate
        .components()
        .map(|c| c.as_os_str().to_os_string())
        .collect();
    let mut resolved = PathBuf::new();
    let mut hops = 0usize;

    while let Some(part) = pending.pop_front() {
        let Some(comp) = Path::new(&part).components().next() else {
            continue;
        };
        match comp {
            Component::Prefix(p) => {
                resolved.clear();
                resolved.push(p.as_os_str());
            }
            Component::RootDir => {
                resolved.push(Component::RootDir.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(
                    resolved.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    resolved.pop();
                } else if !resolved.is_absolute() {
                    resolved.push(Component::ParentDir.as_os_str());
                }
            }
            Component::Normal(name) => {
                let next = resolved.join(name);
                match std::fs::symlink_metadata(&next) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        hops += 1;
                        if hops > MAX_SYMLINK_HOPS {
                            return Err(format!(
                                "无法规范化路径 {}：符号链接跳转超过上限（{MAX_SYMLINK_HOPS}），可能存在循环软链",
                                candidate.display()
                            ));
                        }
                        let raw_target = std::fs::read_link(&next)
                            .map_err(|e| format!("读取符号链接 {} 失败: {e}", next.display()))?;
                        let target = strip_verbatim_prefix(&raw_target);
                        if target.is_absolute() {
                            // 绝对软链目标从根重新解析，且目标路径每一段继续接受软链检查。
                            resolved.clear();
                        }
                        for target_part in target.components().rev() {
                            pending.push_front(target_part.as_os_str().to_os_string());
                        }
                    }
                    Ok(_) => {
                        resolved = next;
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        // 修复原因/依据：悬空软链本身已由上方 symlink_metadata 命中并展开；
                        // 仅对确实不存在的普通尾部路径段保留名称并继续处理后续 `..` 等组件。
                        resolved = next;
                    }
                    Err(e) => {
                        return Err(format!("无法规范化路径 {}: {e}", next.display()));
                    }
                }
            }
        }
    }

    Ok(strip_verbatim_prefix(&resolved))
}

/// 恒定时间字节串比对：先经 SHA-256 映射为固定 32 字节摘要，消除长度相关的计时侧信道。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let mut diff = 0u8;
    for (&x, &y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 判断主机名是否属于回环或本机内网保留域（自动剔除空白与 DNS 尾点 `.`）。
pub fn is_blocked_hostname(host: &str) -> bool {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
}

/// 判断 IP 地址是否属于回环、私网、链路本地、CGNAT、保留、文档测试网或过渡隧道地址（含 IPv4-mapped IPv6）。
pub fn is_restricted_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || o[0] == 0
                || v4.is_broadcast()
                || v4.is_multicast()
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_restricted_ip(IpAddr::V4(mapped));
            }
            let seg = v6.segments();
            // 修复原因/依据：拦截 IPv4 兼容地址（::/96）、NAT64（64:ff9b::/96 与本地 64:ff9b:1::/48）、
            // Teredo（2001:0000::/32）与 6to4（2002::/16），防止借助过渡地址绕过 IPv4 SSRF 拦截。
            let is_v4_compat = seg[0] == 0
                && seg[1] == 0
                && seg[2] == 0
                && seg[3] == 0
                && seg[4] == 0
                && seg[5] == 0;
            let is_nat64 = seg[0] == 0x0064
                && seg[1] == 0xff9b
                && seg[2] == 0
                && seg[3] == 0
                && seg[4] == 0
                && seg[5] == 0;
            let is_local_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001;
            let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
            let is_6to4 = seg[0] == 0x2002;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || is_v4_compat
                || is_nat64
                || is_local_nat64
                || is_teredo
                || is_6to4
        }
    }
}

/// 读取必需非空字符串参数。
pub fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("缺少必需参数 `{key}`"))
}

/// 读取可选非空字符串参数。
pub fn opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// 读取可选布尔参数。
pub fn opt_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// 读取可选无符号整数参数（兼容 JSON 整数与数字字符串）。
pub fn opt_u64(args: &Value, key: &str, default: u64) -> u64 {
    match args.get(key) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse::<u64>().unwrap_or(default),
        _ => default,
    }
}

/// 读取可选字符串数组。
pub fn opt_str_vec(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 创建私密目录并在 Unix 上收紧为 `0o700`。
pub fn ensure_private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("创建目录 {} 失败: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("设置目录权限 {} 失败: {e}", path.display()))?;
    }
    Ok(())
}

/// 原子写文件（同目录临时文件 + flush + sync_all + rename）。
pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write_bytes_inner(path, bytes, false)
}

/// 原子写敏感文件（Unix 上创建临时文件时即设 `0o600`，避免先写后 chmod 竞态）。
pub fn atomic_write_bytes_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write_bytes_inner(path, bytes, true)
}

fn atomic_write_bytes_inner(path: &Path, bytes: &[u8], private_mode: bool) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录 {} 失败: {e}", parent.display()))?;
    }
    let fname = path
        .file_name()
        .map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned());
    let tmp = path.with_file_name(format!(".{fname}.{}.tmp", uuid::Uuid::new_v4()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private_mode;
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("创建临时文件 {} 失败: {e}", tmp.display()))?;
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    if let Err(err) = file
        .write_all(bytes)
        .and_then(|_| file.flush())
        .and_then(|_| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入 {} 失败: {err}", path.display()));
    }
    drop(file);
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("原子替换 {} 失败: {err}", path.display()));
    }
    Ok(())
}

/// 将二维表格渲染为紧凑 Markdown 表格（自动转义竖线与换行）。
pub fn format_markdown_table(headers: &[String], rows: &[Vec<String>], max_rows: usize) -> String {
    if headers.is_empty() {
        return "_（空表）_".to_string();
    }
    let esc = |s: &str| s.replace('|', "\\|").replace(['\r', '\n'], " ");
    let mut out = String::new();
    out.push('|');
    for h in headers {
        out.push(' ');
        out.push_str(&esc(h));
        out.push_str(" |");
    }
    out.push('\n');
    out.push('|');
    for _ in headers {
        out.push_str(" --- |");
    }
    out.push('\n');
    let take_n = rows.len().min(max_rows);
    for row in rows.iter().take(take_n) {
        out.push('|');
        for i in 0..headers.len() {
            let cell = row.get(i).map_or("", String::as_str);
            out.push(' ');
            out.push_str(&esc(cell));
            out.push_str(" |");
        }
        out.push('\n');
    }
    if rows.len() > take_n {
        out.push_str(&format!(
            "\n_已截断展示前 {take_n} 行（共 {} 行）_\n",
            rows.len()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn tool_annotations_and_truncation_work() {
        let ro = readonly_tool("t1", "desc", json!({"type": "object"}));
        assert_eq!(ro["annotations"]["readOnlyHint"], json!(true));
        let rw = mutating_tool("t2", "desc", json!({"type": "object"}), true);
        assert_eq!(rw["annotations"]["readOnlyHint"], json!(false));
        assert_eq!(rw["annotations"]["destructiveHint"], json!(true));

        let huge = "a".repeat(MAX_OUTPUT_BYTES + 1024);
        let res = ok_text(huge);
        assert_eq!(res["isError"], json!(false));
        let txt = res["content"][0]["text"].as_str().unwrap();
        assert!(txt.contains("输出已截断"));
        assert!(txt.len() <= MAX_OUTPUT_BYTES + 256);
    }

    #[test]
    fn fail_open_hook_returns_allow_on_panic() {
        let out = run_fail_open(|| -> Value { panic!("boom") });
        assert_eq!(out, json!({ "decision": "allow" }));
        // 正常返回的决策原样透传
        assert_eq!(
            run_fail_open(|| json!({ "decision": "inject", "content": "x" })),
            json!({ "decision": "inject", "content": "x" })
        );
        let guarded_panic = run_hook_guarded(
            || -> Value { panic!("boom") },
            || json!({ "decision": "deny", "reason": "panic" }),
        );
        assert_eq!(
            guarded_panic,
            json!({ "decision": "deny", "reason": "panic" })
        );
        assert_eq!(
            run_hook_guarded(
                || json!({ "decision": "ask", "reason": "ok" }),
                || json!({ "decision": "deny" }),
            ),
            json!({ "decision": "ask", "reason": "ok" })
        );
    }

    #[test]
    fn atomic_write_and_markdown_table_work() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("nested/out.txt");
        atomic_write_bytes(&target, b"hello").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"hello");

        let md = format_markdown_table(
            &["col|1".into(), "col2".into()],
            &[vec!["a\nb".into(), "1".into()]],
            10,
        );
        assert!(md.contains("col\\|1"));
        assert!(md.contains("a b"));
    }

    #[test]
    fn resolve_path_rejects_escape_when_workspace_only() {
        let err = resolve_path("/etc/passwd", true).unwrap_err();
        assert!(err.contains("超出当前工作区"));
    }

    #[test]
    fn resolve_path_rejects_relative_dot_from_root_or_home() {
        let home = PathBuf::from("/Users/demo");
        let root_err = resolve_path_with_base(".", false, Path::new("/"), Some(&home)).unwrap_err();
        assert!(root_err.contains("拒绝解析相对路径"));

        let home_err = resolve_path_with_base("src", false, Path::new("/Users/demo"), Some(&home))
            .unwrap_err();
        assert!(home_err.contains("拒绝解析相对路径"));

        let ok = resolve_path_with_base("src", false, Path::new("/Users/demo/repo"), Some(&home))
            .unwrap();
        assert_eq!(ok, PathBuf::from("/Users/demo/repo/src"));
    }

    #[test]
    fn restricted_ip_and_hostname_checks_cover_edge_cases() {
        assert!(is_restricted_ip("127.0.0.1".parse().unwrap()));
        assert!(is_restricted_ip("0.1.2.3".parse().unwrap()));
        assert!(is_restricted_ip("169.254.169.254".parse().unwrap()));
        assert!(is_restricted_ip("100.64.0.1".parse().unwrap()));
        assert!(is_restricted_ip("198.18.0.1".parse().unwrap()));
        assert!(is_restricted_ip("192.0.2.1".parse().unwrap()));
        assert!(is_restricted_ip("198.51.100.1".parse().unwrap()));
        assert!(is_restricted_ip("203.0.113.1".parse().unwrap()));
        assert!(is_restricted_ip("240.0.0.1".parse().unwrap()));
        assert!(is_restricted_ip("224.0.0.1".parse().unwrap()));
        assert!(is_restricted_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_restricted_ip("::ffff:169.254.169.254".parse().unwrap()));
        assert!(is_restricted_ip("64:ff9b::127.0.0.1".parse().unwrap()));
        assert!(is_restricted_ip("2002:7f00:0001::".parse().unwrap()));
        assert!(!is_restricted_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_restricted_ip("8.8.8.8".parse().unwrap()));

        assert!(is_blocked_hostname("localhost"));
        assert!(is_blocked_hostname("localhost."));
        assert!(is_blocked_hostname(" foo.LOCALHOST. "));
        assert!(is_blocked_hostname("db.internal"));
        assert!(is_blocked_hostname("printer.local."));
        assert!(!is_blocked_hostname("example.com"));

        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secrex"));
        assert!(!constant_time_eq(b"secret", b"short"));
    }

    #[test]
    fn bounded_line_and_body_chunk_helpers_enforce_limits() {
        let mut cursor = io::Cursor::new(b"12345678\nok\n");
        assert!(matches!(
            read_bounded_line(&mut cursor, 5).unwrap(),
            LineRead::TooLong
        ));
        assert!(matches!(
            read_bounded_line(&mut cursor, 5).unwrap(),
            LineRead::Line(s) if s == "ok"
        ));
        assert!(matches!(
            read_bounded_line(&mut cursor, 5).unwrap(),
            LineRead::Eof
        ));

        let mut buf = Vec::new();
        assert!(!append_body_chunk_bounded(&mut buf, b"abc", 5, false).unwrap());
        assert!(append_body_chunk_bounded(&mut buf, b"def", 5, false).unwrap());
        assert_eq!(buf, b"abcde");

        let mut strict = Vec::new();
        assert!(append_body_chunk_bounded(&mut strict, b"123456", 5, true).is_err());
    }

    #[test]
    fn resolve_path_returns_canonical_and_blocks_symlink_escape() {
        let ws = TempDir::new().unwrap();
        let nested = ws.path().join("sub").join("app.db");
        let ok = resolve_path_with_base(nested.to_str().unwrap(), true, ws.path(), None).unwrap();
        let ws_canon = strip_verbatim_prefix(&ws.path().canonicalize().unwrap());
        assert_eq!(ok, ws_canon.join("sub").join("app.db"));

        let escape = ws
            .path()
            .join("sub")
            .join("..")
            .join("..")
            .join("outside.db");
        let err =
            resolve_path_with_base(escape.to_str().unwrap(), true, ws.path(), None).unwrap_err();
        assert!(err.contains("超出当前工作区"), "{err}");

        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\D:\a\ws")),
            PathBuf::from(r"D:\a\ws")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\srv\share\dir")),
            PathBuf::from(r"\\srv\share\dir")
        );

        #[cfg(unix)]
        {
            let outside = TempDir::new().unwrap();
            let link = ws.path().join("escape-link");
            std::os::unix::fs::symlink(outside.path(), &link).unwrap();
            let evil = link.join("new-file.db");
            let sym_err =
                resolve_path_with_base(evil.to_str().unwrap(), true, ws.path(), None).unwrap_err();
            assert!(sym_err.contains("超出当前工作区"), "{sym_err}");

            // 悬空软链指向工作区外部不存在的文件也必须被拦截。
            let dangling = ws.path().join("dangling-escape");
            std::os::unix::fs::symlink(outside.path().join("missing.txt"), &dangling).unwrap();
            let dangle_err =
                resolve_path_with_base(dangling.to_str().unwrap(), true, ws.path(), None)
                    .unwrap_err();
            assert!(dangle_err.contains("超出当前工作区"), "{dangle_err}");

            // 循环软链必须返回明确错误而非死循环。
            let cyc_a = ws.path().join("cyc_a");
            let cyc_b = ws.path().join("cyc_b");
            std::os::unix::fs::symlink(&cyc_b, &cyc_a).unwrap();
            std::os::unix::fs::symlink(&cyc_a, &cyc_b).unwrap();
            let cyc_err = canonicalize_with_ancestor(&cyc_a).unwrap_err();
            assert!(
                cyc_err.contains("循环软链") || cyc_err.contains("上限"),
                "{cyc_err}"
            );

            let sub = ws.path().join("real");
            std::fs::create_dir_all(&sub).unwrap();
            let alias = ws.path().join("alias");
            std::os::unix::fs::symlink(&sub, &alias).unwrap();
            let f = sub.join("ok.txt");
            std::fs::write(&f, b"hi").unwrap();
            let resolved = resolve_path_with_base(
                alias.join("ok.txt").to_str().unwrap(),
                true,
                ws.path(),
                None,
            )
            .unwrap();
            assert_eq!(resolved, f.canonicalize().unwrap());
        }
    }

    #[cfg(unix)]
    #[test]
    fn private_dir_and_atomic_write_use_strict_modes() {
        use std::os::unix::fs::PermissionsExt;
        let root = TempDir::new().unwrap();
        let priv_dir = root.path().join("vault");
        ensure_private_dir(&priv_dir).unwrap();
        assert_eq!(
            std::fs::metadata(&priv_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let secret = priv_dir.join("config.toml");
        atomic_write_bytes_private(&secret, b"token=abc").unwrap();
        assert_eq!(
            std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn restricted_ip_blocks_v4_compat_teredo_and_local_nat64() {
        for ip in [
            "::169.254.169.254",
            "2001:0000:4136:e378:8000:63bf:3fff:fdd2",
            "64:ff9b:1::127.0.0.1",
            "64:ff9b::10.0.0.1",
        ] {
            let parsed: IpAddr = ip.parse().unwrap();
            assert!(is_restricted_ip(parsed), "应拦截受限 IPv6 过渡地址: {ip}");
        }
        assert!(!is_restricted_ip(
            "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
        ));
    }
}
