//! Sidecar TCP 双向帧协议循环实现（独立进程与测试内嵌共用）。

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zhuye_remote_ipc::{
    DEFAULT_DAEMON_PORT, HostPushEvent, HostToRemoteMsg, MAX_REMOTE_IPC_FRAME_BYTES,
    REMOTE_IPC_PROTOCOL_VERSION, RemoteConfig, RemoteToHostMsg, encode_frame, read_frame,
    write_frame,
};

use crate::dispatch::{RuntimeContext, handle_request};
use crate::runtime_state::SidecarState;
use crate::server;

async fn read_raw_frame<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| format!("读取 IPC 帧长度失败: {e}"))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_REMOTE_IPC_FRAME_BYTES {
        return Err(format!("非法 IPC 帧长度: {len}"));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| format!("读取 IPC 帧正文失败: {e}"))?;
    Ok(buf)
}

fn decode_host_msg_tolerant(payload: &[u8]) -> Result<Option<HostToRemoteMsg>, String> {
    match serde_json::from_slice::<HostToRemoteMsg>(payload) {
        Ok(msg) => Ok(Some(msg)),
        Err(err) => {
            if let Ok(val) = serde_json::from_slice::<Value>(payload)
                && val.get("kind").and_then(Value::as_str) == Some("push")
                && let Some(push_ev) = val.get("event").and_then(Value::as_object)
                && push_ev.get("push").and_then(Value::as_str) == Some("hosted_session_event")
                && push_ev.get("stream_id").and_then(Value::as_u64).is_some()
                && let Some(ev_msg_type) = push_ev
                    .get("event")
                    .and_then(|e| e.get("msg"))
                    .and_then(|m| m.get("type"))
                    .and_then(Value::as_str)
            {
                tracing::warn!(
                    target: "zhuye_remote_host",
                    event_type = ev_msg_type,
                    "跳过当前协议版本尚不识别的 hosted_session_event 推送帧: {err}"
                );
                return Ok(None);
            }
            Err(format!("反序列化 IPC 帧失败: {err}"))
        }
    }
}

/// 连接宿主监听地址、完成 Hello/Ready 握手并驱动 RPC/Push/Shutdown 主循环。
pub async fn run_sidecar_client(addr: &str, expected_token: &str) -> Result<(), String> {
    let handshake_timeout = std::time::Duration::from_secs(10);
    let stream = tokio::time::timeout(handshake_timeout, TcpStream::connect(addr))
        .await
        .map_err(|_| format!("连接宿主 IPC 服务 {addr} 超时"))?
        .map_err(|e| format!("连接宿主 IPC 服务 {addr} 失败: {e}"))?;
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();

    // 先向宿主发送认证帧，避免宿主在验证前把配置与令牌暴露给任意回环连接。
    tokio::time::timeout(
        handshake_timeout,
        write_frame(
            &mut writer,
            &RemoteToHostMsg::ClientAuth {
                token: expected_token.to_string(),
            },
        ),
    )
    .await
    .map_err(|_| "发送宿主 IPC 认证帧超时".to_string())??;

    let hello: HostToRemoteMsg = tokio::time::timeout(handshake_timeout, read_frame(&mut reader))
        .await
        .map_err(|_| "读取宿主 IPC Hello 握手帧超时".to_string())??;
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

    if expected_token.is_empty() || !constant_time_eq(token.as_bytes(), expected_token.as_bytes()) {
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

    tokio::time::timeout(
        handshake_timeout,
        write_frame(
            &mut writer,
            &RemoteToHostMsg::Ready {
                protocol_version: REMOTE_IPC_PROTOCOL_VERSION,
                sidecar_version: env!("CARGO_PKG_VERSION").to_string(),
                status_port: bound_port,
            },
        ),
    )
    .await
    .map_err(|_| "发送宿主 IPC Ready 帧超时".to_string())??;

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

    loop {
        let raw_payload = match read_raw_frame(&mut reader).await {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!(target: "zhuye_remote_host", "宿主 IPC 读帧结束: {e}");
                break;
            }
        };
        let msg = match decode_host_msg_tolerant(&raw_payload) {
            Ok(Some(msg)) => msg,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(target: "zhuye_remote_host", "宿主 IPC 读帧结束: {e}");
                break;
            }
        };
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
                break;
            }
        }
    }

    // 无论收到 Shutdown 还是异常断链/坏帧，都必须立即停掉 HTTP/WS 服务并唤醒全部在途反向请求。
    server::stop_global(&ctx.state).await;
    // 修复原因：SidecarState 内部 Arc 仍持有 outbound sender 克隆，仅 drop 局部 out_tx 会导致 write_task.await 永久死锁。
    state.clear_outbound();
    state.fail_pending_reverse("桌面宿主 IPC 通道已断开").await;
    drop(out_tx);
    let _ = write_task.await;
    Ok(())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let mut diff = 0u8;
    for (&x, &y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use zhuye_remote_ipc::{
        DownloadAccelSnapshot, HostToRemoteMsg, REMOTE_IPC_PROTOCOL_VERSION, RemoteConfig,
        RemoteToHostMsg, TailscaleTrustMode, read_frame, write_frame,
    };

    use super::run_sidecar_client;

    #[tokio::test]
    async fn run_sidecar_client_stops_http_and_unblocks_inflight_call_on_ipc_drop() {
        let host_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind host");
        let host_addr = host_listener.local_addr().unwrap().to_string();
        // 预先分配空闲端口，避免 config.port == 0 回落到默认 4732 与本机运行中的服务冲突。
        let free_port = {
            let probe = TcpListener::bind("0.0.0.0:0").await.expect("probe port");
            probe.local_addr().unwrap().port()
        };

        let client_task = tokio::spawn(async move { run_sidecar_client(&host_addr, "tok").await });

        let (mut host_stream, _) = host_listener.accept().await.expect("accept sidecar");
        let auth: RemoteToHostMsg = read_frame(&mut host_stream).await.expect("read auth");
        assert!(matches!(auth, RemoteToHostMsg::ClientAuth { ref token } if token == "tok"));
        write_frame(
            &mut host_stream,
            &HostToRemoteMsg::Hello {
                token: "tok".into(),
                protocol_version: REMOTE_IPC_PROTOCOL_VERSION,
                submodule_version: "0.1.27".into(),
                zhuye_home: None,
                is_isolated: true,
                config: RemoteConfig {
                    port: free_port,
                    auth_token: Some("HTTP-TOK".into()),
                    auto_start_daemon: true,
                    enable_mobile_web: true,
                    trust_mode: TailscaleTrustMode::TokenOnly,
                    ..Default::default()
                },
                download_accel: DownloadAccelSnapshot::default(),
            },
        )
        .await
        .expect("send hello");

        let ready: RemoteToHostMsg = read_frame(&mut host_stream).await.expect("read ready");
        let http_port = match ready {
            RemoteToHostMsg::Ready {
                status_port: Some(p),
                ..
            } => p,
            other => panic!("expected Ready with status_port, got {other:?}"),
        };

        // 发起一个会挂起在 call_host 的 HTTP 请求，确认宿主收到 ReverseRequest。
        let http_task = tokio::spawn(async move {
            let mut s = TcpStream::connect(("127.0.0.1", http_port))
                .await
                .expect("connect http");
            let req = "GET /mobile/api/live-sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer HTTP-TOK\r\nConnection: close\r\n\r\n";
            s.write_all(req.as_bytes()).await.unwrap();
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).into_owned()
        });

        loop {
            let msg: RemoteToHostMsg = read_frame(&mut host_stream)
                .await
                .expect("read reverse req");
            if matches!(msg, RemoteToHostMsg::ReverseRequest { .. }) {
                break;
            }
        }

        // 在反向请求尚未响应时直接发送非法帧并关闭连接（模拟异常帧/断链）。
        let bad_payload =
            b"{\"kind\":\"reverse_response\",\"rev_id\":1,\"result\":\"not-an-enum\"}";
        host_stream
            .write_all(&(bad_payload.len() as u32).to_le_bytes())
            .await
            .unwrap();
        host_stream.write_all(bad_payload).await.unwrap();
        host_stream.flush().await.unwrap();
        drop(host_stream);

        // 修复前：call_host 持有 out_tx 克隆且 pending_rev 未唤醒，write_task.await 阻塞 60s。
        let finished = tokio::time::timeout(Duration::from_secs(2), client_task).await;
        assert!(
            finished.is_ok(),
            "run_sidecar_client hung after IPC disconnect while call_host was in flight"
        );
        assert!(finished.unwrap().unwrap().is_ok());

        let http_done = tokio::time::timeout(Duration::from_secs(2), http_task).await;
        assert!(http_done.is_ok(), "in-flight HTTP request did not unblock");

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            TcpStream::connect(("127.0.0.1", http_port)).await.is_err(),
            "HTTP listener stayed open after IPC disconnect"
        );
    }

    #[tokio::test]
    async fn run_sidecar_client_survives_unknown_plugin_ui_slot_push() {
        let unknown_slot_push = serde_json::json!({
            "kind": "push",
            "event": {
                "push": "hosted_session_event",
                "stream_id": 7,
                "event": {
                    "id": "none",
                    "seq": 1,
                    "msg": {
                        "type": "plugins_configured",
                        "ui_hints": [{
                            "plugin": "future-ext",
                            "entries": [{
                                "id": "p1",
                                "slot": "future_unknown_slot",
                                "label": "Future Panel"
                            }]
                        }]
                    }
                }
            }
        });
        assert!(
            super::decode_host_msg_tolerant(unknown_slot_push.to_string().as_bytes())
                .expect("unknown push event must be skipped, not fail")
                .is_none()
        );
        // 非 push 坏帧仍必须 fail-closed 报错。
        let bad_non_push = br#"{"kind":"reverse_response","rev_id":1,"result":"not-an-enum"}"#;
        assert!(super::decode_host_msg_tolerant(bad_non_push).is_err());

        // 真实 IPC 循环验证：收到未知 PluginUiSlot 推送帧后，sidecar 继续处理后续请求并保持 HTTP 存活。
        let host_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind host");
        let host_addr = host_listener.local_addr().unwrap().to_string();
        let free_port = {
            let probe = TcpListener::bind("0.0.0.0:0").await.expect("probe port");
            probe.local_addr().unwrap().port()
        };
        let client_task = tokio::spawn(async move { run_sidecar_client(&host_addr, "tok").await });
        let (mut host_stream, _) = host_listener.accept().await.expect("accept");
        let _: RemoteToHostMsg = read_frame(&mut host_stream).await.expect("auth");
        write_frame(
            &mut host_stream,
            &HostToRemoteMsg::Hello {
                token: "tok".into(),
                protocol_version: REMOTE_IPC_PROTOCOL_VERSION,
                submodule_version: "0.1.31".into(),
                zhuye_home: None,
                is_isolated: true,
                config: RemoteConfig {
                    port: free_port,
                    auth_token: Some("HTTP-TOK".into()),
                    auto_start_daemon: true,
                    trust_mode: TailscaleTrustMode::TokenOnly,
                    ..Default::default()
                },
                download_accel: DownloadAccelSnapshot::default(),
            },
        )
        .await
        .unwrap();
        let _: RemoteToHostMsg = read_frame(&mut host_stream).await.expect("ready");

        // 注入未知槽位推送帧，随后发送 status_server_state 请求确认 IPC 未中断。
        write_frame(&mut host_stream, &unknown_slot_push)
            .await
            .unwrap();
        write_frame(
            &mut host_stream,
            &HostToRemoteMsg::Request {
                req_id: 99,
                req: zhuye_remote_ipc::SidecarRequest::StatusServerState,
            },
        )
        .await
        .unwrap();
        let resp = loop {
            match read_frame::<_, RemoteToHostMsg>(&mut host_stream)
                .await
                .expect("read response after unknown push")
            {
                RemoteToHostMsg::Response { req_id: 99, result } => break result,
                RemoteToHostMsg::Push { .. } => continue,
                other => panic!("unexpected msg: {other:?}"),
            }
        };
        assert!(matches!(
            resp,
            Ok(zhuye_remote_ipc::SidecarResponse::OptionalU16(Some(p))) if p == free_port
        ));
        write_frame(&mut host_stream, &HostToRemoteMsg::Shutdown)
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(2), client_task)
                .await
                .unwrap()
                .unwrap()
                .is_ok()
        );
    }
}
