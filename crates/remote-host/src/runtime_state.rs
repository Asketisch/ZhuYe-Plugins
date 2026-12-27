//! Sidecar 运行时共享上下文、原子文件读写与宿主反向 RPC 客户端。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};

use parking_lot::RwLock;
use tokio::sync::{Mutex, mpsc, oneshot, watch};
use zhuye_remote_ipc::{
    DownloadAccelSnapshot, HostReverseReq, HostReverseResp, RemoteConfig, RemoteToHostMsg,
    SidecarPushEvent,
};

/// 宿主反向请求发送通道类型。
pub type OutboundSender = mpsc::UnboundedSender<Vec<u8>>;

/// Sidecar 进程全局运行上下文（兼容多测试隔离实例各自构造）。
#[derive(Clone)]
pub struct SidecarState {
    inner: Arc<SidecarStateInner>,
}

struct SidecarStateInner {
    pub submodule_version: RwLock<String>,
    pub zhuye_home: RwLock<Option<PathBuf>>,
    pub is_isolated: RwLock<bool>,
    pub config: RwLock<RemoteConfig>,
    pub download_accel: RwLock<DownloadAccelSnapshot>,
    outbound: RwLock<Option<OutboundSender>>,
    next_rev_id: AtomicU64,
    pending_rev: Mutex<HashMap<u64, oneshot::Sender<Result<HostReverseResp, String>>>>,
    server_stop: Mutex<Option<watch::Sender<bool>>>,
    server_port: AtomicU16,
}

impl Default for SidecarState {
    fn default() -> Self {
        Self::new()
    }
}

impl SidecarState {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(SidecarStateInner {
                submodule_version: RwLock::new("0.1.27".to_string()),
                zhuye_home: RwLock::new(None),
                is_isolated: RwLock::new(false),
                config: RwLock::new(RemoteConfig::default()),
                download_accel: RwLock::new(DownloadAccelSnapshot::default()),
                outbound: RwLock::new(None),
                next_rev_id: AtomicU64::new(1),
                pending_rev: Mutex::new(HashMap::new()),
                server_stop: Mutex::new(None),
                server_port: AtomicU16::new(0),
            }),
        }
    }

    pub fn configure_hello(
        &self,
        submodule_version: String,
        zhuye_home: Option<String>,
        is_isolated: bool,
        config: RemoteConfig,
        download_accel: DownloadAccelSnapshot,
        outbound: OutboundSender,
    ) {
        *self.inner.submodule_version.write() = submodule_version;
        *self.inner.zhuye_home.write() = zhuye_home
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        *self.inner.is_isolated.write() = is_isolated;
        *self.inner.config.write() = config;
        *self.inner.download_accel.write() = download_accel;
        *self.inner.outbound.write() = Some(outbound);
    }

    /// 停机时释放共享的出站通道句柄，避免 `write_task.await` 因残留 `Arc` 克隆而永久阻塞。
    pub fn clear_outbound(&self) {
        *self.inner.outbound.write() = None;
    }

    /// 断链停机时立即唤醒并失败全部在途反向请求，避免调用方卡死至 60s 超时。
    pub async fn fail_pending_reverse(&self, reason: &str) {
        let pending = std::mem::take(&mut *self.inner.pending_rev.lock().await);
        for (_, waiter) in pending {
            let _ = waiter.send(Err(reason.to_string()));
        }
    }

    pub fn update_config(&self, config: RemoteConfig, accel: DownloadAccelSnapshot) {
        *self.inner.config.write() = config;
        *self.inner.download_accel.write() = accel;
    }

    pub fn config(&self) -> RemoteConfig {
        self.inner.config.read().clone()
    }

    pub fn download_accel(&self) -> DownloadAccelSnapshot {
        self.inner.download_accel.read().clone()
    }

    pub fn submodule_version(&self) -> String {
        self.inner.submodule_version.read().clone()
    }

    pub fn is_isolated(&self) -> bool {
        *self.inner.is_isolated.read()
    }

    /// 解析本 Sidecar 实例对应的 `$ZHUYE_HOME` 下的子路径（与测试隔离环境严格对齐）。
    pub fn data_path(&self, parts: &[&str]) -> Option<PathBuf> {
        let base = self
            .inner
            .zhuye_home
            .read()
            .clone()
            .or_else(default_zhuye_home)?;
        let mut p = base;
        for seg in parts {
            p.push(seg);
        }
        Some(p)
    }

    /// 向宿主推送单向异步事件。
    pub fn push_event(&self, event: SidecarPushEvent) {
        let Some(tx) = self.inner.outbound.read().clone() else {
            return;
        };
        if let Ok(bytes) = zhuye_remote_ipc::encode_frame(&RemoteToHostMsg::Push { event }) {
            let _ = tx.send(bytes);
        }
    }

    /// 发送反向请求到宿主并异步等待回应。
    pub async fn call_host(&self, req: HostReverseReq) -> Result<HostReverseResp, String> {
        let Some(tx) = self.inner.outbound.read().clone() else {
            return Err("Sidecar 尚未连接桌面宿主 IPC 通道".to_string());
        };
        let rev_id = self.inner.next_rev_id.fetch_add(1, Ordering::Relaxed);
        let (res_tx, res_rx) = oneshot::channel();
        self.inner.pending_rev.lock().await.insert(rev_id, res_tx);
        let bytes = match zhuye_remote_ipc::encode_frame(&RemoteToHostMsg::ReverseRequest {
            rev_id,
            req,
        }) {
            Ok(b) => b,
            Err(e) => {
                self.inner.pending_rev.lock().await.remove(&rev_id);
                return Err(e);
            }
        };
        if tx.send(bytes).is_err() {
            self.inner.pending_rev.lock().await.remove(&rev_id);
            return Err("写入宿主 IPC 通道失败（通道已关闭）".to_string());
        }
        // 在等待响应前立刻释放出站 sender 克隆，防止断链后在途请求拖住 write_task.await。
        drop(tx);
        match tokio::time::timeout(std::time::Duration::from_secs(60), res_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => {
                self.inner.pending_rev.lock().await.remove(&rev_id);
                Err("宿主反向响应通道提前断开".to_string())
            }
            Err(_) => {
                self.inner.pending_rev.lock().await.remove(&rev_id);
                Err("等待宿主反向响应超时".to_string())
            }
        }
    }

    /// 完成对应 `rev_id` 的宿主反向响应唤醒。
    pub async fn resolve_reverse_response(
        &self,
        rev_id: u64,
        result: Result<HostReverseResp, String>,
    ) {
        if let Some(waiter) = self.inner.pending_rev.lock().await.remove(&rev_id) {
            let _ = waiter.send(result);
        }
    }

    pub fn server_port(&self) -> Option<u16> {
        let p = self.inner.server_port.load(Ordering::Acquire);
        (p != 0).then_some(p)
    }

    pub fn set_server_port(&self, port: u16) {
        self.inner.server_port.store(port, Ordering::Release);
    }

    pub async fn set_server_stop(&self, stop_tx: Option<watch::Sender<bool>>) {
        *self.inner.server_stop.lock().await = stop_tx;
    }

    pub async fn take_server_stop(&self) -> Option<watch::Sender<bool>> {
        self.inner.server_stop.lock().await.take()
    }
}

fn default_zhuye_home() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("ZHUYE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    dirs::home_dir().map(|h| h.join(".zhuye"))
}

/// 进程内原子写文件（同目录临时文件 -> sync/rename 替换）。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::Builder::new()
        .prefix(".tmp-zhuye-")
        .tempfile_in(parent)?;
    use std::io::Write;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// 轻量 Base64 编码（无外部依赖，供 Windows PowerShell 流式传输使用）。
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 63] as char);
        out.push(TABLE[(n >> 12) & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n & 63] as char
        } else {
            '='
        });
    }
    out
}

/// 轻量 Base64 解码。
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.as_chunks::<4>().0;
    for (idx, chunk) in chunks.iter().enumerate() {
        let v0 = val(chunk[0])?;
        let v1 = val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        // 修复原因/依据：标准 Base64 禁止 `=X` 畸形填充以及在非末尾块出现 `=`。
        if pad2 && !pad3 {
            return None;
        }
        if (pad2 || pad3) && idx + 1 != chunks.len() {
            return None;
        }
        let v2 = if pad2 { 0 } else { val(chunk[2])? };
        let v3 = if pad3 { 0 } else { val(chunk[3])? };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !pad3 {
            out.push((n & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{base64_decode, base64_encode};

    #[test]
    fn base64_rejects_malformed_padding() {
        assert_eq!(base64_decode(&base64_encode(b"hi!")).unwrap(), b"hi!");
        assert_eq!(base64_decode(&base64_encode(b"hi")).unwrap(), b"hi");
        assert_eq!(base64_decode(&base64_encode(b"h")).unwrap(), b"h");
        assert!(base64_decode("AA=A").is_none());
        assert!(base64_decode("AA==AAAA").is_none());
    }
}
