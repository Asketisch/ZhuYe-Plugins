//! Tailscale P2P `/v1/ws/pty` WebSocket 客户端（经 SidecarPushEvent 转发终端输出）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use zhuye_remote_ipc::{PtyEventDto, SidecarPushEvent, TailscalePeerEndpoint};

use super::client::encode_query_val;
use crate::runtime_state::SidecarState;

/// 下行 / 上行 WebSocket PTY 控制帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsPtyFrame {
    Input { data_b64: String },
    Resize { cols: u16, rows: u16 },
    Output { data_b64: String },
    Exit { code: Option<i32> },
    Error { msg: String },
}

const WS_PTY_TX_CAP: usize = 256;
const WS_PTY_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

enum WsPtySlot {
    Connecting {
        generation: u64,
        cancel: CancellationToken,
    },
    Active {
        generation: u64,
        tx: mpsc::Sender<WsPtyFrame>,
        cancel: CancellationToken,
    },
}

impl WsPtySlot {
    fn generation(&self) -> u64 {
        match self {
            Self::Connecting { generation, .. } | Self::Active { generation, .. } => *generation,
        }
    }
}

struct WsReservationGuard {
    id: String,
    generation: u64,
    active: bool,
}

impl Drop for WsReservationGuard {
    fn drop(&mut self) {
        if self.active
            && let Ok(mut map) = TS_TERMINALS.lock()
            && map
                .get(&self.id)
                .is_some_and(|s| s.generation() == self.generation)
        {
            map.remove(&self.id);
        }
    }
}

static NEXT_WS_PTY_GEN: AtomicU64 = AtomicU64::new(1);
static TS_TERMINALS: LazyLock<Mutex<HashMap<String, WsPtySlot>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn build_ws_pty_url(
    ep: &TailscalePeerEndpoint,
    cwd: &str,
    cols: u16,
    rows: u16,
) -> Result<String, String> {
    let trimmed = ep.base_url.trim().trim_end_matches('/');
    let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        return Err(format!("无效的对端 URL: {}", ep.base_url));
    };
    let parts = [
        format!("workspace={}", encode_query_val(cwd)),
        format!("cols={cols}"),
        format!("rows={rows}"),
    ];
    Ok(format!("{ws_base}/v1/ws/pty?{}", parts.join("&")))
}

/// 连接到对端 `/v1/ws/pty` 并将输出与退出事件推送至宿主。
pub async fn start_ws_pty(
    state: &SidecarState,
    endpoint: &TailscalePeerEndpoint,
    cwd: &str,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let url = build_ws_pty_url(endpoint, cwd, cols, rows)?;
    let req = super::ws_client::build_ws_request(&url, endpoint.auth_token.as_deref())?;
    let generation = NEXT_WS_PTY_GEN.fetch_add(1, Ordering::Relaxed);
    let cancel = CancellationToken::new();
    // 修复原因/依据：建连前原子占位，拒绝覆盖尚在存活的同名 PTY 会话。
    {
        let mut map = TS_TERMINALS.lock().map_err(|e| e.to_string())?;
        if map.contains_key(&id) {
            return Err("Tailscale PTY id 正在使用中".to_string());
        }
        map.insert(
            id.clone(),
            WsPtySlot::Connecting {
                generation,
                cancel: cancel.clone(),
            },
        );
    }
    let mut reservation = WsReservationGuard {
        id: id.clone(),
        generation,
        active: true,
    };

    let (ws, _) = tokio::time::timeout(WS_PTY_CONNECT_TIMEOUT, connect_async(req))
        .await
        .map_err(|_| "连接 Tailscale 远程终端超时".to_string())?
        .map_err(|e| format!("连接 Tailscale 远程终端失败: {e}"))?;
    let (tx, mut rx) = mpsc::channel::<WsPtyFrame>(WS_PTY_TX_CAP);

    // 在 tokio::spawn 前插入 Active 条目，避免任务先退出或调用方先 write/close 产生竞态。
    {
        let mut map = TS_TERMINALS.lock().map_err(|e| e.to_string())?;
        if !map.get(&id).is_some_and(|s| s.generation() == generation) || cancel.is_cancelled() {
            return Err("Tailscale PTY 在连接期间已关闭".to_string());
        }
        map.insert(
            id.clone(),
            WsPtySlot::Active {
                generation,
                tx,
                cancel: cancel.clone(),
            },
        );
        reservation.active = false;
    }

    let cancel_task = cancel;
    let id_c = id;
    let state_c = state.clone();

    tokio::spawn(async move {
        let (mut sink, mut stream) = ws.split();
        let mut exit_code: Option<i32> = None;
        loop {
            tokio::select! {
                _ = cancel_task.cancelled() => break,
                Some(frame) = rx.recv() => {
                    if let Ok(txt) = serde_json::to_string(&frame)
                        && sink.send(Message::Text(txt.into())).await.is_err()
                    {
                        break;
                    }
                }
                msg = stream.next() => match msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(frame) = serde_json::from_str::<WsPtyFrame>(&txt) {
                            match frame {
                                WsPtyFrame::Output { data_b64 } => {
                                    state_c.push_event(SidecarPushEvent::PtyEvent(PtyEventDto::Output {
                                        id: id_c.clone(),
                                        data_b64,
                                    }));
                                }
                                WsPtyFrame::Exit { code } => {
                                    exit_code = code;
                                    break;
                                }
                                WsPtyFrame::Error { msg } => {
                                    let bytes = format!("\r\n[tailscale pty error] {msg}\r\n");
                                    state_c.push_event(SidecarPushEvent::PtyEvent(PtyEventDto::Output {
                                        id: id_c.clone(),
                                        data_b64: crate::runtime_state::base64_encode(bytes.as_bytes()),
                                    }));
                                    break;
                                }
                                WsPtyFrame::Input { .. } | WsPtyFrame::Resize { .. } => {}
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
        if let Ok(mut map) = TS_TERMINALS.lock()
            && map.get(&id_c).is_some_and(|s| s.generation() == generation)
        {
            map.remove(&id_c);
        }
        state_c.push_event(SidecarPushEvent::PtyEvent(PtyEventDto::Exit {
            id: id_c,
            code: exit_code,
        }));
    });

    Ok(())
}

pub fn try_write(id: &str, data_b64: String) -> Option<Result<(), String>> {
    let map = TS_TERMINALS.lock().ok()?;
    let WsPtySlot::Active { tx, .. } = map.get(id)? else {
        return None;
    };
    Some(
        tx.try_send(WsPtyFrame::Input { data_b64 })
            .map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => "Tailscale PTY 发送队列已满".to_string(),
                mpsc::error::TrySendError::Closed(_) => "Tailscale PTY 通道已关闭".to_string(),
            }),
    )
}

pub fn try_resize(id: &str, cols: u16, rows: u16) -> Option<Result<(), String>> {
    let map = TS_TERMINALS.lock().ok()?;
    let WsPtySlot::Active { tx, .. } = map.get(id)? else {
        return None;
    };
    Some(
        tx.try_send(WsPtyFrame::Resize { cols, rows })
            .map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => "Tailscale PTY 调整尺寸队列已满".to_string(),
                mpsc::error::TrySendError::Closed(_) => "Tailscale PTY 通道已关闭".to_string(),
            }),
    )
}

pub fn try_close(id: &str) -> bool {
    if let Ok(mut map) = TS_TERMINALS.lock()
        && let Some(slot) = map.remove(id)
    {
        match slot {
            WsPtySlot::Connecting { cancel, .. } | WsPtySlot::Active { cancel, .. } => {
                cancel.cancel();
            }
        }
        return true;
    }
    false
}
