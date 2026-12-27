//! 反代 loopback 鉴权（N1）、非回环 WHOIS 注入（H1）与共享关闭握手脱敏（N3）测试。

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use zhuye_remote_ipc::{
    HostReverseReq, HostReverseResp, RemoteConfig, RemoteToHostMsg, TailscaleTrustMode,
};

use super::auth::{
    AuthOutcome, authorize_request_with, check_network_boundary_with, is_forwarded_https,
    is_proxied_request,
};
use super::start_with_options;
use super::ws_bridge::WsRelayHub;
use crate::runtime_state::SidecarState;

fn spawn_host_with_workspace(state: SidecarState, mut rx: mpsc::UnboundedReceiver<Vec<u8>>) {
    tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
            if let Ok(RemoteToHostMsg::ReverseRequest { rev_id, req }) =
                serde_json::from_slice::<RemoteToHostMsg>(&bytes[4..4 + len])
            {
                let resp = match req {
                    HostReverseReq::GetHostStatus => Ok(HostReverseResp::Json(serde_json::json!({
                        "ready": true,
                        "model": "gpt-test",
                        "workspace": "/secret/local/project",
                        "session_id": "sess-secret-123"
                    }))),
                    _ => Ok(HostReverseResp::Unit),
                };
                state.resolve_reverse_response(rev_id, resp).await;
            }
        }
    });
}

async fn raw_http(port: u16, req: &str) -> String {
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .expect("connect");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    match stream.read_to_end(&mut buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset && !buf.is_empty() => {}
        Err(e) => panic!("read_to_end failed: {e}"),
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn start_cfg(cfg: RemoteConfig) -> (SidecarState, mpsc::UnboundedReceiver<Vec<u8>>) {
    let state = SidecarState::new();
    let (tx, rx) = mpsc::unbounded_channel();
    state.configure_hello("0.1.31".into(), None, true, cfg, Default::default(), tx);
    (state, rx)
}

#[tokio::test]
async fn proxied_loopback_blocks_unauth_same_user_auto_and_requires_token() {
    let (state, rx) = start_cfg(RemoteConfig {
        auth_token: None,
        trust_mode: TailscaleTrustMode::SameUserAuto,
        enable_mobile_web: true,
        share_workspaces: true,
        ..Default::default()
    });
    spawn_host_with_workspace(state.clone(), rx);
    let (port, stop_tx) = start_with_options(state.clone(), WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    // 0) 直连 loopback（无反代头）在 same-user-auto 且无 token 下也必须返 401。
    for direct_req in [
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        "GET /v1/workspaces HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        "POST /mobile/api/auth HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    ] {
        let resp = raw_http(port, direct_req).await;
        assert!(
            resp.starts_with("HTTP/1.1 401 Unauthorized") && resp.contains("loopback"),
            "direct loopback without token must 401 with loopback message, got: {resp}"
        );
    }

    // 1) 无 token + 反代转发头：所有入口均必须 403，不得绕过 WHOIS。
    for (label, req) in [
        (
            "status+xfp",
            "GET /status HTTP/1.1\r\nHost: mac.tail.ts.net\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
        ),
        (
            "status+xff",
            "GET /status HTTP/1.1\r\nHost: mac.tail.ts.net\r\nX-Forwarded-For: 100.64.0.55\r\nConnection: close\r\n\r\n",
        ),
        (
            "status+ts-user",
            "GET /status HTTP/1.1\r\nHost: mac.tail.ts.net\r\nTailscale-User-Login: attacker@example\r\nConnection: close\r\n\r\n",
        ),
        (
            "mobile-shell+xfp",
            "GET /mobile HTTP/1.1\r\nHost: mac.tail.ts.net\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
        ),
        (
            "mobile-auth+xfp",
            "POST /mobile/api/auth HTTP/1.1\r\nHost: mac.tail.ts.net\r\nX-Forwarded-Proto: https\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        ),
    ] {
        let resp = raw_http(port, req).await;
        assert!(
            resp.starts_with("HTTP/1.1 403 Forbidden"),
            "{label} must reject proxied loopback without token, got: {resp}"
        );
    }

    let mut ws_req = format!("ws://127.0.0.1:{port}/v1/ws/session?session_id=s1&live=1")
        .into_client_request()
        .unwrap();
    ws_req
        .headers_mut()
        .insert("X-Forwarded-Proto", "https".parse().unwrap());
    let ws_err = connect_async(ws_req)
        .await
        .expect_err("proxied ws must 403");
    assert!(format!("{ws_err:?}").contains("403"), "got: {ws_err:?}");

    // 2) 配置 auth_token 后，反代 loopback 强制要求口令并在 Cookie 上标 Secure。
    let mut with_tok = state.config();
    with_tok.auth_token = Some("SERVE-TOK".into());
    state.update_config(with_tok, Default::default());

    let no_tok = raw_http(
        port,
        "GET /status HTTP/1.1\r\nHost: mac.tail.ts.net\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(no_tok.starts_with("HTTP/1.1 401 Unauthorized"));

    let ok_auth = raw_http(
        port,
        "POST /mobile/api/auth HTTP/1.1\r\nHost: mac.tail.ts.net\r\nOrigin: https://mac.tail.ts.net\r\nX-Forwarded-Proto: https, http\r\nContent-Type: application/json\r\nContent-Length: 21\r\nConnection: close\r\n\r\n{\"token\":\"SERVE-TOK\"}",
    )
    .await;
    assert!(ok_auth.starts_with("HTTP/1.1 200 OK"), "got: {ok_auth}");
    assert!(
        ok_auth.contains("; Secure"),
        "expected Secure cookie: {ok_auth}"
    );

    // 3) SameUserPlusToken 无法对反代 loopback 做 WHOIS 校验，即使带 token 也必须 403。
    let mut plus = state.config();
    plus.trust_mode = TailscaleTrustMode::SameUserPlusToken;
    state.update_config(plus, Default::default());
    let plus_resp = raw_http(
        port,
        "GET /status HTTP/1.1\r\nHost: mac.tail.ts.net\r\nX-Forwarded-Proto: https\r\nAuthorization: Bearer SERVE-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        plus_resp.starts_with("HTTP/1.1 403 Forbidden"),
        "got: {plus_resp}"
    );

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn non_loopback_whois_and_proxy_header_helpers() {
    let ts_ip: IpAddr = "100.64.0.22".parse().unwrap();
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    assert!(is_proxied_request(&[(
        "X-Forwarded-Host".into(),
        "mac.tail.ts.net".into()
    )]));
    assert!(is_forwarded_https(
        loopback,
        &[("X-Forwarded-Proto".into(), "https, http".into())]
    ));
    assert!(!is_forwarded_https(
        ts_ip,
        &[("X-Forwarded-Proto".into(), "https".into())]
    ));

    // H1 回归：非回环同账号 WHOIS 校验通过时放行；异账号或缺少 self_user_id 时 403。
    let called = Arc::new(AtomicBool::new(false));
    let called_c = called.clone();
    let ok = authorize_request_with(
        ts_ip,
        &[],
        TailscaleTrustMode::SameUserAuto,
        None,
        Some(42),
        None,
        move |ip, uid| async move {
            called_c.store(true, Ordering::SeqCst);
            assert_eq!((ip, uid), (ts_ip, 42));
            Ok(())
        },
    )
    .await;
    assert_eq!(ok, AuthOutcome::Allowed);
    assert!(called.load(Ordering::SeqCst));

    let denied = check_network_boundary_with(
        ts_ip,
        &[],
        TailscaleTrustMode::SameUserAuto,
        Some(42),
        false,
        |_, _| async { Err("different tailscale user".into()) },
    )
    .await;
    assert!(denied.is_err());

    let missing_uid = check_network_boundary_with(
        ts_ip,
        &[],
        TailscaleTrustMode::SameUserAuto,
        None,
        false,
        |_, _| async { Ok(()) },
    )
    .await;
    assert!(missing_uid.is_err());
}

#[tokio::test]
async fn handshake_endpoints_redact_workspace_and_session_when_sharing_disabled() {
    let (state, rx) = start_cfg(RemoteConfig {
        auth_token: Some("REDACT-TOK".into()),
        trust_mode: TailscaleTrustMode::TokenOnly,
        share_workspaces: false,
        enable_mobile_web: true,
        ..Default::default()
    });
    spawn_host_with_workspace(state.clone(), rx);
    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    let status_resp = raw_http(
        port,
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer REDACT-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(status_resp.starts_with("HTTP/1.1 200 OK"));
    let status_body: serde_json::Value =
        serde_json::from_str(status_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(status_body["workspace"], "");
    assert!(status_body["session_id"].is_null());

    let boot_resp = raw_http(
        port,
        "GET /mobile/api/bootstrap HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer REDACT-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(boot_resp.starts_with("HTTP/1.1 200 OK"));
    let boot_body: serde_json::Value =
        serde_json::from_str(boot_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(boot_body["desktop"]["workspace"], "");
    assert!(boot_body["desktop"]["session_id"].is_null());

    let _ = stop_tx.send(true);
}

#[test]
fn http_parser_rejects_extra_request_line_token_missing_colon_and_duplicate_singular_headers() {
    for raw in [
        b"GET /status HTTP/1.1 EXTRA\r\nHost: 127.0.0.1\r\n\r\n".as_slice(),
        b"GET /status HTTP/1.1\r\nHost 127.0.0.1\r\n\r\n".as_slice(),
        b"GET /status HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n".as_slice(),
        b"GET /status HTTP/1.1\r\nHost: a\r\nOrigin: http://a\r\nOrigin: http://b\r\n\r\n".as_slice(),
        b"GET /status HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer x\r\nAuthorization: Bearer y\r\n\r\n"
            .as_slice(),
    ] {
        assert_eq!(
            super::http::parse_http_headers(raw).err().map(|e| e.0),
            Some(400),
            "应拒绝畸形 HTTP 头: {}",
            String::from_utf8_lossy(raw)
        );
    }
}
