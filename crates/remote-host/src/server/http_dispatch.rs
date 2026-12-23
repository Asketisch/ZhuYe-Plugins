//! `/status`、`/v1/identity`、`/v1/workspaces` 及通用 `/v1/*` 反向 RPC HTTP 分发。

use std::collections::HashMap;

use zhuye_remote_ipc::{HostReverseReq, HostReverseResp, TailscaleStatus};

use super::ServerContext;
use super::auth::json_err;
use super::mobile_api::build_identity_json;

pub(super) async fn dispatch_http(
    ctx: &ServerContext,
    ts_live: Option<TailscaleStatus>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &[u8],
) -> (u16, String) {
    let get_only = [
        "/status",
        "/v1/identity",
        "/v1/workspaces",
        "/v1/fs/browse",
        "/v1/sessions",
    ];
    if get_only.contains(&path) && method != "GET" {
        return json_err(405, &format!("method {method} not allowed; use GET {path}"));
    }

    let cfg = ctx.state.config();
    match (method, path) {
        ("GET", "/status") => {
            let host_status = match ctx.state.call_host(HostReverseReq::GetHostStatus).await {
                Ok(HostReverseResp::Json(v)) => v,
                _ => serde_json::json!({}),
            };
            let payload = serde_json::json!({
                "status": "ok",
                "ready": host_status.get("ready").and_then(|v| v.as_bool()).unwrap_or(true),
                "model": host_status.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                "workspace": host_status.get("workspace").and_then(|v| v.as_str()).unwrap_or(""),
                "active_agent": host_status.get("active_agent").and_then(|v| v.as_str()),
                "session_id": host_status.get("session_id").and_then(|v| v.as_str()),
                "share_workspaces": cfg.share_workspaces,
                "allow_remote_write": cfg.allow_remote_write,
                "mobile_web_enabled": cfg.enable_mobile_web,
                "trust_mode": cfg.trust_mode,
                "version": env!("CARGO_PKG_VERSION"),
                "submodule_version": ctx.state.submodule_version(),
            });
            (200, payload.to_string())
        }
        ("GET", "/v1/identity") => build_identity_json(ctx, ts_live).await,
        ("GET", "/v1/workspaces") => {
            if !cfg.share_workspaces {
                return (200, "[]".to_string());
            }
            match ctx
                .state
                .call_host(HostReverseReq::ListLocalSharedWorkspaces)
                .await
            {
                Ok(HostReverseResp::SharedWorkspaces(list)) => (
                    200,
                    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string()),
                ),
                Ok(_) => (200, "[]".to_string()),
                Err(e) => json_err(500, &e),
            }
        }
        _ => match ctx
            .state
            .call_host(HostReverseReq::LocalWorkspaceHttpRpc {
                method: method.to_string(),
                path: path.to_string(),
                query: query.clone(),
                body: body.to_vec(),
            })
            .await
        {
            Ok(HostReverseResp::HttpReply { status, body }) => (status, body),
            Ok(_) => json_err(500, "unexpected host reply for workspace rpc"),
            Err(e) => json_err(500, &e),
        },
    }
}
