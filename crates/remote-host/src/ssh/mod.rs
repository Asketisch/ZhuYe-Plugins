//! SSH 远程会话、跨平台 OpenSSH 传输、`known_hosts` 核验、模型同步与 CLI 自动引导。

pub mod askpass;
pub mod bootstrap;
pub mod bootstrap_relay;
pub mod bootstrap_win;
pub mod browse;
pub mod config_sync;
pub mod connect_flow;
pub mod hosts;
pub mod known_hosts;
pub mod pty;
pub mod session_ops;
pub mod sessions;
pub mod shell_stream;
pub mod transport;
pub mod workspace_proxy;

#[cfg(test)]
pub mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Mutex;
use zhuye_protocol::RolloutRecord;
use zhuye_remote_ipc::RemoteSessionInfo;

use self::sessions::SshSessionHandle;

/// 远程 SSH 握手超时上限（建连 + 远端 `zhuye serve` 初始化）。
pub const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// SSH 远程会话管理器（Sidecar 全局上下文复用）。
#[derive(Clone, Default)]
pub struct SshManager {
    inner: Arc<Mutex<SshManagerInner>>,
}

#[derive(Default)]
pub(crate) struct SshManagerInner {
    pub sessions: HashMap<String, Arc<SshSessionHandle>>,
    pub rollout_cache: HashMap<String, Vec<RolloutRecord>>,
}

impl SshManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) async fn inner_lock(&self) -> tokio::sync::MutexGuard<'_, SshManagerInner> {
        self.inner.lock().await
    }

    pub async fn active_sessions(&self) -> Vec<RemoteSessionInfo> {
        let g = self.inner.lock().await;
        g.sessions
            .iter()
            .map(|(sid, h)| RemoteSessionInfo {
                sid: sid.clone(),
                host: h.host.clone(),
                cwd: h.current_cwd(),
                is_foreground: false,
                connected: h.is_connected(),
                disconnect_reason: h.disconnect_reason(),
            })
            .collect()
    }
}
