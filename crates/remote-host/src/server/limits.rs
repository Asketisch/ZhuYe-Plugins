//! HTTP/WS 并发连接上限与单 IP 连接计数限流器（防止连接数耗尽资源）。

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use parking_lot::Mutex;

/// 服务端允许的全局最大并发 TCP 连接数（含 HTTP Keep-Alive 与 WS 长连接）。
pub(super) const MAX_TOTAL_CONNECTIONS: usize = 128;
/// 单个来源 IP 允许的最大并发 TCP 连接数。
pub(super) const MAX_CONNECTIONS_PER_IP: usize = 32;

struct LimiterState {
    total: usize,
    per_ip: HashMap<IpAddr, usize>,
}

/// 线程安全的连接限流器；配合 [`ConnectionGuard`] 在连接任务退出时自动释放名额。
#[derive(Clone)]
pub(super) struct ConnectionLimiter {
    max_total: usize,
    max_per_ip: usize,
    state: Arc<Mutex<LimiterState>>,
}

pub(super) struct ConnectionGuard {
    limiter: ConnectionLimiter,
    ip: IpAddr,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        let mut guard = self.limiter.state.lock();
        guard.total = guard.total.saturating_sub(1);
        if let Some(count) = guard.per_ip.get_mut(&self.ip) {
            if *count <= 1 {
                guard.per_ip.remove(&self.ip);
            } else {
                *count -= 1;
            }
        }
    }
}

impl ConnectionLimiter {
    pub(super) fn new(max_total: usize, max_per_ip: usize) -> Self {
        Self {
            max_total,
            max_per_ip,
            state: Arc::new(Mutex::new(LimiterState {
                total: 0,
                per_ip: HashMap::new(),
            })),
        }
    }

    pub(super) fn default_limits() -> Self {
        Self::new(MAX_TOTAL_CONNECTIONS, MAX_CONNECTIONS_PER_IP)
    }

    pub(super) fn try_acquire(&self, ip: IpAddr) -> Option<ConnectionGuard> {
        let mut guard = self.state.lock();
        if guard.total >= self.max_total {
            return None;
        }
        let current_ip = guard.per_ip.get(&ip).copied().unwrap_or(0);
        if current_ip >= self.max_per_ip {
            return None;
        }
        guard.total += 1;
        *guard.per_ip.entry(ip).or_insert(0) += 1;
        Some(ConnectionGuard {
            limiter: self.clone(),
            ip,
        })
    }
}
