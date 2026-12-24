//! `/status`、`/v1/identity`、`/v1/workspaces` 及通用 `/v1/*` 反向 RPC HTTP 分发。

use std::collections::HashMap;

use zhuye_remote_ipc::{HostReverseReq, HostReverseResp, TailscaleStatus};

use super::ServerContext;
use super::auth::json_err;
use super::mobile_api::{build_identity_json, build_status_json};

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
        // 复用 mobile_api::build_status_json，确保 share_workspaces=false 时脱敏路径与会话 ID。
        ("GET", "/status") => build_status_json(ctx).await,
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
