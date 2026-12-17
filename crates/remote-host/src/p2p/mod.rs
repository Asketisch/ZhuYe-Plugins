//! Tailscale P2P HTTP/WS 客户端、多候选拓扑探测、手动 IP 直连与对端会话管理。

pub mod client;
pub mod mesh;
pub mod probe;
pub mod pty_client;
pub mod ws_client;

#[cfg(test)]
mod tests;

pub use mesh::P2pManager;
