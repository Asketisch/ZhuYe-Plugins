//! 烛夜 `remote-connect` Sidecar 核心库（Tailscale / P2P / SSH / HTTP 服务端 / MCP 工具）。

pub mod dispatch;
mod dispatch_io;
pub mod http_client;
pub mod ipc_client;
pub mod mcp;
pub mod p2p;
pub mod runtime_state;
pub mod server;
pub mod ssh;
pub mod tailscale;
pub mod win_process;
