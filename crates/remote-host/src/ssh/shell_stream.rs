//! 非交互 SSH Shell 单命令流式执行（供宿主 `services::shell::run_shell` 调用）。

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;
use zhuye_remote_ipc::{RemoteHost, SidecarPushEvent};

use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{
    effective_path, format_ssh_path_option, known_hosts_path, resolve_ssh_tool,
    validate_ssh_target, validate_ssh_user,
};
use crate::runtime_state::SidecarState;
use crate::win_process::apply_windows_no_window_tokio;

static NEXT_SHELL_GEN: AtomicU64 = AtomicU64::new(1);
static SSH_SHELLS: LazyLock<Mutex<HashMap<String, (u64, CancellationToken)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn parse_shell_target(raw: &str) -> Result<RemoteHost, String> {
    let trimmed = raw.trim();
    let (user, host) = match trimmed.split_once('@') {
        Some((u, h)) => (
            Some(validate_ssh_user(u)?.to_string()),
            validate_ssh_target(h)?,
        ),
        None => (None, validate_ssh_target(trimmed)?),
    };
    Ok(RemoteHost {
        name: host.to_string(),
        host: host.to_string(),
        port: 22,
        user,
        sync_local_models: false,
        ..RemoteHost::default()
    })
}

/// 拼装无交互 SSH 命令参数（强制 `StrictHostKeyChecking=yes`）。
pub fn ssh_shell_argv(host: &str, cmd: &str) -> Result<Vec<String>, String> {
    ssh_shell_argv_with_known_hosts(
        host,
        cmd,
        known_hosts_path().map(|p| p.display().to_string()),
    )
}

fn ssh_shell_argv_with_known_hosts(
    host: &str,
    cmd: &str,
    kh_file: Option<String>,
) -> Result<Vec<String>, String> {
    let host = validate_ssh_target(host)?;
    let bin = resolve_ssh_tool("ssh", None);
    let mut argv = vec![
        bin,
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
        "-o".to_string(),
        "StrictHostKeyChecking=yes".to_string(),
    ];
    if let Some(kh) = kh_file {
        argv.push("-o".to_string());
        argv.push(format_ssh_path_option("UserKnownHostsFile", &kh));
    }
    argv.push(host.to_string());
    argv.push(cmd.to_string());
    Ok(argv)
}

/// 启动 SSH 流式 Shell 命令并将逐行输出/退出事件推回宿主。
pub async fn start_ssh_shell(
    state: &SidecarState,
    id: String,
    host: &str,
    cmd_str: &str,
) -> Result<(), String> {
    let remote = parse_shell_target(host)?;
    let kh = ensure_host_trusted_for_cli(&remote).await?;
    let mut argv = ssh_shell_argv_with_known_hosts(host, cmd_str, kh)?;
    let bin = argv.remove(0);
    let mut command = tokio::process::Command::new(&bin);
    if let Some(path) = effective_path() {
        command.env("PATH", path);
    }
    apply_windows_no_window_tokio(&mut command);
    command
        .kill_on_drop(true)
        .args(&argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("ssh spawn failed: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let generation = NEXT_SHELL_GEN.fetch_add(1, Ordering::Relaxed);
    let cancel = CancellationToken::new();
    // 修复原因/依据：覆盖同名 id 时先取消旧进程，并通过代际号避免旧任务退出误删新会话条目。
    if let Some((_, old_cancel)) = SSH_SHELLS
        .lock()
        .map_err(|e| e.to_string())?
        .insert(id.clone(), (generation, cancel.clone()))
    {
        old_cancel.cancel();
    }

    let state_out = state.clone();
    let id_out = id.clone();
    let mut out_task = tokio::spawn(async move {
        if let Some(so) = stdout {
            let mut lines = BufReader::new(so).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                state_out.push_event(SidecarPushEvent::SshShellOutput {
                    id: id_out.clone(),
                    stream: "stdout".to_string(),
                    data: line,
                });
            }
        }
    });

    let state_err = state.clone();
    let id_err = id.clone();
    let mut err_task = tokio::spawn(async move {
        if let Some(se) = stderr {
            let mut lines = BufReader::new(se).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                state_err.push_event(SidecarPushEvent::SshShellOutput {
                    id: id_err.clone(),
                    stream: "stderr".to_string(),
                    data: line,
                });
            }
        }
    });

    let state_wait = state.clone();
    tokio::spawn(async move {
        let code_data = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_millis(200), child.wait()).await;
                "killed".to_string()
            }
            res = child.wait() => {
                match res {
                    Ok(st) => st.code().map_or_else(|| "killed".into(), |c| c.to_string()),
                    Err(_) => "killed".to_string(),
                }
            }
        };
        // 修复原因/依据：无论正常退出还是被取消，孙进程均可能继承 stdout/stderr 管道，
        // 统一加短超时并在超时后 abort 排空任务，防止任务悬挂与 SSH_SHELLS 泄漏。
        if tokio::time::timeout(Duration::from_millis(250), &mut out_task)
            .await
            .is_err()
        {
            out_task.abort();
        }
        if tokio::time::timeout(Duration::from_millis(250), &mut err_task)
            .await
            .is_err()
        {
            err_task.abort();
        }
        if let Ok(mut map) = SSH_SHELLS.lock()
            && map.get(&id).is_some_and(|(g, _)| *g == generation)
        {
            map.remove(&id);
        }
        state_wait.push_event(SidecarPushEvent::SshShellExited {
            id,
            data: code_data,
        });
    });

    Ok(())
}

/// 终止指定 ID 的运行中 SSH Shell 会话。
pub fn kill_ssh_shell(id: &str) {
    if let Ok(mut map) = SSH_SHELLS.lock()
        && let Some((_, cancel)) = map.remove(id)
    {
        cancel.cancel();
    }
}
