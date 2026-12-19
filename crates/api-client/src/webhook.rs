//! 轻量级本地 HTTP Webhook / OAuth 回调捕获器与环境配置存储。

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::ApiConfig;

const MAX_CAPTURED_EVENTS: usize = 100;

/// 单次捕获到的 Webhook 请求快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedWebhookRequest {
    pub listener_id: String,
    pub captured_at: String,
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

struct ListenerHandle {
    url: String,
    shutdown: Option<oneshot::Sender<()>>,
}

/// 进程内 Webhook 监听器与环状捕获缓冲。
#[derive(Default)]
pub struct WebhookHub {
    listeners: Mutex<BTreeMap<String, ListenerHandle>>,
    events: Arc<Mutex<VecDeque<CapturedWebhookRequest>>>,
}

impl WebhookHub {
    /// 启动一个仅绑定 `127.0.0.1` 的临时 HTTP 监听端口。
    pub async fn start_listener(&self, requested_port: u16) -> Result<Value, String> {
        let listener = TcpListener::bind(("127.0.0.1", requested_port))
            .await
            .map_err(|e| format!("绑定本地 Webhook 端口失败: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("获取绑定端口失败: {e}"))?;
        let id = format!("wh-{}", &uuid::Uuid::new_v4().to_string()[..8]);
        let url = format!("http://{addr}");
        let (tx, mut rx) = oneshot::channel::<()>();
        let events = Arc::clone(&self.events);
        let id_clone = id.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accept_res = listener.accept() => {
                        let Ok((stream, _)) = accept_res else {
                            continue;
                        };
                        let ev_buf = Arc::clone(&events);
                        let lid = id_clone.clone();
                        tokio::spawn(async move {
                            handle_webhook_conn(stream, lid, ev_buf).await;
                        });
                    }
                }
            }
        });

        self.listeners.lock().insert(
            id.clone(),
            ListenerHandle {
                url: url.clone(),
                shutdown: Some(tx),
            },
        );

        Ok(json!({
            "listenerId": id,
            "url": url,
            "status": "listening",
        }))
    }

    /// 列出已捕获请求（支持按 listener_id、path 过滤与可选清空）。
    pub fn inspect(
        &self,
        listener_id: Option<&str>,
        path_contains: Option<&str>,
        limit: usize,
        clear: bool,
    ) -> Value {
        let active: Vec<Value> = self
            .listeners
            .lock()
            .iter()
            .map(|(id, h)| json!({ "listenerId": id, "url": h.url }))
            .collect();
        let mut guard = self.events.lock();
        let captured: Vec<CapturedWebhookRequest> = guard
            .iter()
            .rev()
            .filter(|ev| listener_id.is_none_or(|id| ev.listener_id == id))
            .filter(|ev| path_contains.is_none_or(|sub| ev.path.contains(sub)))
            .take(limit)
            .cloned()
            .collect();
        if clear {
            guard.clear();
        }
        json!({
            "activeListeners": active,
            "count": captured.len(),
            "events": captured,
        })
    }

    /// 停止指定或全部监听器。
    pub fn stop(&self, listener_id: Option<&str>) -> Value {
        let mut guard = self.listeners.lock();
        let mut stopped = Vec::new();
        if let Some(id) = listener_id {
            if let Some(mut h) = guard.remove(id) {
                if let Some(tx) = h.shutdown.take() {
                    let _ = tx.send(());
                }
                stopped.push(id.to_string());
            }
        } else {
            for (id, mut h) in std::mem::take(&mut *guard) {
                if let Some(tx) = h.shutdown.take() {
                    let _ = tx.send(());
                }
                stopped.push(id);
            }
        }
        json!({ "stopped": stopped })
    }
}

async fn handle_webhook_conn(
    stream: tokio::net::TcpStream,
    listener_id: String,
    events: Arc<Mutex<VecDeque<CapturedWebhookRequest>>>,
) {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut headers = BTreeMap::new();
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key_lc = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key_lc == "content-length" {
                content_len = val.parse::<usize>().unwrap_or(0).min(256 * 1024);
            }
            headers.insert(key_lc, val);
        }
    }

    let mut body_bytes = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body_bytes).await.is_err() {
        body_bytes.clear();
    }
    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    {
        let mut guard = events.lock();
        if guard.len() >= MAX_CAPTURED_EVENTS {
            guard.pop_front();
        }
        guard.push_back(CapturedWebhookRequest {
            listener_id,
            captured_at: Utc::now().to_rfc3339(),
            method,
            path,
            headers,
            body,
        });
    }

    let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
    let _ = write_half.write_all(resp.as_bytes()).await;
    let _ = write_half.flush().await;
}

/// 读取或更新环境档案文件（`$ZHUYE_HOME/api-client/envs.json`）。
pub fn load_envs() -> BTreeMap<String, BTreeMap<String, String>> {
    let path = ApiConfig::env_store_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_envs(envs: &BTreeMap<String, BTreeMap<String, String>>) -> Result<(), String> {
    let path = ApiConfig::env_store_path();
    let bytes = serde_json::to_vec_pretty(envs).map_err(|e| e.to_string())?;
    atomic_write_bytes(&path, &bytes)
}

/// 将字符串中的 `{{key}}` 替换为环境档案中的变量值。
pub fn interpolate_vars(raw: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = raw.to_string();
    for (k, v) in vars {
        let needle = format!("{{{{{k}}}}}");
        if out.contains(&needle) {
            out = out.replace(&needle, v);
        }
    }
    out
}

/// 对可能是密钥的变量值做遮蔽展示。
pub fn redact_env_map(vars: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    vars.iter()
        .map(|(k, v)| {
            let kl = k.to_ascii_lowercase();
            let sensitive = kl.contains("token")
                || kl.contains("secret")
                || kl.contains("key")
                || kl.contains("pass")
                || kl.contains("auth");
            let display = if sensitive && v.len() > 6 {
                format!("{}***{}", &v[..2], &v[v.len() - 2..])
            } else if sensitive {
                "***".to_string()
            } else {
                v.clone()
            };
            (k.clone(), display)
        })
        .collect()
}
