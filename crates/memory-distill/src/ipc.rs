//! 轻量级本机 IPC：供 `zhuye-memory-distill-hook` 在 300ms 内将 `TurnSettled` 事件投递给常驻 MCP Server。
//!
//! 隔离与并发设计：
//! - 端点登记目录位于 `<user_data_dir>/run/memory-distill-endpoints/<pid>.json`，每个运行中的
//!   `zhuye-memory-distill-server` 只管理并清理自己的 PID 文件与套接字，避免并发会话互相踩踏；
//! - Unix 平台使用 `0600` 权限的 Unix Domain Socket；非 Unix（Windows）回环监听 `127.0.0.1:0`
//!   并携带随机 32 字节 Hex Bearer Token；
//! - 协议为单行 JSON 往返，客户端采用纯 `std` 阻塞 I/O + 严格短超时，Hook 二进制无需启动 tokio。

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// 单条 IPC 请求/响应最大字节数（64 KiB），防止畸形大行打爆内存。
const MAX_IPC_LINE: usize = 64 * 1024;
/// 服务端单连接读写超时，避免慢客户端阻塞 accept 循环。
const SERVER_RW_TIMEOUT: Duration = Duration::from_millis(500);
/// Hook 投递总预算，必须严格小于 `plugins/memory-distill/hooks/hooks.json` 的 2s 超时。
const MAX_HOOK_IPC_BUDGET: Duration = Duration::from_millis(1500);

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
#[cfg(not(unix))]
use uuid::Uuid;

use crate::DistillError;

/// Hook 投递给常驻 Server 的回合沉淀请求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TurnSettledIpcRequest {
    #[serde(default)]
    pub token: Option<String>,
    pub session_id: String,
    pub turn_id: String,
    pub workspace: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub tool_calls: u32,
}

/// 常驻 Server 回给 Hook 的即时确认响应。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TurnSettledIpcAck {
    pub accepted: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EndpointTransport {
    Unix { socket_path: PathBuf },
    Tcp { addr: String, token: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EndpointMeta {
    pid: u32,
    workspace: String,
    transport: EndpointTransport,
    started_at: String,
}

/// 常驻 Server 持有的 IPC 监听句柄（Drop 时停止监听并清理本实例端点文件）。
pub struct IpcServerHandle {
    meta_path: PathBuf,
    socket_path: Option<PathBuf>,
    transport: EndpointTransport,
    shutdown: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for IpcServerHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        // 发起一次空连接唤醒阻塞在 accept() 的工作线程，确保测试和进程退出瞬间收口。
        match &self.transport {
            EndpointTransport::Unix { socket_path } => {
                #[cfg(unix)]
                let _ = std::os::unix::net::UnixStream::connect(socket_path);
                #[cfg(not(unix))]
                let _ = socket_path;
            }
            EndpointTransport::Tcp { addr, .. } => {
                if let Ok(parsed) = addr.parse() {
                    let _ =
                        std::net::TcpStream::connect_timeout(&parsed, Duration::from_millis(50));
                }
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.meta_path);
        if let Some(sock) = &self.socket_path {
            let _ = std::fs::remove_file(sock);
        }
    }
}

/// 返回端点登记目录 `<user_data_dir>/run/memory-distill-endpoints`。
pub fn endpoints_dir(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("run").join("memory-distill-endpoints")
}

fn strip_verbatim_prefix(raw: &str) -> &str {
    raw.strip_prefix(r"\\?\").unwrap_or(raw)
}

fn normalize_workspace_str(workspace: &Path) -> String {
    let resolved = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let text = resolved.to_string_lossy();
    // 修复原因/依据：Windows `canonicalize()` 返回 `\\?\C:\...` 前缀，而 Hook 上下文往往携带
    // `C:\...` 普通路径（或反之），统一剥离 `\\?\` 确保双端工作区精确匹配命中。
    strip_verbatim_prefix(&text).to_string()
}

/// 启动本机 IPC 监听器并把合法 `TurnSettledIpcRequest` 非阻塞推入 `queue_tx`。
pub fn start_ipc_server(
    user_data_dir: &Path,
    workspace: &Path,
    queue_tx: mpsc::Sender<TurnSettledIpcRequest>,
) -> Result<IpcServerHandle, DistillError> {
    let dir = endpoints_dir(user_data_dir);
    // 修复原因/依据：确保端点目录及 Unix socket 父目录在创建时即收紧为 0o700，消除 bind 后 chmod 前的竞态窗口。
    zhuye_plugin_mcp::ensure_private_dir(&dir).map_err(DistillError::Ipc)?;
    let pid = std::process::id();
    let meta_path = dir.join(format!("{pid}.json"));
    let ws_canon = normalize_workspace_str(workspace);
    let shutdown = Arc::new(AtomicBool::new(false));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;

        let socket_path = resolve_unix_socket_path(&dir, user_data_dir, pid)?;
        if socket_path.exists() {
            let _ = std::fs::remove_file(&socket_path);
        }
        let listener = UnixListener::bind(&socket_path)?;
        std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))?;

        let transport = EndpointTransport::Unix {
            socket_path: socket_path.clone(),
        };
        let meta = EndpointMeta {
            pid,
            workspace: ws_canon,
            transport: transport.clone(),
            started_at: Utc::now().to_rfc3339(),
        };
        write_meta_file(&meta_path, &meta)?;

        let stop_flag = Arc::clone(&shutdown);
        let thread = std::thread::Builder::new()
            .name("zhuye-distill-ipc".to_string())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        let _ = stream.set_read_timeout(Some(SERVER_RW_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(SERVER_RW_TIMEOUT));
                        handle_stream(stream, None, &queue_tx);
                    }
                }
            })
            .map_err(DistillError::Io)?;

        Ok(IpcServerHandle {
            meta_path,
            socket_path: Some(socket_path),
            transport,
            shutdown,
            thread: Some(thread),
        })
    }

    #[cfg(not(unix))]
    {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?.to_string();
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let transport = EndpointTransport::Tcp {
            addr: addr.clone(),
            token: token.clone(),
        };
        let meta = EndpointMeta {
            pid,
            workspace: ws_canon,
            transport: transport.clone(),
            started_at: Utc::now().to_rfc3339(),
        };
        write_meta_file(&meta_path, &meta)?;

        let stop_flag = Arc::clone(&shutdown);
        let thread = std::thread::Builder::new()
            .name("zhuye-distill-ipc".to_string())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        let _ = stream.set_read_timeout(Some(SERVER_RW_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(SERVER_RW_TIMEOUT));
                        handle_stream(stream, Some(&token), &queue_tx);
                    }
                }
            })
            .map_err(DistillError::Io)?;

        Ok(IpcServerHandle {
            meta_path,
            socket_path: None,
            transport,
            shutdown,
            thread: Some(thread),
        })
    }
}

fn write_meta_file(path: &Path, meta: &EndpointMeta) -> Result<(), DistillError> {
    let json = serde_json::to_string(meta)
        .map_err(|e| DistillError::Ipc(format!("序列化 IPC 端点失败: {e}")))?;
    // 修复原因/依据：临时文件创建即设 0o600，消除先写后 chmod 竞态。
    zhuye_plugin_mcp::atomic_write_bytes_private(path, json.as_bytes())
        .map_err(DistillError::Ipc)?;
    Ok(())
}

/// 解析 Unix socket 路径；若端点目录路径过长逼近 `SUN_LEN`（macOS 104 / Linux 108），
/// 依次回退至 `temp_dir()` 与 POSIX `/tmp` 下经 `0o700` 收紧的哈希隔离短目录，
/// 防止 CI E2E 沙箱同时重定向 `ZHUYE_HOME` 与 `TMPDIR` 到深层目录时 bind 失败。
#[cfg(unix)]
fn resolve_unix_socket_path(
    ep_dir: &Path,
    user_data_dir: &Path,
    pid: u32,
) -> Result<PathBuf, DistillError> {
    resolve_unix_socket_path_with(ep_dir, user_data_dir, &std::env::temp_dir(), pid)
}

#[cfg(unix)]
fn resolve_unix_socket_path_with(
    ep_dir: &Path,
    user_data_dir: &Path,
    tmp_dir: &Path,
    pid: u32,
) -> Result<PathBuf, DistillError> {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;

    const MAX_UNIX_SOCK_BYTES: usize = 100;
    let direct = ep_dir.join(format!("m-{pid}.sock"));
    if direct.as_os_str().as_bytes().len() <= MAX_UNIX_SOCK_BYTES {
        return Ok(direct);
    }

    let hash = Sha256::digest(user_data_dir.as_os_str().as_bytes());
    let tag: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
    for base in [tmp_dir, Path::new("/tmp")] {
        let short_dir = base.join(format!("zmd-{tag}"));
        let candidate = short_dir.join(format!("m-{pid}.sock"));
        if candidate.as_os_str().as_bytes().len() <= MAX_UNIX_SOCK_BYTES {
            zhuye_plugin_mcp::ensure_private_dir(&short_dir).map_err(DistillError::Ipc)?;
            return Ok(candidate);
        }
    }

    Err(DistillError::Ipc(format!(
        "Unix socket 路径超过 SUN_LEN 预算: {}",
        direct.display()
    )))
}

fn handle_stream<S: std::io::Read + std::io::Write>(
    stream: S,
    expected_token: Option<&str>,
    queue_tx: &mpsc::Sender<TurnSettledIpcRequest>,
) {
    let mut reader = BufReader::new(stream).take((MAX_IPC_LINE + 1) as u64);
    let mut line = String::new();
    let read_res = reader.read_line(&mut line);
    let mut inner = reader.into_inner().into_inner();
    if read_res.is_err() || line.trim().is_empty() {
        return;
    }
    if line.len() > MAX_IPC_LINE {
        let ack = TurnSettledIpcAck {
            accepted: false,
            reason: Some("payload_too_large".into()),
        };
        if let Ok(resp) = serde_json::to_string(&ack) {
            let _ = writeln!(inner, "{resp}");
            let _ = inner.flush();
        }
        return;
    }
    let ack = match serde_json::from_str::<TurnSettledIpcRequest>(line.trim()) {
        Ok(req) => {
            if let Some(expected) = expected_token
                && !req.token.as_deref().is_some_and(|got| {
                    zhuye_plugin_mcp::constant_time_eq(got.as_bytes(), expected.as_bytes())
                })
            {
                TurnSettledIpcAck {
                    accepted: false,
                    reason: Some("unauthorized".into()),
                }
            } else {
                match queue_tx.try_send(req) {
                    Ok(()) => TurnSettledIpcAck {
                        accepted: true,
                        reason: None,
                    },
                    Err(mpsc::error::TrySendError::Full(_)) => TurnSettledIpcAck {
                        accepted: false,
                        reason: Some("queue_full".into()),
                    },
                    Err(mpsc::error::TrySendError::Closed(_)) => TurnSettledIpcAck {
                        accepted: false,
                        reason: Some("queue_closed".into()),
                    },
                }
            }
        }
        Err(e) => TurnSettledIpcAck {
            accepted: false,
            reason: Some(format!("invalid_payload: {e}")),
        },
    };
    if let Ok(resp) = serde_json::to_string(&ack) {
        let _ = writeln!(inner, "{resp}");
        let _ = inner.flush();
    }
}

/// 供轻量 Hook 二进制调用：在超时限制内发现存活的常驻 Server 并投递请求。
///
/// 发现失效 PID 文件时顺手清理，避免残留文件累积。
pub fn send_turn_settled(
    user_data_dir: &Path,
    req: &TurnSettledIpcRequest,
    timeout: Duration,
) -> Result<TurnSettledIpcAck, String> {
    // 所有候选端点共享同一截止时间，确保 Hook 总耗时严格低于 `hooks.json` 的 2s 超时。
    let deadline = Instant::now() + timeout.min(MAX_HOOK_IPC_BUDGET);
    let dir = endpoints_dir(user_data_dir);
    let entries = std::fs::read_dir(&dir)
        .map_err(|e| format!("无法读取 IPC 端点目录 {}: {e}", dir.display()))?;

    let ws_canon = normalize_workspace_str(Path::new(&req.workspace));

    let mut candidates: Vec<(PathBuf, EndpointMeta)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<EndpointMeta>(&raw) else {
            continue;
        };
        let ws_match = meta.workspace == ws_canon || meta.workspace == req.workspace;
        // 修复原因/依据：仅向工作区精确匹配的端点投递，严禁跨工作区回退串流记忆。
        if !ws_match {
            continue;
        }
        candidates.push((path, meta));
    }

    // 匹配端点按启动时间倒序。
    candidates.sort_by(|a, b| b.1.started_at.cmp(&a.1.started_at));

    if candidates.is_empty() {
        return Err("未找到匹配当前工作区的运行中 memory-distill 常驻服务".into());
    }

    let mut last_err = String::new();
    for (meta_path, meta) in candidates {
        let now = Instant::now();
        if now >= deadline {
            last_err = "已超出 memory-distill Hook IPC 总超时预算".into();
            break;
        }
        let remaining = deadline - now;
        let mut outgoing = req.clone();
        if let EndpointTransport::Tcp { ref token, .. } = meta.transport {
            outgoing.token = Some(token.clone());
        }
        match send_to_endpoint(&meta.transport, &outgoing, remaining) {
            Ok(ack) => return Ok(ack),
            Err(SendAttemptError::DeadEndpoint(msg)) => {
                // 清理已退出进程留下的僵尸端点元数据（若同 PID socket 存在也一并移除）。
                let _ = std::fs::remove_file(&meta_path);
                if let EndpointTransport::Unix { socket_path } = &meta.transport {
                    let _ = std::fs::remove_file(socket_path);
                }
                last_err = msg;
            }
            Err(SendAttemptError::Other(msg)) => {
                last_err = msg;
            }
        }
    }
    Err(last_err)
}

enum SendAttemptError {
    DeadEndpoint(String),
    Other(String),
}

fn send_to_endpoint(
    transport: &EndpointTransport,
    req: &TurnSettledIpcRequest,
    timeout: Duration,
) -> Result<TurnSettledIpcAck, SendAttemptError> {
    let payload = serde_json::to_string(req)
        .map_err(|e| SendAttemptError::Other(format!("序列化请求失败: {e}")))?;

    match transport {
        EndpointTransport::Unix { socket_path } => {
            #[cfg(unix)]
            {
                use std::os::unix::net::UnixStream;
                let stream = UnixStream::connect(socket_path).map_err(|e| {
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                    ) {
                        SendAttemptError::DeadEndpoint(format!("unix socket 已失效: {e}"))
                    } else {
                        SendAttemptError::Other(format!("连接 unix socket 失败: {e}"))
                    }
                })?;
                let _ = stream.set_read_timeout(Some(timeout));
                let _ = stream.set_write_timeout(Some(timeout));
                roundtrip_line(stream, &payload)
            }
            #[cfg(not(unix))]
            {
                let _ = socket_path;
                Err(SendAttemptError::Other("当前平台不支持 Unix socket".into()))
            }
        }
        EndpointTransport::Tcp { addr, .. } => {
            let parsed = addr
                .parse()
                .map_err(|e| SendAttemptError::Other(format!("非法回环地址 {addr}: {e}")))?;
            let stream = std::net::TcpStream::connect_timeout(&parsed, timeout).map_err(|e| {
                if e.kind() == std::io::ErrorKind::ConnectionRefused {
                    SendAttemptError::DeadEndpoint(format!("TCP 回环端点已失效: {e}"))
                } else {
                    SendAttemptError::Other(format!("连接回环端点失败: {e}"))
                }
            })?;
            let _ = stream.set_read_timeout(Some(timeout));
            let _ = stream.set_write_timeout(Some(timeout));
            roundtrip_line(stream, &payload)
        }
    }
}

fn roundtrip_line<S: std::io::Read + std::io::Write>(
    mut stream: S,
    payload: &str,
) -> Result<TurnSettledIpcAck, SendAttemptError> {
    writeln!(stream, "{payload}")
        .and_then(|()| stream.flush())
        .map_err(|e| SendAttemptError::Other(format!("发送 IPC 请求失败: {e}")))?;
    let mut reader = BufReader::new(stream).take((MAX_IPC_LINE + 1) as u64);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| SendAttemptError::Other(format!("读取 IPC 响应失败: {e}")))?;
    if resp_line.len() > MAX_IPC_LINE {
        return Err(SendAttemptError::Other("IPC 响应超过最大字节上限".into()));
    }
    serde_json::from_str::<TurnSettledIpcAck>(resp_line.trim())
        .map_err(|e| SendAttemptError::Other(format!("解析 IPC 响应失败: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_roundtrip_delivers_request_and_cleans_up_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("home");
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();

        let (tx, mut rx) = mpsc::channel(8);
        let handle = start_ipc_server(&data, &ws, tx).unwrap();

        let req = TurnSettledIpcRequest {
            token: None,
            session_id: "sess-1".into(),
            turn_id: "turn-9".into(),
            workspace: ws.display().to_string(),
            summary: "记住打包命令".into(),
            tool_calls: 2,
        };
        let ack = send_turn_settled(&data, &req, Duration::from_millis(500)).unwrap();
        assert!(ack.accepted);

        let received = rx.try_recv().unwrap();
        assert_eq!(received.session_id, "sess-1");
        assert_eq!(received.turn_id, "turn-9");

        let meta_path = handle.meta_path.clone();
        drop(handle);
        assert!(!meta_path.exists(), "退出时应清理 PID 元数据文件");

        // 服务停止后再次投递应清理残余并返回明确错误。
        assert!(send_turn_settled(&data, &req, Duration::from_millis(200)).is_err());
    }

    #[test]
    fn strip_verbatim_prefix_normalizes_windows_unc_paths() {
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\repo\ws"), r"C:\repo\ws");
        assert_eq!(strip_verbatim_prefix("/Users/alice/ws"), "/Users/alice/ws");
    }

    #[test]
    fn ipc_never_routes_to_mismatched_workspace_and_secures_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("home");
        let ws_a = tmp.path().join("ws-a");
        let ws_b = tmp.path().join("ws-b");
        std::fs::create_dir_all(&ws_a).unwrap();
        std::fs::create_dir_all(&ws_b).unwrap();

        let (tx, mut rx) = mpsc::channel(8);
        let _handle = start_ipc_server(&data, &ws_a, tx).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(endpoints_dir(&data))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }

        let wrong_ws_req = TurnSettledIpcRequest {
            token: None,
            session_id: "sess-b".into(),
            turn_id: "turn-1".into(),
            workspace: ws_b.display().to_string(),
            summary: "不应串流到 ws-a".into(),
            tool_calls: 1,
        };
        assert!(send_turn_settled(&data, &wrong_ws_req, Duration::from_millis(300)).is_err());
        assert!(rx.try_recv().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn ipc_long_user_data_dir_avoids_sun_len() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        // 构造超过 Linux 108 / macOS 104 字节 SUN_LEN 的深层目录，模拟 CI E2E 路径。
        let deep = tmp.path().join("a".repeat(60)).join("b".repeat(60));
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(&ws).unwrap();

        let (tx, mut rx) = mpsc::channel(8);
        let handle = start_ipc_server(&deep, &ws, tx).expect("长路径下应回退短目录启动成功");
        let sock_parent = handle.socket_path.as_ref().unwrap().parent().unwrap();
        assert_eq!(
            std::fs::metadata(sock_parent).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let req = TurnSettledIpcRequest {
            token: None,
            session_id: "sess-long".into(),
            turn_id: "turn-long".into(),
            workspace: ws.display().to_string(),
            summary: "长路径 IPC 投递测试".into(),
            tool_calls: 1,
        };
        let ack = send_turn_settled(&deep, &req, Duration::from_secs(2)).expect("长路径应投递成功");
        assert!(ack.accepted);
        assert!(rx.try_recv().is_ok());

        // 模拟 CI 沙箱同时将 TMPDIR 重定向至深层目录：应回退至 /tmp 短目录（使用独立目录避免影响上方活跃 handle）。
        let deep_other = tmp.path().join("o".repeat(60)).join("p".repeat(60));
        let deep_tmp = tmp.path().join("t".repeat(95));
        let sock = resolve_unix_socket_path_with(
            &endpoints_dir(&deep_other),
            &deep_other,
            &deep_tmp,
            123456,
        )
        .expect("超长 TMPDIR 应回退至 /tmp");
        let sock_str = sock.to_string_lossy();
        assert!(sock_str.starts_with("/tmp/zmd-"), "got: {sock_str}");
        assert!(sock_str.len() <= 100, "len={}", sock_str.len());
        if let Some(p) = sock.parent() {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}
