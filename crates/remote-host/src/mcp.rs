//! `zhuye-remote-host --mcp` stdio JSON-RPC 2.0 工具服务（供插件 `.mcp.json` 按需拉起）。

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::p2p::P2pManager;
use crate::runtime_state::SidecarState;
use crate::{p2p, ssh, tailscale};

const MAX_MCP_LINE_BYTES: usize = 1024 * 1024;
const MAX_MCP_OUTPUT_BYTES: usize = 128 * 1024;

fn tool_definitions() -> Value {
    json!([
        {
            "name": "tailscale_status",
            "description": "检测本机 Tailscale 运行态、本机 IPv4/IPv6 与同账户对端设备列表",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "tailscale_probe_peer",
            "description": "通过 Tailscale IP / *.ts.net URL 探测并拉取对端 ZhuYe 桌面端共享工作区列表（不自动发送本机口令）",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "对端 Tailscale IP / IP:port / *.ts.net URL，如 100.107.6.115:4732" },
                    "token": { "type": "string", "description": "可选：显式指定对端独立认证口令" }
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
            let peer_token = args.get("token").and_then(|v| v.as_str());
            let peer =
                p2p::mesh::probe_manual_peer_mcp(state, p2p_mgr, target, None, peer_token).await?;
            serde_json::to_value(peer).map_err(|e| e.to_string())
        }
        "remote_list_ssh_hosts" => {
            let hosts = ssh::hosts::load_hosts(state);
            serde_json::to_value(hosts).map_err(|e| e.to_string())
        }
        _ => Err(format!("未知工具: {name}")),
    }
}

/// 异步读取单行 JSON-RPC 帧并施加字节上限，超限时排空至换行并报错，防止无界行 OOM。
async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    let mut overflowed = false;
    loop {
        let avail = reader
            .fill_buf()
            .await
            .map_err(|e| format!("读取 stdin 失败: {e}"))?;
        if avail.is_empty() {
            if overflowed {
                return Err(format!("请求行超过上限（{max_bytes} 字节）"));
            }
            if buf.is_empty() {
                return Ok(None);
            }
            return String::from_utf8(buf)
                .map(Some)
                .map_err(|e| format!("请求行非有效 UTF-8: {e}"));
        }
        let nl_pos = avail.iter().position(|&b| b == b'\n');
        let take = nl_pos.map_or(avail.len(), |i| i + 1);
        if !overflowed {
            if buf.len() + take > max_bytes {
                overflowed = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&avail[..take]);
            }
        }
        reader.consume(take);
        if nl_pos.is_some() {
            if overflowed {
                return Err(format!("请求行超过上限（{max_bytes} 字节）"));
            }
            return String::from_utf8(buf)
                .map(Some)
                .map_err(|e| format!("请求行非有效 UTF-8: {e}"));
        }
    }
}

fn truncate_output_utf8(mut text: String, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push_str("\n...(输出已超过 128 KiB 上限并截断)");
    text
}

/// 运行 stdio JSON-RPC 2.0 MCP 服务器直到 EOF。
pub async fn run_mcp_stdio() -> Result<(), String> {
    let state = SidecarState::new();
    let p2p_mgr = P2pManager::new();
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();

    loop {
        let line = match read_bounded_line(&mut reader, MAX_MCP_LINE_BYTES).await {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(err) => {
                tracing::warn!(target: "zhuye_remote_host", "忽略异常 MCP 输入行: {err}");
                continue;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = req.get("id").cloned();
        // 修复原因/依据：JSON-RPC 2.0 规定无 id 字段的消息为通知，服务器不得回发响应。
        if id.is_none() {
            continue;
        }
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        let reply = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "remote-connect",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let content = match run_tool(name, &args, &state, &p2p_mgr).await {
                    Ok(v) => {
                        let text = truncate_output_utf8(
                            serde_json::to_string_pretty(&v).unwrap_or_default(),
                            MAX_MCP_OUTPUT_BYTES,
                        );
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        })
                    }
                    Err(e) => json!({
                        "content": [{ "type": "text", "text": truncate_output_utf8(e, MAX_MCP_OUTPUT_BYTES) }],
                        "isError": true
                    }),
                };
                json!({ "jsonrpc": "2.0", "id": id, "result": content })
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        let mut line_out = serde_json::to_string(&reply).map_err(|e| e.to_string())?;
        line_out.push('\n');
        stdout
            .write_all(line_out.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdout.flush().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}
