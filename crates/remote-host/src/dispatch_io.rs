//! Sidecar 工作区代理、终端 PTY 与原始 SSH 命令分发辅助。

use std::time::Duration;

use zhuye_remote_ipc::{SidecarRequest, SidecarResponse, parse_tailscale_peer_key};

use crate::dispatch::RuntimeContext;
use crate::p2p;
use crate::runtime_state::base64_decode;
use crate::ssh;

pub(super) async fn handle_io_request(
    ctx: RuntimeContext,
    req: SidecarRequest,
) -> Result<SidecarResponse, String> {
    match req {
        SidecarRequest::WorkspaceRpc {
            host_key,
            cwd,
            kind,
        } => {
            let ep = ctx
                .p2p
                .resolve_endpoint(&ctx.state, &host_key)
                .await
                .ok_or_else(|| format!("Tailscale 节点端点未找到或已离线: {host_key}"))?;
            let val = p2p::client::dispatch_workspace_rpc(&ep, &cwd, kind).await?;
            Ok(SidecarResponse::Json(val))
        }
        SidecarRequest::PtyStart {
            host_key,
            cwd,
            id,
            cols,
            rows,
        } => {
            if parse_tailscale_peer_key(&host_key).is_some() {
                let ep = ctx
                    .p2p
                    .resolve_endpoint(&ctx.state, &host_key)
                    .await
                    .ok_or_else(|| format!("Tailscale 节点端点未找到或已离线: {host_key}"))?;
                p2p::pty_client::start_ws_pty(&ctx.state, &ep, &cwd, id, cols, rows).await?;
            } else {
                let entry = ssh::hosts::find_host(&ctx.state, &host_key)?;
                let pw = ssh::hosts::resolve_password(&ctx.state, &entry, None).await;
                ssh::pty::start_ssh_pty(&ctx.state, &entry, pw.as_deref(), &cwd, id, cols, rows)
                    .await?;
            }
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::PtyWrite { id, data_b64 } => {
            if let Some(res) = p2p::pty_client::try_write(&id, data_b64.clone()) {
                res?;
                return Ok(SidecarResponse::Unit);
            }
            let bytes =
                base64_decode(&data_b64).ok_or_else(|| "无效 Base64 PTY 输入".to_string())?;
            if ssh::pty::try_write(&id, &bytes)? {
                return Ok(SidecarResponse::Unit);
            }
            Err(format!("远程终端会话不存在: {id}"))
        }
        SidecarRequest::PtyResize { id, cols, rows } => {
            if let Some(res) = p2p::pty_client::try_resize(&id, cols, rows) {
                res?;
                return Ok(SidecarResponse::Unit);
            }
            if ssh::pty::try_resize(&id, cols, rows)? {
                return Ok(SidecarResponse::Unit);
            }
            Err(format!("远程终端会话不存在: {id}"))
        }
        SidecarRequest::PtyClose { id } => {
            if p2p::pty_client::try_close(&id) || ssh::pty::try_close(&id)? {
                return Ok(SidecarResponse::Unit);
            }
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::SshExecRaw {
            host_name,
            script,
            stdin_bytes,
            timeout_secs,
        } => {
            let entry = ssh::hosts::find_host(&ctx.state, &host_name)?;
            let pw = ssh::hosts::resolve_password(&ctx.state, &entry, None).await;
            let out = ssh::workspace_proxy::run_remote_ws_cmd(
                &entry,
                pw.as_deref(),
                &script,
                stdin_bytes.as_deref(),
                Duration::from_secs(timeout_secs.clamp(1, 300)),
            )
            .await?;
            Ok(SidecarResponse::RawCmdOutput {
                code: out.code,
                success: out.success,
                stdout: out.stdout,
                stderr: out.stderr,
            })
        }
        SidecarRequest::SshShellStart { id, host, cmd } => {
            ssh::shell_stream::start_ssh_shell(&ctx.state, id, &host, &cmd).await?;
            Ok(SidecarResponse::Unit)
        }
        SidecarRequest::SshShellKill { id } => {
            ssh::shell_stream::kill_ssh_shell(&id);
            Ok(SidecarResponse::Unit)
        }
        _ => Err("unreachable non-IO SidecarRequest".to_string()),
    }
}
