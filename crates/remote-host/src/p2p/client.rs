//! Tailscale P2P HTTP RPC 客户端 —— 复用 `.no_proxy()` Keep-Alive 连接池直连 `/v1/*`。

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use zhuye_protocol::{RolloutRecord, SessionInfo};
use zhuye_remote_ipc::{
    RemoteDirBrowseListing, SharedWorkspaceEntry, TailscalePeerEndpoint, TailscalePeerIdentity,
    WorkspaceRpcKind,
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

async fn decode_response<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T, String> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取对端响应失败: {e}"))?;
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
) -> Result<T, String> {
    let mut req = p2p_fast_client().get(endpoint_url(base_url, path));
    if let Some(tok) = auth_token.filter(|t| !t.trim().is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("连接对端 {display_name} ({base_url}) 失败: {e}"))?;
    decode_response(resp).await
}

async fn post_json<B: Serialize, T: DeserializeOwned>(
    ep: &TailscalePeerEndpoint,
    path: &str,
    body: &B,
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
    decode_response(resp).await
}

pub async fn fetch_identity_at(
    base_url: &str,
    display_name: &str,
    auth_token: Option<&str>,
) -> Result<TailscalePeerIdentity, String> {
    get_json_at(base_url, display_name, auth_token, "/v1/identity").await
}

pub async fn fetch_workspaces_at(
    base_url: &str,
    display_name: &str,
    auth_token: Option<&str>,
) -> Result<Vec<SharedWorkspaceEntry>, String> {
    get_json_at(base_url, display_name, auth_token, "/v1/workspaces").await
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
    get_json_at(&ep.base_url, &ep.display_name, ep.auth_token.as_deref(), &q).await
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
    )
    .await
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
            )
            .await
        }
        WorkspaceRpcKind::FsRead { path } => {
            post_json(
                ep,
                "/v1/fs/read",
                &serde_json::json!({ "workspace": cwd, "path": path }),
            )
            .await
        }
        WorkspaceRpcKind::FsWrite { path, content } => {
            post_json(
                ep,
                "/v1/fs/write",
                &serde_json::json!({ "workspace": cwd, "path": path, "content": content }),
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
            )
            .await
        }
        WorkspaceRpcKind::GitStatus => {
            post_json(
                ep,
                "/v1/git/status",
                &serde_json::json!({ "workspace": cwd }),
            )
            .await
        }
        WorkspaceRpcKind::GitDiff { staged } => {
            post_json(
                ep,
                "/v1/git/diff",
                &serde_json::json!({ "workspace": cwd, "staged": staged }),
            )
            .await
        }
        WorkspaceRpcKind::GitWorkingDiff => {
            post_json(
                ep,
                "/v1/git/working-diff",
                &serde_json::json!({ "workspace": cwd }),
            )
            .await
        }
        WorkspaceRpcKind::GitLog { limit } => {
            post_json(
                ep,
                "/v1/git/log",
                &serde_json::json!({ "workspace": cwd, "limit": limit }),
            )
            .await
        }
        WorkspaceRpcKind::GitStage { paths } => {
            let _: Value = post_json(
                ep,
                "/v1/git/stage",
                &serde_json::json!({ "workspace": cwd, "paths": paths }),
            )
            .await?;
            Ok(Value::Null)
        }
        WorkspaceRpcKind::GitUnstage { paths } => {
            let _: Value = post_json(
                ep,
                "/v1/git/unstage",
                &serde_json::json!({ "workspace": cwd, "paths": paths }),
            )
            .await?;
            Ok(Value::Null)
        }
        WorkspaceRpcKind::GitCommit { message } => {
            post_json(
                ep,
                "/v1/git/commit",
                &serde_json::json!({ "workspace": cwd, "message": message }),
            )
            .await
        }
        WorkspaceRpcKind::GitBranches => {
            post_json(
                ep,
                "/v1/git/branches",
                &serde_json::json!({ "workspace": cwd }),
            )
            .await
        }
        WorkspaceRpcKind::GitCheckout { branch } => {
            let _: Value = post_json(
                ep,
                "/v1/git/checkout",
                &serde_json::json!({ "workspace": cwd, "branch": branch }),
            )
            .await?;
            Ok(Value::Null)
        }
        WorkspaceRpcKind::GitWorktreesList => {
            post_json(
                ep,
                "/v1/git/worktrees",
                &serde_json::json!({ "workspace": cwd }),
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
            )
            .await?;
            Ok(Value::Null)
        }
    }
}
