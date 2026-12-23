//! S1 / S2 / M3 / M4 专项回归测试：非回环 `/v1/identity`、回环/反代鉴权、非法 Content-Length 与并发限流。

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zhuye_remote_ipc::{RemoteConfig, TailscaleTrustMode};

use super::auth::{AuthOutcome, authorize_request_with, is_proxied_request};
use super::http::parse_http_headers;
use super::limits::ConnectionLimiter;
use super::{WsRelayHub, should_fetch_tailscale, start_with_limiter, start_with_options};
use crate::runtime_state::SidecarState;

fn isolated_state(cfg: RemoteConfig) -> SidecarState {
    let state = SidecarState::new();
    let (tx, _rx) = mpsc::unbounded_channel();
    state.configure_hello("0.1.27".into(), None, true, cfg, Default::default(), tx);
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
async fn s2_non_loopback_identity_fetches_tailscale_and_verifies_whois() {
    let cgnat_peer: IpAddr = "100.64.0.42".parse().unwrap();
    assert!(
        should_fetch_tailscale(cgnat_peer),
        "non-loopback requests including /v1/identity must load Tailscale status"
    );
    assert!(!should_fetch_tailscale(IpAddr::V4(Ipv4Addr::LOCALHOST)));

    // 同账户 WHOIS 通过 -> Allowed
    let ok = authorize_request_with(
        cgnat_peer,
        &[],
        TailscaleTrustMode::SameUserAuto,
        None,
        Some(1001),
        None,
        |ip, uid| async move {
            assert_eq!(ip, cgnat_peer);
            assert_eq!(uid, 1001);
            Ok(())
        },
    )
    .await;
    assert_eq!(ok, AuthOutcome::Allowed);

    // 缺少 self_user_id -> Forbidden
    let missing_uid = authorize_request_with(
        cgnat_peer,
        &[],
        TailscaleTrustMode::SameUserAuto,
        None,
        None,
        None,
        |_, _| async { Ok(()) },
    )
    .await;
    assert!(matches!(missing_uid, AuthOutcome::Forbidden(_)));

    // 异账户 WHOIS 拒绝 -> Forbidden
    let mismatch = authorize_request_with(
        cgnat_peer,
        &[],
        TailscaleTrustMode::SameUserAuto,
        None,
        Some(1001),
        None,
        |_, _| async { Err("tailscale user mismatch".into()) },
    )
    .await;
    assert!(matches!(mismatch, AuthOutcome::Forbidden(_)));
}

#[tokio::test]
async fn s1_loopback_requires_token_and_proxied_loopback_blocks_whois_bypass() {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let proxied = vec![("X-Forwarded-Proto".into(), "https".into())];
    assert!(is_proxied_request(&proxied));
    assert!(is_proxied_request(&[(
        "Tailscale-User-Login".into(),
        "other@example.com".into()
    )]));

    // 直连回环无 token -> Unauthorized (401)
    assert!(matches!(
        authorize_request_with(
            loopback,
            &[],
            TailscaleTrustMode::SameUserAuto,
            None,
            None,
            None,
            |_, _| async { Ok(()) },
        )
        .await,
        AuthOutcome::Unauthorized(_)
    ));

    // 反代回环（如 tailscale serve）无 token -> Forbidden (403)，禁止绕过 WHOIS
    assert!(matches!(
        authorize_request_with(
            loopback,
            &proxied,
            TailscaleTrustMode::SameUserAuto,
            None,
            None,
            None,
            |_, _| async { Ok(()) },
        )
        .await,
        AuthOutcome::Forbidden(_)
    ));

    // 反代回环有 token 且匹配 -> SameUserAuto 放行，SameUserPlusToken 因无法核验 WHOIS 仍拒绝
    assert_eq!(
        authorize_request_with(
            loopback,
            &proxied,
            TailscaleTrustMode::SameUserAuto,
            Some("TOK"),
            None,
            Some("TOK"),
            |_, _| async { Ok(()) },
        )
        .await,
        AuthOutcome::Allowed
    );
    assert!(matches!(
        authorize_request_with(
            loopback,
            &proxied,
            TailscaleTrustMode::SameUserPlusToken,
            Some("TOK"),
            Some(1001),
            Some("TOK"),
            |_, _| async { Ok(()) },
        )
        .await,
        AuthOutcome::Forbidden(_)
    ));

    // 真实 HTTP 端到端校验：same-user-auto 无 token 下回环 API 401，带代理头 403，/mobile/api/auth 401。
    let state = isolated_state(RemoteConfig {
        trust_mode: TailscaleTrustMode::SameUserAuto,
        auth_token: None,
        enable_mobile_web: true,
        share_workspaces: true,
        allow_remote_write: true,
        ..Default::default()
    });
    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    for req in [
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        "GET /v1/workspaces HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        "POST /v1/fs/write HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        "POST /mobile/api/auth HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    ] {
        let resp = send_raw(port, req).await;
        assert!(
            resp.starts_with("HTTP/1.1 401 Unauthorized"),
            "expected 401 for {req:?}, got {resp:?}"
        );
    }

    let proxied_resp = send_raw(
        port,
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-For: 100.88.0.2\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        proxied_resp.starts_with("HTTP/1.1 403 Forbidden"),
        "expected 403 for proxied loopback without token, got {proxied_resp:?}"
    );
    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn m4_rejects_malformed_or_conflicting_content_length_headers() {
    for raw in [
        "GET /status HTTP/1.1\r\nHost: x\r\nContent-Length: abc\r\n\r\n",
        "GET /status HTTP/1.1\r\nHost: x\r\nContent-Length: +5\r\n\r\n",
        "GET /status HTTP/1.1\r\nHost: x\r\nContent-Length: -1\r\n\r\n",
        "POST /x HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nContent-Length: 10\r\n\r\n",
        "POST /x HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n",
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
async fn m3_connection_limiter_returns_503_and_recovers_on_close() {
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
