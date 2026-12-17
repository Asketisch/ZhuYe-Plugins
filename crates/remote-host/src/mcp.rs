//! `zhuye-remote-host --mcp` stdio JSON-RPC 2.0 工具服务（供插件 `.mcp.json` 按需拉起）。

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::p2p::P2pManager;
use crate::runtime_state::SidecarState;
use crate::{p2p, ssh, tailscale};

fn tool_definitions() -> Value {
    json!([
        {
            "name": "tailscale_status",
            "description": "检测本机 Tailscale 运行态、本机 IPv4/IPv6 与同账户对端设备列表",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "tailscale_probe_peer",
            "description": "通过 Tailscale IP / IP:port / URL 直接探测并拉取对端 ZhuYe 桌面端共享工作区列表",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "对端 IP / IP:port / URL，如 100.107.6.115:4732" }
                },
                "required": ["target"]
            }
        },
        {
            "name": "remote_list_ssh_hosts",
            "description": "列出当前配置的 SSH 远程主机清单（不含密码）",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }
    ])
}

async fn run_tool(
    name: &str,
    args: &Value,
    state: &SidecarState,
    p2p_mgr: &P2pManager,
) -> Result<Value, String> {
    match name {
        "tailscale_status" => {
            let st = tailscale::detect().await;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }
        "tailscale_probe_peer" => {
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "缺少 target 参数".to_string())?;
            let peer = p2p::mesh::probe_manual_peer(state, p2p_mgr, target, None).await?;
            serde_json::to_value(peer).map_err(|e| e.to_string())
        }
        "remote_list_ssh_hosts" => {
            let hosts = ssh::hosts::load_hosts(state);
            serde_json::to_value(hosts).map_err(|e| e.to_string())
        }
        _ => Err(format!("未知工具: {name}")),
    }
}

/// 运行 stdio JSON-RPC 2.0 MCP 服务器直到 EOF。
pub async fn run_mcp_stdio() -> Result<(), String> {
    let state = SidecarState::new();
    let p2p_mgr = P2pManager::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        let reply = match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "remote-connect",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })),
            "notifications/initialized" => None,
            "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            })),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let content = match run_tool(name, &args, &state, &p2p_mgr).await {
                    Ok(v) => json!({
                        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
                        "isError": false
                    }),
                    Err(e) => json!({
                        "content": [{ "type": "text", "text": e }],
                        "isError": true
                    }),
                };
                Some(json!({ "jsonrpc": "2.0", "id": id, "result": content }))
            }
            _ if id.is_some() => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            })),
            _ => None,
        };

        if let Some(msg) = reply {
            let mut line_out = serde_json::to_string(&msg).map_err(|e| e.to_string())?;
            line_out.push('\n');
            stdout
                .write_all(line_out.as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            stdout.flush().await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
