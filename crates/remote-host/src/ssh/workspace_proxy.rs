//! SSH 远程工作区命令执行器（复用 Unix ControlMaster、Windows `CREATE_NO_WINDOW` 与 `known_hosts` 校验）。

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use zhuye_remote_ipc::RemoteHost;

use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{
    SshCommandOpts, prepare_ssh_command_with_opts, run_child_bounded, spawn_error_message,
    unix_control_path,
};

const MAX_REMOTE_CMD_STDOUT: usize = 8 * 1024 * 1024;
const MAX_REMOTE_CMD_STDERR: usize = 256 * 1024;

/// 远端工作区命令执行结果。
pub struct RemoteCmdOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
    pub success: bool,
}

/// 在远程主机执行一次性工作区/Git 脚本。
pub async fn run_remote_ws_cmd(
    host: &RemoteHost,
    password: Option<&str>,
    script: &str,
    stdin_bytes: Option<&[u8]>,
    timeout: Duration,
) -> Result<RemoteCmdOutput, String> {
    let kh = ensure_host_trusted_for_cli(host).await?;
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        control_path: unix_control_path(),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, script, password, opts)?;
    if stdin_bytes.is_none() {
        cmd.stdin(Stdio::null());
    }
    let deadline = tokio::time::Instant::now() + timeout;
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        tokio::time::timeout(remain, stdin.write_all(bytes))
            .await
            .map_err(|_| "写入远端标准输入超时".to_string())?
            .map_err(|e| format!("写入远端标准输入失败: {e}"))?;
        let _ = stdin.shutdown().await;
    }
    let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
    let (status, stdout, stderr) = run_child_bounded(
        &mut child,
        remain,
        MAX_REMOTE_CMD_STDOUT,
        MAX_REMOTE_CMD_STDERR,
        "远端工作区命令执行超时",
    )
    .await?;
    drop(guard);
    Ok(RemoteCmdOutput {
        code: status.code(),
        success: status.success(),
        stdout,
        stderr,
    })
}
