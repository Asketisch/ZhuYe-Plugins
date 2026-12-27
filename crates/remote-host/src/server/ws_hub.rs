//! 托管会话事件与终端输出隔离转发中心（按 `stream_id` / `pty_id` 独立有界通道，防跨流拖垮）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;
use zhuye_protocol::Event;

const SESSION_CHANNEL_CAP: usize = 512;
const PTY_CHANNEL_CAP: usize = 512;

/// 托管会话事件与终端输出转发中心。
#[derive(Clone, Default)]
pub struct WsRelayHub {
    session_channels: Arc<Mutex<HashMap<u64, broadcast::Sender<Event>>>>,
    pty_channels: Arc<Mutex<HashMap<String, broadcast::Sender<String>>>>,
}

/// 会话订阅生命周期守卫，断开时自动清理对应通道。
pub(crate) struct SessionSubGuard {
    hub: WsRelayHub,
    stream_id: u64,
}

impl Drop for SessionSubGuard {
    fn drop(&mut self) {
        let mut map = self
            .hub
            .session_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.remove(&self.stream_id);
    }
}

/// PTY 订阅生命周期守卫，断开时自动清理对应通道。
pub(crate) struct PtySubGuard {
    hub: WsRelayHub,
    pty_id: String,
}

impl Drop for PtySubGuard {
    fn drop(&mut self) {
        let mut map = self
            .hub
            .pty_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.remove(&self.pty_id);
    }
}

impl WsRelayHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn subscribe_session(
        &self,
        stream_id: u64,
    ) -> (broadcast::Receiver<Event>, SessionSubGuard) {
        let (tx, rx) = broadcast::channel(SESSION_CHANNEL_CAP);
        let mut map = self
            .session_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(stream_id, tx);
        let guard = SessionSubGuard {
            hub: self.clone(),
            stream_id,
        };
        (rx, guard)
    }

    pub(crate) fn subscribe_pty(&self, pty_id: &str) -> (broadcast::Receiver<String>, PtySubGuard) {
        let (tx, rx) = broadcast::channel(PTY_CHANNEL_CAP);
        let mut map = self.pty_channels.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(pty_id.to_string(), tx);
        let guard = PtySubGuard {
            hub: self.clone(),
            pty_id: pty_id.to_string(),
        };
        (rx, guard)
    }

    pub fn dispatch_session_event(&self, stream_id: u64, event: Event) {
        let tx = self
            .session_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&stream_id)
            .cloned();
        if let Some(tx) = tx {
            let _ = tx.send(event);
        }
    }

    pub fn dispatch_pty_frame(&self, id: String, frame_json: String) {
        let tx = self
            .pty_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .cloned();
        if let Some(tx) = tx {
            let _ = tx.send(frame_json);
        }
    }

    #[cfg(test)]
    pub(crate) fn active_session_ids(&self) -> Vec<u64> {
        self.session_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn active_pty_ids(&self) -> Vec<String> {
        self.pty_channels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }
}
