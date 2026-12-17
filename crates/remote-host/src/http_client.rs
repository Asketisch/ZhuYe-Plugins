//! Tailscale P2P 直连 HTTP 客户端池。
//!
//! 关键修复：显式 `.no_proxy()` 彻底绕过系统 HTTP/SOCKS 代理（例如 Clash/Mihomo `127.0.0.1:7897`
//! 常未把 `100.64.0.0/10`、`fd7a:115c:a1e0::/48`、`*.ts.net` 纳入例外列表），并开启长连接池与 TCP 保活
//! 消除 DERP 高延迟链路下每次请求重新握手的额外 RTT。

use std::sync::OnceLock;
use std::time::Duration;

fn build_direct_pool(total_timeout: Duration, connect_timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(connect_timeout)
        .timeout(total_timeout)
        .pool_max_idle_per_host(8)
        .pool_idle_timeout(Duration::from_secs(45))
        .tcp_keepalive(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "构建 Tailscale 直连 HTTP 连接池失败，回退默认配置");
            reqwest::Client::new()
        })
}

/// 节点探测与轻量元数据请求池（10s 总超时，6s 建连超时，适配 DERP 中继波动）。
pub(crate) fn p2p_fast_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| build_direct_pool(Duration::from_secs(10), Duration::from_secs(6)))
}

/// 工作区文件、源码检索与 Git 代理请求池（25s 总超时）。
pub(crate) fn p2p_ops_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| build_direct_pool(Duration::from_secs(25), Duration::from_secs(6)))
}
