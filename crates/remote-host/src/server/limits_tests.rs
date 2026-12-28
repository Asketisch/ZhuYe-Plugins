//! HTTP 并发连接限流器（503）与畸形 Content-Length / Transfer-Encoding 解析（400）回归测试。

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zhuye_remote_ipc::{RemoteConfig, TailscaleTrustMode};

use super::http::parse_http_headers;
use super::limits::ConnectionLimiter;
use super::{WsRelayHub, start_with_limiter, start_with_options};
use crate::runtime_state::SidecarState;

fn isolated_state(cfg: RemoteConfig) -> SidecarState {
    let state = SidecarState::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    state.configure_hello("0.1.31".into(), None, true, cfg, Default::default(), tx);
    state
}

async fn send_raw(port: u16, req: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    match s.read_to_end(&mut buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset && !buf.is_empty() => {}
        Err(e) => panic!("read_to_end failed: {e}"),
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test]
async fn rejects_malformed_or_conflicting_content_length_and_te_headers() {
    for raw in [
        "GET /status HTTP/1.1\r\nHost: x\r\nContent-Length: abc\r\n\r\n",
        "GET /status HTTP/1.1\r\nHost: x\r\nContent-Length: +5\r\n\r\n",
        "GET /status HTTP/1.1\r\nHost: x\r\nContent-Length: -1\r\n\r\n",
        "POST /x HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nContent-Length: 10\r\n\r\n",
        "POST /x HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n",
        "POST /x HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\nContent-Length: 0\r\n\r\n",
    ] {
        let err = parse_http_headers(raw.as_bytes()).err().expect("must fail");
        assert_eq!(err.0, 400, "raw={raw:?}");
    }
    let ok = parse_http_headers(
        b"POST /x HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nContent-Length: 5\r\n\r\n",
    )
    .expect("matching duplicate CL ok");
    assert_eq!(ok.content_length, 5);

    let state = isolated_state(RemoteConfig {
        trust_mode: TailscaleTrustMode::TokenOnly,
        auth_token: Some("T".into()),
        ..Default::default()
    });
    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");
    let resp = send_raw(
        port,
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer T\r\nContent-Length: abc\r\n\r\n",
    )
    .await;
    assert!(
        resp.starts_with("HTTP/1.1 400 Bad Request"),
        "expected 400, got {resp:?}"
    );
    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn connection_limiter_returns_503_and_recovers_on_close() {
    let limiter = ConnectionLimiter::new(2, 1);
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let g1 = limiter.try_acquire(ip).expect("first ok");
    assert!(limiter.try_acquire(ip).is_none(), "per-ip cap enforced");
    let other_ip = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1));
    let g2 = limiter.try_acquire(other_ip).expect("other ip ok");
    let third_ip = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2));
    assert!(
        limiter.try_acquire(third_ip).is_none(),
        "global cap enforced"
    );
    drop(g1);
    drop(g2);

    let state = isolated_state(RemoteConfig {
        trust_mode: TailscaleTrustMode::TokenOnly,
        auth_token: Some("T".into()),
        ..Default::default()
    });
    let (port, stop_tx) = start_with_limiter(
        state,
        WsRelayHub::new(),
        0,
        false,
        ConnectionLimiter::new(2, 1),
    )
    .await
    .expect("bind");

    let held = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let overload = send_raw(
        port,
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        overload.starts_with("HTTP/1.1 503 Service Unavailable"),
        "expected 503, got {overload:?}"
    );
    drop(held);
    tokio::time::sleep(Duration::from_millis(80)).await;
    let recovered = send_raw(
        port,
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        recovered.starts_with("HTTP/1.1 401 Unauthorized"),
        "expected recovery after release (401 without token), got {recovered:?}"
    );
    let _ = stop_tx.send(true);
}

#[test]
fn auth_rate_limiter_blocks_after_five_failures_and_clears_on_success() {
    use std::time::Instant;
    let ip = IpAddr::V4(Ipv4Addr::new(100, 64, 9, 9));
    let base = Instant::now();
    for _ in 0..super::AUTH_MAX_FAILURES {
        assert!(super::check_auth_rate_limit(ip, base));
        super::record_auth_result(ip, false, base);
    }
    assert!(
        !super::check_auth_rate_limit(ip, base + Duration::from_secs(10)),
        "第 6 次尝试在窗口内应被限流拦截"
    );
    // 窗口过期后恢复允许。
    assert!(super::check_auth_rate_limit(
        ip,
        base + super::AUTH_WINDOW + Duration::from_secs(1)
    ));
    // 成功登录清零计数。
    super::record_auth_result(ip, false, base);
    super::record_auth_result(ip, true, base);
    assert!(super::check_auth_rate_limit(ip, base));
}
