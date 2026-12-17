//! Tailscale 检测、多候选二进制解析、网卡 100.64.0.0/10 兜底与 WHOIS 同用户校验。

pub mod probe;
pub mod whois;

pub use probe::{
    daemon_command_preview, detect, parse_status_json, resolve_tailscale_bin,
    resolve_tailscale_candidates,
};
pub use whois::{TailscaleWhoisInfo, is_tailscale_or_loopback_ip, verify_same_user_peer};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
