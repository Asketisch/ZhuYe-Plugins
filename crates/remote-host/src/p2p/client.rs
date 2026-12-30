//! Tailscale P2P HTTP RPC 客户端 —— 复用 `.no_proxy()` Keep-Alive 连接池直连 `/v1/*`。

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use zhuye_protocol::{RolloutRecord, SessionInfo};
use zhuye_remote_ipc::{
    LiveSessionSummary, RemoteDirBrowseListing, SharedWorkspaceEntry, TailscalePeerEndpoint,
    TailscalePeerIdentity, WorkspaceRpcKind,
};

use crate::http_client::{p2p_fast_client, p2p_ops_client};

/// URL query parameter percent 编码。
pub fn encode_query_val(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for b in raw.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn endpoint_url(base_url: &str, path: &str) -> String {
    format!("{}{}", base_url.trim_end_matches('/'), path)
}

/// 常规 P2P JSON 接口响应体上限（4 MiB）。
pub(crate) const MAX_P2P_SMALL_RESP_BYTES: usize = 4 * 1024 * 1024;
/// 大文本 P2P 接口（diff / records）响应体上限（12 MiB，与 `remote-ipc` 16 MiB 帧上限对齐）。
pub(crate) const MAX_P2P_LARGE_RESP_BYTES: usize = 12 * 1024 * 1024;

pub(crate) async fn read_bounded_text(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<(reqwest::StatusCode, String), String> {
    let status = resp.status();
    if let Some(cl) = resp.content_length()
        && cl > max_bytes as u64
    {
        return Err(format!(
            "对端响应体过大（{} bytes > {} bytes 上限）",
            cl, max_bytes
        ));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取对端响应失败: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("对端响应体超过 {max_bytes} bytes 上限，已中止读取"));
        }
        buf.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(buf).map_err(|e| format!("对端响应非合法 UTF-8: {e}"))?;
    Ok((status, text))
}

async fn decode_response<T: DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    let (status, text) = read_bounded_text(resp, max_bytes).await?;
    if !status.is_success() {
        if let Ok(v) = serde_json::from_str::<Value>(&text)
            && let Some(msg) = v.get("error").and_then(|e| e.as_str())
        {
            return Err(format!("对端返回 {}: {msg}", status.as_u16()));
        }
        return Err(format!("对端返回 HTTP {}: {text}", status.as_u16()));
    }
    serde_json::from_str(&text).map_err(|e| format!("解析对端 JSON 失败: {e}"))
}

async fn get_json_at<T: DeserializeOwned>(
    base_url: &str,
    display_name: &str,
    auth_token: Option<&str>,
    path: &str,
    max_bytes: usize,
) -> Result<T, String> {
    let mut req = p2p_fast_client().get(endpoint_url(base_url, path));
    if let Some(tok) = auth_token.filter(|t| !t.trim().is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("连接对端 {display_name} ({base_url}) 失败: {e}"))?;
    decode_response(resp, max_bytes).await
}

async fn post_json<B: Serialize, T: DeserializeOwned>(
    ep: &TailscalePeerEndpoint,
    path: &str,
    body: &B,
    max_bytes: usize,
) -> Result<T, String> {
    let mut req = p2p_ops_client()
        .post(endpoint_url(&ep.base_url, path))
        .json(body);
    if let Some(tok) = ep.auth_token.as_deref().filter(|t| !t.trim().is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("请求对端 {} 失败: {e}", ep.display_name))?;
    decode_response(resp, max_bytes).await
}

pub async fn fetch_identity_at(
    base_url: &str,
    display_name: &str,
    auth_token: Option<&str>,
) -> Result<TailscalePeerIdentity, String> {
    get_json_at(
        base_url,
        display_name,
        auth_token,
        "/v1/identity",
        MAX_P2P_SMALL_RESP_BYTES,
    )
    .await
}

pub async fn fetch_workspaces_at(
    base_url: &str,
    display_name: &str,
    auth_token: Option<&str>,
) -> Result<Vec<SharedWorkspaceEntry>, String> {
    get_json_at(
        base_url,
        display_name,
        auth_token,
        "/v1/workspaces",
        MAX_P2P_SMALL_RESP_BYTES,
    )
    .await
}

pub async fn browse_dirs(
    ep: &TailscalePeerEndpoint,
    path: Option<&str>,
) -> Result<RemoteDirBrowseListing, String> {
    let q = match path
        .map(|s| s.trim_matches(['\r', '\n']))
        .filter(|s| !s.is_empty())
    {
        Some(p) => format!("/v1/fs/browse?path={}", encode_query_val(p)),
        None => "/v1/fs/browse".to_string(),
    };
    get_json_at(
        &ep.base_url,
        &ep.display_name,
        ep.auth_token.as_deref(),
        &q,
        MAX_P2P_SMALL_RESP_BYTES,
    )
    .await
}

pub async fn list_sessions(
    ep: &TailscalePeerEndpoint,
    workspace: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<SessionInfo>, String> {
    let mut params = Vec::new();
    if let Some(ws) = workspace.filter(|s| !s.is_empty()) {
        params.push(format!("workspace={}", encode_query_val(ws)));
    }
    if let Some(l) = limit {
        params.push(format!("limit={l}"));
    }
    if let Some(o) = offset {
        params.push(format!("offset={o}"));
    }
    let path = if params.is_empty() {
        "/v1/sessions".to_string()
    } else {
        format!("/v1/sessions?{}", params.join("&"))
    };
    get_json_at(
        &ep.base_url,
        &ep.display_name,
        ep.auth_token.as_deref(),
        &path,
        MAX_P2P_SMALL_RESP_BYTES,
    )
    .await
}

pub async fn replay_records(
    ep: &TailscalePeerEndpoint,
    sid: &str,
) -> Result<Vec<RolloutRecord>, String> {
    let path = format!("/v1/sessions/{}/records", encode_query_val(sid));
    get_json_at(
        &ep.base_url,
        &ep.display_name,
        ep.auth_token.as_deref(),
        &path,
        MAX_P2P_LARGE_RESP_BYTES,
    )
    .await
}

async fn get_json_with_fallback<T: DeserializeOwned>(
    ep: &TailscalePeerEndpoint,
    primary_path: &str,
    fallback_path: &str,
    max_bytes: usize,
) -> Result<T, String> {
    let send = |path: &str| {
        let mut req = p2p_fast_client().get(endpoint_url(&ep.base_url, path));
        if let Some(tok) = ep.auth_token.as_deref().filter(|t| !t.trim().is_empty()) {
            req = req.bearer_auth(tok);
        }
        req.send()
    };
    let resp = send(primary_path)
        .await
        .map_err(|e| format!("连接对端 {} ({}) 失败: {e}", ep.display_name, ep.base_url))?;
    // 修复原因/依据：旧版本对端未暴露 /v1/live-sessions 与 /v1/sessions/{sid}/snapshot 时回退到 /mobile/api/* 路由，保持跨版本兼容。
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        let fb_resp = send(fallback_path)
            .await
            .map_err(|e| format!("连接对端 {} ({}) 失败: {e}", ep.display_name, ep.base_url))?;
        return decode_response(fb_resp, max_bytes).await;
    }
    decode_response(resp, max_bytes).await
}

/// 拉取对端当前已打开的实时会话摘要列表（优先 `/v1/live-sessions`，404 时回退 `/mobile/api/live-sessions`）。
pub async fn list_live_sessions(
    ep: &TailscalePeerEndpoint,
) -> Result<Vec<LiveSessionSummary>, String> {
    get_json_with_fallback(
        ep,
        "/v1/live-sessions",
        "/mobile/api/live-sessions",
        MAX_P2P_SMALL_RESP_BYTES,
    )
    .await
}

/// 拉取对端指定会话快照（优先 `/v1/sessions/{sid}/snapshot`，404 时回退 `/mobile/api/sessions/{sid}/snapshot`）。
pub async fn fetch_session_snapshot(
    ep: &TailscalePeerEndpoint,
    sid: &str,
    workspace: Option<&str>,
) -> Result<Value, String> {
    let encoded_sid = encode_query_val(sid);
    let suffix = match workspace
        .map(|s| s.trim_matches(['\r', '\n', '\0']))
        .filter(|s| !s.trim().is_empty())
    {
        Some(ws) => format!("?workspace={}", encode_query_val(ws)),
        None => String::new(),
    };
    let primary = format!("/v1/sessions/{encoded_sid}/snapshot{suffix}");
    let fallback = format!("/mobile/api/sessions/{encoded_sid}/snapshot{suffix}");
    get_json_with_fallback(ep, &primary, &fallback, MAX_P2P_LARGE_RESP_BYTES).await
}

/// 分发所有 `/v1/{fs,search,git}/*` 工作区透明代理调用。
pub async fn dispatch_workspace_rpc(
    ep: &TailscalePeerEndpoint,
    cwd: &str,
    kind: WorkspaceRpcKind,
) -> Result<Value, String> {
    match kind {
        WorkspaceRpcKind::FsList { path, max_depth } => {
            post_json(
                ep,
                "/v1/fs/list",
                &serde_json::json!({ "workspace": cwd, "path": path, "max_depth": max_depth }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::FsRead { path } => {
            post_json(
                ep,
                "/v1/fs/read",
                &serde_json::json!({ "workspace": cwd, "path": path }),
                MAX_P2P_LARGE_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::FsWrite { path, content } => {
            post_json(
                ep,
                "/v1/fs/write",
                &serde_json::json!({ "workspace": cwd, "path": path, "content": content }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::Search {
            query,
            path,
            max_results,
            rank,
        } => {
            post_json(
                ep,
                "/v1/search",
                &serde_json::json!({
                    "workspace": cwd,
                    "query": query,
                    "path": path,
                    "max_results": max_results,
                    "rank": rank,
                }),
                MAX_P2P_LARGE_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitStatus => {
            post_json(
                ep,
                "/v1/git/status",
                &serde_json::json!({ "workspace": cwd }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitDiff { staged } => {
            post_json(
                ep,
                "/v1/git/diff",
                &serde_json::json!({ "workspace": cwd, "staged": staged }),
                MAX_P2P_LARGE_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitWorkingDiff => {
            post_json(
                ep,
                "/v1/git/working-diff",
                &serde_json::json!({ "workspace": cwd }),
                MAX_P2P_LARGE_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitLog { limit } => {
            post_json(
                ep,
                "/v1/git/log",
                &serde_json::json!({ "workspace": cwd, "limit": limit }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitStage { paths } => {
            let _: Value = post_json(
                ep,
                "/v1/git/stage",
                &serde_json::json!({ "workspace": cwd, "paths": paths }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await?;
            Ok(Value::Null)
        }
        WorkspaceRpcKind::GitUnstage { paths } => {
            let _: Value = post_json(
                ep,
                "/v1/git/unstage",
                &serde_json::json!({ "workspace": cwd, "paths": paths }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await?;
            Ok(Value::Null)
        }
        WorkspaceRpcKind::GitCommit { message } => {
            post_json(
                ep,
                "/v1/git/commit",
                &serde_json::json!({ "workspace": cwd, "message": message }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitBranches => {
            post_json(
                ep,
                "/v1/git/branches",
                &serde_json::json!({ "workspace": cwd }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitCheckout { branch } => {
            let _: Value = post_json(
                ep,
                "/v1/git/checkout",
                &serde_json::json!({ "workspace": cwd, "branch": branch }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await?;
            Ok(Value::Null)
        }
        WorkspaceRpcKind::GitWorktreesList => {
            post_json(
                ep,
                "/v1/git/worktrees",
                &serde_json::json!({ "workspace": cwd }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitWorktreeCreate { name, branch, path } => {
            post_json(
                ep,
                "/v1/git/worktrees/create",
                &serde_json::json!({
                    "workspace": cwd,
                    "name": name,
                    "branch": branch,
                    "path": path,
                }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await
        }
        WorkspaceRpcKind::GitWorktreeRemove { path, force } => {
            let _: Value = post_json(
                ep,
                "/v1/git/worktrees/remove",
                &serde_json::json!({
                    "workspace": cwd,
                    "path": path,
                    "force": force,
                }),
                MAX_P2P_SMALL_RESP_BYTES,
            )
            .await?;
            Ok(Value::Null)
        }
    }
}
