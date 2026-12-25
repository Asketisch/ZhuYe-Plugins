//! P2P `/v1/ws/session` 与 `/v1/ws/pty` WebSocket 到宿主反向 IPC 桥接器。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use zhuye_protocol::{Event, Op, Submission};
use zhuye_remote_ipc::{HostReverseReq, HostReverseResp};

use crate::p2p::pty_client::WsPtyFrame;
use crate::runtime_state::SidecarState;

static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

/// 托管会话事件与终端输出广播中心。
#[derive(Clone)]
pub struct WsRelayHub {
    session_events_tx: broadcast::Sender<(u64, Event)>,
    pty_frames_tx: broadcast::Sender<(String, String)>,
}

impl Default for WsRelayHub {
    fn default() -> Self {
        Self::new()
    }
}

impl WsRelayHub {
    pub fn new() -> Self {
        let (session_events_tx, _) = broadcast::channel(2048);
        let (pty_frames_tx, _) = broadcast::channel(2048);
        Self {
            session_events_tx,
            pty_frames_tx,
        }
    }

    pub fn dispatch_session_event(&self, stream_id: u64, event: Event) {
        let _ = self.session_events_tx.send((stream_id, event));
    }

    pub fn dispatch_pty_frame(&self, id: String, frame_json: String) {
        let _ = self.pty_frames_tx.send((id, frame_json));
    }
}

/// 当 `allow_remote_write = false` 时仅放行只读查询类 `Op`（白名单，防漏网写操作）。
pub fn is_readonly_op(op: &Op) -> bool {
    matches!(
        op,
        Op::QueryPendingInteractions
            | Op::QuerySubagents { .. }
            | Op::QuerySideChannels { .. }
            | Op::QueryPlugins
            | Op::QueryGuardStats
    )
}

async fn send_ws_json(ws: &mut WebSocketStream<TcpStream>, val: &impl serde::Serialize) -> bool {
    let Ok(txt) = serde_json::to_string(val) else {
        return false;
    };
    ws.send(Message::Text(txt.into())).await.is_ok()
}

/// 驱动入站 `/v1/ws/session` 会话流（支持挂载 Desktop 实时会话或打开独立托管线程）。
pub async fn handle_ws_session(
    mut ws: WebSocketStream<TcpStream>,
    state: SidecarState,
    hub: WsRelayHub,
    query: HashMap<String, String>,
) {
    let cfg = state.config();
    if !cfg.share_workspaces {
        let _ = send_ws_json(
            &mut ws,
            &serde_json::json!({ "error": "workspace sharing disabled" }),
        )
        .await;
        let _ = ws.close(None).await;
        return;
    }
    let workspace = query
        .get("workspace")
        .map(|s| s.trim_matches(['\r', '\n', '\0']).to_string())
        .unwrap_or_default();
    let sid = query
        .get("session_id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let live_attach = query
        .get("live")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if workspace.trim().is_empty() && !(live_attach && sid.is_some()) {
        let _ = send_ws_json(
            &mut ws,
            &serde_json::json!({ "error": "workspace query param required (or session_id with live=1)" }),
        )
        .await;
        let _ = ws.close(None).await;
        return;
    }

    let stream_id = NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed);
    let mut rx = hub.session_events_tx.subscribe();

    let (plugins_ev, session_ev) = match state
        .call_host(HostReverseReq::HostedSessionOpen {
            stream_id,
            workspace,
            sid,
        })
        .await
    {
        Ok(HostReverseResp::HostedSessionOpened {
            plugins_event,
            session_event,
            ..
        }) => (*plugins_event, *session_event),
        Ok(_) => {
            let _ = ws.close(None).await;
            return;
        }
        Err(reason) => {
            let ev = Event {
                id: zhuye_protocol::EVENT_ID_NONE.to_string(),
                seq: 0,
                msg: zhuye_protocol::EventMsg::Error(zhuye_protocol::ErrorEvent {
                    code: "tailscale_ws_open_failed".into(),
                    message: reason,
                    details: None,
                }),
            };
            let _ = send_ws_json(&mut ws, &ev).await;
            let _ = ws.close(None).await;
            return;
        }
    };

    if !send_ws_json(&mut ws, &plugins_ev).await || !send_ws_json(&mut ws, &session_ev).await {
        let _ = state
            .call_host(HostReverseReq::HostedSessionClose { stream_id })
            .await;
        return;
    }

    loop {
        tokio::select! {
            recv = rx.recv() => match recv {
                Ok((id, ev)) if id == stream_id => {
                    if !send_ws_json(&mut ws, &ev).await {
                        break;
                    }
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(
                        target: "zhuye_remote_host",
                        stream_id,
                        skipped,
                        "会话事件广播溢出，已跳过事件"
                    );
                    let ev = Event {
                        id: zhuye_protocol::EVENT_ID_NONE.to_string(),
                        seq: 0,
                        msg: zhuye_protocol::EventMsg::Error(zhuye_protocol::ErrorEvent {
                            code: "stream_lagged".into(),
                            message: format!(
                                "实时事件流落后，已丢弃 {skipped} 条事件，请重新拉取会话快照"
                            ),
                            details: Some(serde_json::json!({ "skipped": skipped })),
                        }),
                    };
                    if !send_ws_json(&mut ws, &ev).await {
                        break;
                    }
                }
                Err(_) => break,
            },
            inbound = ws.next() => match inbound {
                Some(Ok(Message::Text(txt))) => {
                    let sub = match serde_json::from_str::<Submission>(&txt) {
                        Ok(sub) => sub,
                        Err(err) => {
                            tracing::debug!(
                                target: "zhuye_remote_host",
                                stream_id,
                                "收到无法解析的 Submission 帧: {err}"
                            );
                            let ev = Event {
                                id: zhuye_protocol::EVENT_ID_NONE.to_string(),
                                seq: 0,
                                msg: zhuye_protocol::EventMsg::Error(zhuye_protocol::ErrorEvent {
                                    code: "invalid_submission".into(),
                                    message: format!("无法解析客户端 Submission 消息: {err}"),
                                    details: None,
                                }),
                            };
                            if !send_ws_json(&mut ws, &ev).await {
                                break;
                            }
                            continue;
                        }
                    };
                    // 实时读取最新配置：Desktop 关闭允许写入后立即对已建连会话生效。
                    let live_cfg = state.config();
                    if !live_cfg.allow_remote_write && !is_readonly_op(&sub.op) {
                        let ev = Event {
                            id: sub.id,
                            seq: 0,
                            msg: zhuye_protocol::EventMsg::Error(zhuye_protocol::ErrorEvent {
                                code: "remote_write_disabled".into(),
                                message: "当前桌面端已关闭远程写入与交互权限".into(),
                                details: None,
                            }),
                        };
                        if !send_ws_json(&mut ws, &ev).await {
                            break;
                        }
                        continue;
                    }
                    if let Err(err) = state
                        .call_host(HostReverseReq::HostedSessionSubmit {
                            stream_id,
                            submission: Box::new(sub),
                        })
                        .await
                    {
                        let ev = Event {
                            id: zhuye_protocol::EVENT_ID_NONE.to_string(),
                            seq: 0,
                            msg: zhuye_protocol::EventMsg::Error(zhuye_protocol::ErrorEvent {
                                code: "remote_submit_failed".into(),
                                message: err,
                                details: None,
                            }),
                        };
                        if !send_ws_json(&mut ws, &ev).await {
                            break;
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                _ => {}
            }
        }
    }

    let _ = state
        .call_host(HostReverseReq::HostedSessionClose { stream_id })
        .await;
}

/// 驱动入站 `/v1/ws/pty` 伪终端流（通过 `HostReverseReq::LocalPty*` 委托宿主创建隔离 PTY）。
pub async fn handle_ws_pty(
    mut ws: WebSocketStream<TcpStream>,
    state: SidecarState,
    hub: WsRelayHub,
    query: HashMap<String, String>,
) {
    let cfg = state.config();
    if !cfg.share_workspaces || !cfg.allow_remote_write {
        let frame = WsPtyFrame::Error {
            msg: "remote PTY disabled (requires share_workspaces && allow_remote_write)".into(),
        };
        let _ = send_ws_json(&mut ws, &frame).await;
        let _ = ws.close(None).await;
        return;
    }
    let cwd = query
        .get("workspace")
        .map(|s| s.trim_matches(['\r', '\n', '\0']).to_string())
        .unwrap_or_default();
    let cols = query
        .get("cols")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(80)
        .clamp(10, 500);
    let rows = query
        .get("rows")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(24)
        .clamp(4, 200);
    let pty_id = format!("ts-pty-{}", NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed));
    let mut rx = hub.pty_frames_tx.subscribe();

    if let Err(err) = state
        .call_host(HostReverseReq::LocalPtyStart {
            id: pty_id.clone(),
            cwd,
            cols,
            rows,
        })
        .await
    {
        let _ = send_ws_json(&mut ws, &WsPtyFrame::Error { msg: err }).await;
        let _ = ws.close(None).await;
        return;
    }

    loop {
        tokio::select! {
            recv = rx.recv() => match recv {
                Ok((id, frame_json)) if id == pty_id => {
                    if ws.send(Message::Text(frame_json.clone().into())).await.is_err() {
                        break;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(&frame_json)
                        && v.get("type").and_then(Value::as_str) == Some("exit")
                    {
                        break;
                    }
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(
                        target: "zhuye_remote_host",
                        pty_id,
                        skipped,
                        "PTY 输出广播溢出，已跳过帧"
                    );
                    let _ = send_ws_json(
                        &mut ws,
                        &WsPtyFrame::Error {
                            msg: format!("终端输出缓冲溢出，已丢弃 {skipped} 帧"),
                        },
                    )
                    .await;
                }
                Err(_) => break,
            },
            inbound = ws.next() => match inbound {
                Some(Ok(Message::Text(txt))) => {
                    if !state.config().allow_remote_write {
                        let _ = send_ws_json(
                            &mut ws,
                            &WsPtyFrame::Error {
                                msg: "remote PTY write disabled by host".into(),
                            },
                        )
                        .await;
                        break;
                    }
                    let frame = match serde_json::from_str::<WsPtyFrame>(&txt) {
                        Ok(frame) => frame,
                        Err(err) => {
                            let _ = send_ws_json(
                                &mut ws,
                                &WsPtyFrame::Error {
                                    msg: format!("无法解析终端控制帧: {err}"),
                                },
                            )
                            .await;
                            continue;
                        }
                    };
                    match frame {
                        WsPtyFrame::Input { data_b64 } => {
                            let _ = state
                                .call_host(HostReverseReq::LocalPtyWrite {
                                    id: pty_id.clone(),
                                    data_b64,
                                })
                                .await;
                        }
                        WsPtyFrame::Resize { cols, rows } => {
                            let _ = state
                                .call_host(HostReverseReq::LocalPtyResize {
                                    id: pty_id.clone(),
                                    cols: cols.clamp(10, 500),
                                    rows: rows.clamp(4, 200),
                                })
                                .await;
                        }
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                _ => {}
            }
        }
    }

    let _ = state
        .call_host(HostReverseReq::LocalPtyClose { id: pty_id })
        .await;
}
