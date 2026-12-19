//! Sidecar TCP 双向帧协议循环实现（独立进程与测试内嵌共用）。

use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zhuye_remote_ipc::{
    DEFAULT_DAEMON_PORT, HostPushEvent, HostToRemoteMsg, REMOTE_IPC_PROTOCOL_VERSION, RemoteConfig,
    RemoteToHostMsg, encode_frame, read_frame, write_frame,
};

use crate::dispatch::{RuntimeContext, handle_request};
use crate::runtime_state::SidecarState;
use crate::server;

/// 连接宿主监听地址、完成 Hello/Ready 握手并驱动 RPC/Push/Shutdown 主循环。
pub async fn run_sidecar_client(addr: &str, expected_token: &str) -> Result<(), String> {
    let stream = TcpStream::connect(addr)
        .await
        .map_err(|e| format!("连接宿主 IPC 服务 {addr} 失败: {e}"))?;
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();

    let hello: HostToRemoteMsg = read_frame(&mut reader).await?;
    let (token, protocol_version, submodule_version, zhuye_home, is_isolated, config, accel) =
        match hello {
            HostToRemoteMsg::Hello {
                token,
                protocol_version,
                submodule_version,
                zhuye_home,
                is_isolated,
                config,
                download_accel,
            } => (
                token,
                protocol_version,
                submodule_version,
                zhuye_home,
                is_isolated,
                config,
                download_accel,
            ),
            _ => return Err("握手首帧必须为 Hello".to_string()),
        };

    if !expected_token.is_empty() && token != expected_token {
        return Err("宿主握手令牌校验失败".to_string());
    }
    if protocol_version != REMOTE_IPC_PROTOCOL_VERSION {
        return Err(format!(
            "IPC 协议版本不兼容: host={protocol_version}, sidecar={REMOTE_IPC_PROTOCOL_VERSION}"
        ));
    }

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let state = SidecarState::new();
    state.configure_hello(
        submodule_version,
        zhuye_home,
        is_isolated,
        config.clone(),
        accel,
        out_tx.clone(),
    );
    let ctx = RuntimeContext::new(state.clone());

    let mut bound_port = None;
    if config.auto_start_daemon {
        let target_port = if config.port == 0 {
            DEFAULT_DAEMON_PORT
        } else {
            config.port
        };
        match server::start_global(ctx.state.clone(), ctx.hub.clone(), target_port).await {
            Ok(p) => bound_port = Some(p),
            Err(e) => {
                tracing::warn!(target: "zhuye_remote_host", "自动启动 P2P 服务端口 {target_port} 失败: {e}");
            }
        }
    }

    write_frame(
        &mut writer,
        &RemoteToHostMsg::Ready {
            protocol_version: REMOTE_IPC_PROTOCOL_VERSION,
            sidecar_version: env!("CARGO_PKG_VERSION").to_string(),
            status_port: bound_port,
        },
    )
    .await?;

    let write_task = tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        while let Some(frame_bytes) = out_rx.recv().await {
            if writer.write_all(&frame_bytes).await.is_err() {
                break;
            }
            if writer.flush().await.is_err() {
                break;
            }
        }
    });

    while let Ok(msg) = read_frame::<_, HostToRemoteMsg>(&mut reader).await {
        match msg {
            HostToRemoteMsg::Hello { .. } => {}
            HostToRemoteMsg::UpdateConfig {
                config: new_cfg,
                download_accel: new_accel,
            } => {
                ctx.state.update_config(new_cfg.clone(), new_accel);
                reconcile_daemon_on_config(&ctx, new_cfg).await;
            }
            HostToRemoteMsg::Request { req_id, req } => {
                let ctx_c = ctx.clone();
                let tx_c = out_tx.clone();
                tokio::spawn(async move {
                    let result = handle_request(ctx_c, req).await;
                    let encoded = encode_frame(&RemoteToHostMsg::Response { req_id, result })
                        .or_else(|err| {
                            encode_frame(&RemoteToHostMsg::Response {
                                req_id,
                                result: Err(format!("Sidecar 响应编码失败: {err}")),
                            })
                        });
                    if let Ok(bytes) = encoded {
                        let _ = tx_c.send(bytes);
                    }
                });
            }
            HostToRemoteMsg::ReverseResponse { rev_id, result } => {
                ctx.state.resolve_reverse_response(rev_id, result).await;
            }
            HostToRemoteMsg::Push { event } => match event {
                HostPushEvent::HostedSessionEvent { stream_id, event } => {
                    ctx.hub.dispatch_session_event(stream_id, *event);
                }
                HostPushEvent::HostedPtyEvent { id, frame_json } => {
                    ctx.hub.dispatch_pty_frame(id, frame_json);
                }
            },
            HostToRemoteMsg::Shutdown => {
                server::stop_global(&ctx.state).await;
                break;
            }
        }
    }

    // 修复原因：SidecarState 内部 Arc 仍持有 outbound sender 克隆，仅 drop 局部 out_tx 会导致 write_task.await 永久死锁。
    state.clear_outbound();
    drop(out_tx);
    let _ = write_task.await;
    Ok(())
}

async fn reconcile_daemon_on_config(ctx: &RuntimeContext, cfg: RemoteConfig) {
    let running = server::running_port(&ctx.state);
    let desired_port = if cfg.port == 0 {
        DEFAULT_DAEMON_PORT
    } else {
        cfg.port
    };
    if cfg.auto_start_daemon {
        if running != Some(desired_port) {
            let _ = server::start_global(ctx.state.clone(), ctx.hub.clone(), desired_port).await;
        }
    } else if running.is_some() {
        server::stop_global(&ctx.state).await;
    }
}
