//! 活跃 SSH `zhuye serve` 会话泵、提交、断开与 Rollout 回放读取辅助。

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::{
    AbortReason, ErrorEvent, Event, EventMsg, RolloutRecord, Submission, TurnAbortedEvent, TurnId,
};
use zhuye_remote_ipc::SidecarPushEvent;

use super::sessions::{SshConnState, SshSessionHandle, fetch_remote_rollout_records};
use super::{SshManager, hosts, known_hosts};
use crate::runtime_state::SidecarState;

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_ssh_pumps(
    state: SidecarState,
    sid_str: String,
    host_name: String,
    cwd: String,
    reader: BufReader<ChildStdout>,
    stderr_opt: Option<ChildStderr>,
    handle: Arc<SshSessionHandle>,
    cancel: CancellationToken,
) {
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = stderr_opt {
        let tail_ref = stderr_tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::warn!(target: "zhuye_remote", "{line}");
                let mut guard = tail_ref.lock().await;
                append_stderr_tail(&mut guard, &line);
            }
        });
    }

    tokio::spawn(async move {
        let mut lines = reader.lines();
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                next = lines.next_line() => match next {
                    Ok(Some(line)) if line.trim().is_empty() => continue,
                    Ok(Some(line)) => {
                        let Ok(event) = serde_json::from_str::<Event>(line.trim()) else {
                            continue;
                        };
                        state.push_event(SidecarPushEvent::ScopedRemoteEvent {
                            sid: sid_str.clone(),
                            event: Box::new(event),
                        });
                    }
                    Ok(None) | Err(_) => break,
                }
            }
        }
        if cancel.is_cancelled() {
            return;
        }
        let exit_code = if let Some(p) = handle.process.lock().await.take() {
            let mut ch = p.child.lock().await;
            tokio::time::timeout(Duration::from_millis(250), ch.wait())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|st| st.code())
        } else {
            None
        };
        let tail = stderr_tail.lock().await.trim().to_string();
        let reason = if !tail.is_empty() {
            Some(tail)
        } else {
            exit_code.map(|c| format!("SSH/serve 意外退出（退出码 {c}）"))
        };
        *handle.state.lock() = SshConnState::Disconnected {
            reason: reason.clone(),
            exit_code,
        };
        let msg = reason
            .clone()
            .unwrap_or_else(|| "SSH 连接已断开，可点击重连以 `--resume` 恢复会话".to_string());
        state.push_event(SidecarPushEvent::ScopedRemoteEvent {
            sid: sid_str.clone(),
            event: Box::new(Event::new(
                "",
                EventMsg::TurnAborted(TurnAbortedEvent {
                    turn_id: TurnId::new(),
                    reason: AbortReason::Error {
                        code: "remote_ssh_disconnected".into(),
                        message: msg.clone(),
                    },
                }),
            )),
        });
        state.push_event(SidecarPushEvent::ScopedRemoteEvent {
            sid: sid_str.clone(),
            event: Box::new(Event::new(
                "",
                EventMsg::Error(ErrorEvent {
                    code: "remote_ssh_disconnected".into(),
                    message: msg,
                    details: Some(serde_json::json!({
                        "sid": sid_str,
                        "host": host_name,
                        "cwd": cwd,
                        "exitCode": exit_code,
                    })),
                }),
            )),
        });
    });
}

/// 将 `Submission` 写入活跃 SSH `zhuye serve` stdin（断开态拒绝回落本地）。
pub async fn submit_to_session(
    ssh: &SshManager,
    sid: &str,
    submission: Submission,
) -> Result<(), String> {
    let handle = {
        let g = ssh.inner_lock().await;
        g.sessions.get(sid).cloned()
    }
    .ok_or_else(|| "远程会话不存在或已销毁，请重新连接".to_string())?;
    if !handle.is_connected() {
        let detail = handle
            .disconnect_reason()
            .unwrap_or_else(|| "连接已断开".to_string());
        return Err(format!(
            "远程 SSH 会话已断开（{detail}），请先重连并恢复会话（--resume）后再发送"
        ));
    }
    let proc_h = handle
        .process
        .lock()
        .await
        .clone()
        .ok_or_else(|| "远程 SSH 通道已关闭，请重连恢复".to_string())?;
    let mut line = serde_json::to_string(&submission).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut stdin = proc_h.stdin.lock().await;
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("写入远端失败(会话可能已断开): {e}"))?;
    stdin.flush().await.map_err(|e| e.to_string())
}

/// 断开并清理指定 SSH 会话。
pub async fn disconnect(ssh: &SshManager, sid: &str) -> Result<(), String> {
    let handle = {
        let mut g = ssh.inner_lock().await;
        g.rollout_cache.remove(sid);
        g.sessions.remove(sid)
    }
    .ok_or_else(|| format!("远程会话不存在: {sid}"))?;
    if let Some(proc_h) = handle.process.lock().await.take() {
        proc_h.cancel.cancel();
        let mut child = proc_h.child.lock().await;
        let _ = child.kill().await;
    }
    Ok(())
}

/// 读取已缓存或现场从远端拉取的 Rollout 回放记录。
pub async fn take_or_fetch_records(
    state: &SidecarState,
    ssh: &SshManager,
    sid: &str,
) -> Option<Vec<RolloutRecord>> {
    let (cached, host_opt) = {
        let mut g = ssh.inner_lock().await;
        let cached = g.rollout_cache.remove(sid);
        let host_opt = g.sessions.get(sid).map(|h| h.host_config.clone());
        (cached, host_opt)
    };
    if let Some(recs) = cached {
        return Some(recs);
    }
    let host = host_opt?;
    let pw = hosts::resolve_password(state, &host, None).await;
    let Ok(kh) = known_hosts::ensure_host_trusted_for_cli(&host).await else {
        return Some(Vec::new());
    };
    Some(
        fetch_remote_rollout_records(&host, pw.as_deref(), kh, sid)
            .await
            .unwrap_or_default(),
    )
}

fn append_stderr_tail(guard: &mut String, line: &str) {
    if !guard.is_empty() {
        guard.push('\n');
    }
    guard.push_str(line.trim());
    if guard.len() > 2048 {
        let mut drop_n = guard.len() - 2048;
        // 修复原因/依据：stderr 可能包含中文等 3/4 字节 UTF-8 字符，直接 drain 非边界索引会触发 panic。
        while drop_n < guard.len() && !guard.is_char_boundary(drop_n) {
            drop_n += 1;
        }
        guard.drain(..drop_n);
    }
}

#[cfg(test)]
mod tests {
    use super::append_stderr_tail;

    #[test]
    fn stderr_tail_trims_on_utf8_char_boundary() {
        let mut tail = String::new();
        // 重复多字节中文字符使其总字节数远超 2048，验证不会在字符中间 panic。
        let line = "远端错误".repeat(300);
        append_stderr_tail(&mut tail, &line);
        append_stderr_tail(&mut tail, "x");
        append_stderr_tail(&mut tail, &line);
        assert!(tail.len() <= 2048);
        assert!(tail.ends_with("远端错误"));
    }
}
