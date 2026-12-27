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

/// 并发写入 stdin 并在超时与字节上限内排空 stdout/stderr，避免管道写满死锁或输出 OOM。
pub(crate) async fn run_child_with_stdin_bounded<F, Fut>(
    child: &mut tokio::process::Child,
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
    timeout_msg: &str,
    write_stdin: F,
) -> Result<(Option<String>, std::process::ExitStatus, Vec<u8>, Vec<u8>), String>
where
    F: FnOnce(tokio::process::ChildStdin) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let stdin_pipe = child.stdin.take();
    let write_fut = async move {
        if let Some(stdin) = stdin_pipe {
            tokio::time::timeout(timeout, write_stdin(stdin))
                .await
                .unwrap_or_else(|_| Err(timeout_msg.to_string()))
                .err()
        } else {
            None
        }
    };
    let (write_err, run_res) = tokio::join!(
        write_fut,
        run_child_bounded(child, timeout, max_stdout, max_stderr, timeout_msg),
    );
    let (status, stdout, stderr) = run_res?;
    Ok((write_err, status, stdout, stderr))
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
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    let (write_err, status, stdout, stderr) = run_child_with_stdin_bounded(
        &mut child,
        timeout,
        MAX_REMOTE_CMD_STDOUT,
        MAX_REMOTE_CMD_STDERR,
        "远端工作区命令执行超时",
        |mut stdin| async move {
            if let Some(bytes) = stdin_bytes {
                stdin
                    .write_all(bytes)
                    .await
                    .map_err(|e| format!("写入远端标准输入失败: {e}"))?;
                let _ = stdin.shutdown().await;
            }
            Ok(())
        },
    )
    .await?;
    drop(guard);
    if !status.success()
        && stderr.is_empty()
        && let Some(we) = write_err
    {
        return Err(we);
    }
    Ok(RemoteCmdOutput {
        code: status.code(),
        success: status.success(),
        stdout,
        stderr,
    })
}
