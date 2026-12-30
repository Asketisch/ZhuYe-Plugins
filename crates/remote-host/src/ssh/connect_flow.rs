//! SSH 远程 `zhuye serve` 建连、`--resume` 恢复、自动安装升级、事件转发与断线检测。

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex as ParkingMutex;
use tokio::io::BufReader;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::ThreadId;
use zhuye_remote_ipc::{
    RemoteConnectStage, RemoteConnectedSessionDto, RemoteHost, SidecarPushEvent,
    is_cli_version_compatible, parse_cli_version_output,
};

use super::bootstrap_relay::is_zhuye_not_found_error;
use super::session_ops::spawn_ssh_pumps;
pub use super::session_ops::{disconnect, submit_to_session, take_or_fetch_records};
use super::sessions::{
    SshConnState, SshProcess, SshSessionHandle, extract_model_from_events,
    fetch_remote_rollout_records, resolve_remote_cwd, summarize_rollout,
};
use super::transport::{
    REMOTE_PATH_PRELUDE, SshCommandOpts, prepare_ssh_command_with_opts, sh_quote,
    spawn_error_message, unix_control_path,
};
use super::{HANDSHAKE_TIMEOUT, SshManager, askpass, bootstrap, config_sync, known_hosts};
use crate::runtime_state::SidecarState;

/// 构造远端 `zhuye serve` 启动脚本（注入 `~/.local/bin` PATH 前导）。
pub fn build_serve_script(cwd: &str, resume_sid: Option<&str>) -> String {
    match resume_sid {
        Some(rsid) => format!(
            "{REMOTE_PATH_PRELUDE}; exec zhuye serve --cwd {} --resume {}",
            sh_quote(cwd),
            sh_quote(rsid)
        ),
        None => format!(
            "{REMOTE_PATH_PRELUDE}; exec zhuye serve --cwd {}",
            sh_quote(cwd)
        ),
    }
}

fn emit_stage(state: &SidecarState, op_id: Option<&str>, stage: RemoteConnectStage) {
    if let Some(id) = op_id {
        state.push_event(SidecarPushEvent::ConnectProgress {
            op_id: id.to_string(),
            stage,
        });
    }
}

async fn try_collect_early_exit_code(child: &mut tokio::process::Child) -> Option<i32> {
    tokio::time::timeout(Duration::from_millis(200), child.wait())
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|st| st.code())
}

fn should_auto_bootstrap(err: &str, exit_code: Option<i32>) -> bool {
    if is_zhuye_not_found_error(err) {
        return true;
    }
    let lower = err.to_ascii_lowercase();
    exit_code == Some(127)
        && !lower.contains("permission denied")
        && !lower.contains("authentication failed")
}

/// 探测远端 SSH 连通性与 `zhuye --version`。
pub async fn probe_host_with_password(
    host: &RemoteHost,
    password: Option<&str>,
) -> Result<String, String> {
    let kh = known_hosts::ensure_host_trusted_for_cli(host).await?;
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let probe_script = format!("{REMOTE_PATH_PRELUDE}; exec zhuye --version");
    let (mut command, bin, guard) =
        prepare_ssh_command_with_opts(host, &probe_script, password, opts)?;
    command.stdin(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(15), command.output())
        .await
        .map_err(|_| "探测远端主机连通性超时".to_string())?
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "远端不可达或 zhuye 未安装(退出码 {:?}): {}; 确认已配密钥/密码且远端已装 zhuye CLI",
            out.status.code(),
            stderr.trim()
        ));
    }
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if version.is_empty() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "远端探测未返回版本信息(退出码 {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }
    Ok(version)
}

async fn probe_remote_cli_version_if_present(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
) -> Result<Option<String>, String> {
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        control_path: unix_control_path(),
        ..Default::default()
    };
    let script = format!("{REMOTE_PATH_PRELUDE}; zhuye --version");
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, &script, password, opts)?;
    cmd.stdin(Stdio::null());
    let Ok(out_res) = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await else {
        drop(guard);
        return Ok(None);
    };
    drop(guard);
    let out = out_res.map_err(|e| spawn_error_message(&bin, e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(127) || is_zhuye_not_found_error(&stderr) {
            return Err("zhuye: not found".to_string());
        }
        return Ok(None);
    }
    Ok(parse_cli_version_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

/// 建连或 `--resume` 恢复远程 SSH 会话，推送事件并返回会话元数据。
pub async fn connect_or_resume(
    state: &SidecarState,
    ssh: &SshManager,
    host: &RemoteHost,
    cwd: &str,
    password: Option<&str>,
    resume_sid: Option<&str>,
    op_id: Option<&str>,
) -> Result<RemoteConnectedSessionDto, String> {
    emit_stage(state, op_id, RemoteConnectStage::Connecting);
    let kh = known_hosts::ensure_host_trusted_for_cli(host).await?;
    let resolved_cwd = resolve_remote_cwd(host, password, kh.clone(), cwd).await?;
    let clean_resume = match resume_sid.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let tid =
                ThreadId::parse_str(raw).map_err(|_| format!("无效的恢复会话 UUID: {raw}"))?;
            Some(tid.to_string())
        }
        None => None,
    };

    let mut bootstrapped = false;
    if host.auto_upgrade_cli {
        let expected_ver = state.submodule_version();
        match probe_remote_cli_version_if_present(host, password, kh.clone()).await {
            Ok(Some(remote_ver)) if !is_cli_version_compatible(&remote_ver, &expected_ver) => {
                let upgraded_ver = bootstrap::run_upgrade_with_progress(
                    state,
                    host,
                    password,
                    &remote_ver,
                    &expected_ver,
                    op_id,
                )
                .await?;
                bootstrapped = true;
                emit_stage(
                    state,
                    op_id,
                    RemoteConnectStage::InstalledCli {
                        version: upgraded_ver,
                    },
                );
            }
            Err(missing_err) if is_zhuye_not_found_error(&missing_err) => {
                let installed_ver =
                    bootstrap::run_with_progress(state, host, password, op_id).await?;
                bootstrapped = true;
                emit_stage(
                    state,
                    op_id,
                    RemoteConnectStage::InstalledCli {
                        version: installed_ver,
                    },
                );
            }
            _ => {}
        }
    }

    emit_stage(state, op_id, RemoteConnectStage::SyncingConfig);
    if let Err(err) =
        config_sync::sync_local_models_to_remote(state, host, password, kh.clone()).await
    {
        if !bootstrapped && is_zhuye_not_found_error(&err) {
            let installed_ver = bootstrap::run_with_progress(state, host, password, op_id).await?;
            bootstrapped = true;
            emit_stage(
                state,
                op_id,
                RemoteConnectStage::InstalledCli {
                    version: installed_ver,
                },
            );
            emit_stage(state, op_id, RemoteConnectStage::SyncingConfig);
            config_sync::sync_local_models_to_remote(state, host, password, kh.clone()).await?;
        } else {
            return Err(err);
        }
    }

    if let Some(ref rsid) = clean_resume {
        let need_fetch = {
            let g = ssh.inner_lock().await;
            !g.rollout_cache.contains_key(rsid)
        };
        if need_fetch
            && let Ok(recs) = fetch_remote_rollout_records(host, password, kh.clone(), rsid).await
            && !recs.is_empty()
        {
            ssh.inner_lock()
                .await
                .rollout_cache
                .insert(rsid.clone(), recs);
        }
    }

    let script = build_serve_script(&resolved_cwd, clean_resume.as_deref());
    let (child, stdin, reader, stderr_opt, sid_str, pre_events) = loop {
        emit_stage(state, op_id, RemoteConnectStage::StartingServe);
        let opts = SshCommandOpts {
            known_hosts_file: kh.clone(),
            strict_host_key: kh.as_ref().map(|_| "yes"),
            ..Default::default()
        };
        let (mut command, bin, askpass_guard) =
            prepare_ssh_command_with_opts(host, &script, password, opts)?;
        let mut child = command.spawn().map_err(|e| spawn_error_message(&bin, e))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "ssh 子进程无 stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ssh 子进程无 stdout".to_string())?;
        let mut stderr_opt = child.stderr.take();

        let mut reader = BufReader::new(stdout);
        let handshake =
            askpass::read_handshake_session_id(&mut reader, &mut stderr_opt, HANDSHAKE_TIMEOUT)
                .await;
        drop(askpass_guard);
        match handshake {
            Ok((sid_str, pre_events)) => {
                break (child, stdin, reader, stderr_opt, sid_str, pre_events);
            }
            Err(e) => {
                let code = try_collect_early_exit_code(&mut child).await;
                let _ = child.kill().await;
                if !bootstrapped && should_auto_bootstrap(&e, code) {
                    let installed_ver =
                        bootstrap::run_with_progress(state, host, password, op_id).await?;
                    bootstrapped = true;
                    emit_stage(
                        state,
                        op_id,
                        RemoteConnectStage::InstalledCli {
                            version: installed_ver,
                        },
                    );
                    emit_stage(state, op_id, RemoteConnectStage::SyncingConfig);
                    config_sync::sync_local_models_to_remote(state, host, password, kh.clone())
                        .await?;
                    continue;
                }
                return Err(e);
            }
        }
    };

    let cancel = CancellationToken::new();
    let proc_arc = Arc::new(SshProcess {
        child: Mutex::new(child),
        stdin: Mutex::new(stdin),
        cancel: cancel.clone(),
    });
    let (handle, meta_summary) = {
        let mut g = ssh.inner_lock().await;
        let summary = g
            .rollout_cache
            .get(&sid_str)
            .map(|recs| summarize_rollout(recs));
        let h = if let Some(existing) = g.sessions.get(&sid_str).cloned() {
            if let Some(old_proc) = existing.process.lock().await.take() {
                old_proc.cancel.cancel();
                let _ = old_proc.child.lock().await.kill().await;
            }
            *existing.cwd.lock() = resolved_cwd.clone();
            *existing.state.lock() = SshConnState::Connected;
            *existing.process.lock().await = Some(proc_arc);
            existing
        } else {
            let h = Arc::new(SshSessionHandle {
                host_config: host.clone(),
                host: host.name.clone(),
                cwd: ParkingMutex::new(resolved_cwd.clone()),
                state: ParkingMutex::new(SshConnState::Connected),
                process: Mutex::new(Some(proc_arc)),
            });
            g.sessions.insert(sid_str.clone(), h.clone());
            h
        };
        (h, summary)
    };

    let event_model = extract_model_from_events(&pre_events);
    for ev in pre_events {
        state.push_event(SidecarPushEvent::ScopedRemoteEvent {
            sid: sid_str.clone(),
            event: Box::new(ev),
        });
    }

    spawn_ssh_pumps(
        state.clone(),
        sid_str.clone(),
        host.name.clone(),
        resolved_cwd.clone(),
        reader,
        stderr_opt,
        handle,
        cancel,
    );

    Ok(RemoteConnectedSessionDto {
        sid: sid_str,
        host_name: host.name.clone(),
        cwd: resolved_cwd,
        model: if !event_model.is_empty() {
            event_model
        } else {
            meta_summary
                .as_ref()
                .and_then(|s| s.model.clone())
                .unwrap_or_default()
        },
        started_at_rfc3339: meta_summary
            .as_ref()
            .and_then(|s| s.started_at.map(|t| t.to_rfc3339())),
        message_count: meta_summary.as_ref().map_or(0, |s| s.message_count),
        title: meta_summary.and_then(|s| s.title),
        running: false,
    })
}
