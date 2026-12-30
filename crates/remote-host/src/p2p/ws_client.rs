//! Tailscale P2P `/v1/ws/session` 客户端与反向推送事件泵（保留目录尾空格）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::{ErrorEvent, Event, EventMsg, Submission};
use zhuye_remote_ipc::{
    RemoteConnectStage, SidecarPushEvent, TailscalePeerEndpoint, tailscale_peer_key,
};

use super::client::{self, encode_query_val};
use super::mesh::P2pManager;
use crate::runtime_state::SidecarState;

const WS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// 单条 Tailscale P2P 会话句柄。
pub struct TailscaleSessionHandle {
    pub peer_key: String,
    pub endpoint: TailscalePeerEndpoint,
    pub cwd: parking_lot::Mutex<String>,
    pub model: String,
    pub connected: Arc<AtomicBool>,
    pub disconnect_reason: parking_lot::Mutex<Option<String>>,
    pub sub_tx: mpsc::UnboundedSender<Submission>,
    pub cancel: CancellationToken,
}

impl TailscaleSessionHandle {
    pub fn current_cwd(&self) -> String {
        self.cwd.lock().clone()
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    pub fn disconnect_reason(&self) -> Option<String> {
        self.disconnect_reason.lock().clone()
    }

    pub fn send_submission(&self, submission: Submission) -> Result<(), String> {
        if !self.is_connected() {
            let reason = self
                .disconnect_reason()
                .unwrap_or_else(|| "Tailscale P2P 连接已断开".to_string());
            return Err(format!(
                "Tailscale P2P 会话已断开（{reason}），请重新连接后再发送"
            ));
        }
        self.sub_tx
            .send(submission)
            .map_err(|_| "Tailscale WebSocket 发送队列已关闭".to_string())
    }
}

/// 构造带可选 `Authorization: Bearer` 请求头的 WebSocket 握手请求（避免口令进入 URL）。
pub(super) fn build_ws_request(
    ws_url: &str,
    auth_token: Option<&str>,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = ws_url
        .into_client_request()
        .map_err(|e| format!("构造 WebSocket 请求失败: {e}"))?;
    if let Some(tok) = auth_token.map(str::trim).filter(|t| !t.is_empty()) {
        let val = format!("Bearer {tok}")
            .parse()
            .map_err(|e| format!("无效的 Bearer Token 请求头: {e}"))?;
        req.headers_mut().insert("Authorization", val);
    }
    Ok(req)
}

pub(super) fn to_ws_url(
    ep: &TailscalePeerEndpoint,
    cwd: &str,
    resume_sid: Option<&str>,
) -> Result<String, String> {
    let trimmed = ep.base_url.trim().trim_end_matches('/');
    let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        trimmed.to_string()
    } else {
        return Err(format!("无效的对端 URL: {}", ep.base_url));
    };
    let mut query = vec![format!("workspace={}", encode_query_val(cwd))];
    if let Some(sid) = resume_sid.map(str::trim).filter(|s| !s.is_empty()) {
        query.push(format!("session_id={}", encode_query_val(sid)));
        // 修复原因/依据：携带 live=1 通知对端直接附着已打开的实时会话流，避免重复开新槽或错过正在进行的事件。
        query.push("live=1".to_string());
    }
    Ok(format!("{ws_base}/v1/ws/session?{}", query.join("&")))
}

/// 清理仅限控制字符（保留文件夹名称可能存在的合法首尾空格）。
fn clean_remote_ws_path(raw: &str) -> &str {
    raw.trim_matches(['\r', '\n', '\0'])
}

/// 连接或恢复一条跨桌面 P2P WebSocket 会话。
pub async fn connect_or_resume_ws(
    state: &SidecarState,
    p2p: &P2pManager,
    endpoint: &TailscalePeerEndpoint,
    cwd: &str,
    resume_sid: Option<&str>,
    op_id: Option<&str>,
) -> Result<String, String> {
    let clean_cwd = clean_remote_ws_path(cwd);
    if clean_cwd.trim().is_empty() {
        return Err("请选择或输入对端工作区目录".into());
    }
    if let Some(oid) = op_id {
        state.push_event(SidecarPushEvent::ConnectProgress {
            op_id: oid.to_string(),
            stage: RemoteConnectStage::Connecting,
        });
    }

    let ws_url = to_ws_url(endpoint, clean_cwd, resume_sid)?;
    let ws_req = build_ws_request(&ws_url, endpoint.auth_token.as_deref())?;
    let (mut ws, _) = tokio::time::timeout(WS_HANDSHAKE_TIMEOUT, connect_async(ws_req))
        .await
        .map_err(|_| format!("连接对端 {} 超时", endpoint.display_name))?
        .map_err(|e| format!("连接对端 {} WebSocket 失败: {e}", endpoint.display_name))?;

    let mut pre_events = Vec::new();
    let configured_sid = tokio::time::timeout(WS_HANDSHAKE_TIMEOUT, async {
        while let Some(frame) = ws.next().await {
            let msg = frame.map_err(|e| format!("读取对端握手帧失败: {e}"))?;
            let txt = match msg {
                Message::Text(t) => t,
                Message::Close(_) => return Err("对端在握手完成前关闭了会话".into()),
                _ => continue,
            };
            let ev: Event =
                serde_json::from_str(&txt).map_err(|e| format!("解析对端握手事件失败: {e}"))?;
            match &ev.msg {
                EventMsg::SessionConfigured(sc) => {
                    let sid = sc.session_id.to_string();
                    pre_events.push(ev);
                    return Ok(sid);
                }
                EventMsg::Error(err) => {
                    return Err(format!("对端拒绝建立会话: {}", err.message));
                }
                _ => pre_events.push(ev),
            }
        }
        Err("对端未下发 SessionConfigured".to_string())
    })
    .await
    .map_err(|_| "等待对端 SessionConfigured 握手超时".to_string())??;

    let event_model = crate::ssh::sessions::extract_model_from_events(&pre_events);
    let peer_key = tailscale_peer_key(&endpoint.node_id);
    let (records, is_running) = if let Some(rsid) = resume_sid.filter(|s| !s.is_empty()) {
        match client::fetch_session_snapshot(endpoint, rsid, Some(clean_cwd)).await {
            Ok(snap) => {
                let running = snap
                    .get("running")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let recs = snap
                    .get("records")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok());
                (recs, running)
            }
            Err(_) => (client::replay_records(endpoint, rsid).await.ok(), false),
        }
    } else {
        (None, false)
    };

    let (sub_tx, mut sub_rx) = mpsc::unbounded_channel::<Submission>();
    let connected = Arc::new(AtomicBool::new(true));
    let cancel = CancellationToken::new();
    let handle = Arc::new(TailscaleSessionHandle {
        peer_key: peer_key.clone(),
        endpoint: endpoint.clone(),
        cwd: parking_lot::Mutex::new(clean_cwd.to_string()),
        model: event_model,
        connected: connected.clone(),
        disconnect_reason: parking_lot::Mutex::new(None),
        sub_tx,
        cancel: cancel.clone(),
    });

    p2p.register_endpoint(state, endpoint.clone()).await;
    {
        let mut g = p2p.inner_lock().await;
        g.sessions.insert(configured_sid.clone(), handle.clone());
        g.session_running_cache
            .insert(configured_sid.clone(), is_running);
        if let Some(recs) = records {
            g.rollout_cache.insert(configured_sid.clone(), recs);
        }
    }

    for ev in pre_events {
        state.push_event(SidecarPushEvent::ScopedRemoteEvent {
            sid: configured_sid.clone(),
            event: Box::new(ev),
        });
    }

    let state_c = state.clone();
    let sid_c = configured_sid.clone();
    let h_c = handle.clone();
    tokio::spawn(async move {
        let (mut ws_sink, mut ws_stream) = ws.split();
        let mut close_reason: Option<String> = None;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = ws_sink.close().await;
                    break;
                }
                maybe_sub = sub_rx.recv() => match maybe_sub {
                    Some(sub) => {
                        let is_shutdown = matches!(sub.op, zhuye_protocol::Op::Shutdown);
                        match serde_json::to_string(&sub) {
                            Ok(txt) => {
                                if let Err(e) = ws_sink.send(Message::Text(txt.into())).await {
                                    close_reason = Some(format!("发送上行消息失败: {e}"));
                                    break;
                                }
                                if is_shutdown {
                                    let _ = ws_sink.close().await;
                                    break;
                                }
                            }
                            Err(e) => {
                                close_reason = Some(format!("序列化消息失败: {e}"));
                                break;
                            }
                        }
                    }
                    None => break,
                },
                maybe_msg = ws_stream.next() => match maybe_msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(ev) = serde_json::from_str::<Event>(&txt) {
                            state_c.push_event(SidecarPushEvent::ScopedRemoteEvent {
                                sid: sid_c.clone(),
                                event: Box::new(ev),
                            });
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        close_reason = frame.map(|f| f.reason.to_string()).filter(|s| !s.is_empty());
                        break;
                    }
                    Some(Err(e)) => {
                        close_reason = Some(format!("Tailscale WebSocket 断开: {e}"));
                        break;
                    }
                    None => {
                        close_reason = Some("对端已关闭 WebSocket 会话".into());
                        break;
                    }
                    _ => {}
                }
            }
        }
        h_c.connected.store(false, Ordering::Release);
        *h_c.disconnect_reason.lock() = close_reason.clone();
        if let Some(reason) = close_reason {
            state_c.push_event(SidecarPushEvent::ScopedRemoteEvent {
                sid: sid_c,
                event: Box::new(Event {
                    id: zhuye_protocol::EVENT_ID_NONE.to_string(),
                    seq: 0,
                    msg: EventMsg::Error(ErrorEvent {
                        code: "tailscale_ws_disconnected".into(),
                        message: reason,
                        details: None,
                    }),
                }),
            });
        }
    });

    Ok(configured_sid)
}
