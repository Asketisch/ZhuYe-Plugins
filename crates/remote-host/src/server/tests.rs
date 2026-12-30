//! P2P HTTP/WS 服务器 Keep-Alive、鉴权、移动端 Web 外壳、Cookie 交换、CSRF 与只读白名单单元测试。

use std::net::{IpAddr, Ipv4Addr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zhuye_protocol::{
    Op, PermissionMode, PlanApprovalChoice, ReviewDecision, SteeringPriorityMirror,
};
use zhuye_remote_ipc::{
    HostReverseReq, HostReverseResp, LiveSessionSummary, RemoteConfig, RemoteToHostMsg,
    TailscaleTrustMode,
};

use super::auth::{AuthOutcome, authorize_request, authorize_web_shell, verify_same_origin};
use super::start_with_options;
use super::ws_bridge::{WsRelayHub, is_readonly_op};
use crate::runtime_state::SidecarState;

fn spawn_mock_host(state: SidecarState, mut rx: mpsc::UnboundedReceiver<Vec<u8>>) {
    tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
            if let Ok(RemoteToHostMsg::ReverseRequest { rev_id, req }) =
                serde_json::from_slice::<RemoteToHostMsg>(&bytes[4..4 + len])
            {
                let resp = match req {
                    HostReverseReq::GetHostStatus => Ok(HostReverseResp::Json(
                        serde_json::json!({"ready": true, "model": "gpt-test", "workspace": "/tmp"}),
                    )),
                    HostReverseReq::ListLocalSharedWorkspaces => {
                        Ok(HostReverseResp::SharedWorkspaces(Vec::new()))
                    }
                    HostReverseReq::ListLiveSessions => {
                        Ok(HostReverseResp::LiveSessions(vec![LiveSessionSummary {
                            session_id: "live-1".into(),
                            title: "Live Session".into(),
                            workspace: "/tmp/proj".into(),
                            model: "gpt-test".into(),
                            slot: "foreground".into(),
                            running: true,
                            pending_count: 1,
                            permission_mode: Some("prompt".into()),
                            readonly: false,
                        }]))
                    }
                    HostReverseReq::GetSessionSnapshot { sid, .. } => Ok(HostReverseResp::Json(
                        serde_json::json!({"session_id": sid, "records": [], "pending_interactions": []}),
                    )),
                    _ => Ok(HostReverseResp::Unit),
                };
                state.resolve_reverse_response(rev_id, resp).await;
            }
        }
    });
}

async fn send_raw_http(port: u16, req: &str) -> String {
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .expect("connect");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    match stream.read_to_end(&mut buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset && !buf.is_empty() => {}
        Err(e) => panic!("read_to_end failed (got {} bytes): {e}", buf.len()),
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test]
async fn server_supports_keep_alive_multiple_requests_on_single_tcp_stream() {
    let state = SidecarState::new();
    let (tx, rx) = mpsc::unbounded_channel();
    state.configure_hello(
        "0.1.27".into(),
        None,
        true,
        RemoteConfig {
            auth_token: Some("KA-SECRET".into()),
            trust_mode: TailscaleTrustMode::TokenOnly,
            ..Default::default()
        },
        Default::default(),
        tx,
    );
    spawn_mock_host(state.clone(), rx);

    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .expect("connect");

    let req1 = "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer KA-SECRET\r\n\r\n";
    stream.write_all(req1.as_bytes()).await.unwrap();
    let mut buf1 = [0u8; 2048];
    let n1 = stream.read(&mut buf1).await.unwrap();
    let s1 = String::from_utf8_lossy(&buf1[..n1]);
    assert!(s1.contains("200 OK") && s1.to_ascii_lowercase().contains("connection: keep-alive"));

    let req2 = "GET /v1/workspaces HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer KA-SECRET\r\nConnection: close\r\n\r\n";
    stream.write_all(req2.as_bytes()).await.unwrap();
    let mut buf2 = Vec::new();
    stream.read_to_end(&mut buf2).await.unwrap();
    let s2 = String::from_utf8_lossy(&buf2);
    assert!(s2.contains("200 OK") && s2.contains("[]"));

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn token_only_auth_and_mobile_web_cookie_csrf_and_toggle() {
    let state = SidecarState::new();
    let (tx, rx) = mpsc::unbounded_channel();
    state.configure_hello(
        "0.1.27".into(),
        None,
        true,
        RemoteConfig {
            auth_token: Some("MOB-TOK".into()),
            trust_mode: TailscaleTrustMode::TokenOnly,
            enable_mobile_web: true,
            ..Default::default()
        },
        Default::default(),
        tx,
    );
    spawn_mock_host(state.clone(), rx);

    let (port, stop_tx) = start_with_options(state.clone(), WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    // 1) 未带 Token 访问首页允许返回纯静态登录壳 HTML，含严格 CSP 且无内联脚本/样式。
    let html = send_raw_http(
        port,
        "GET /mobile HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(html.starts_with("HTTP/1.1 200 OK"));
    assert!(html.contains("Content-Security-Policy: default-src 'self'"));
    assert!(html.contains("X-Content-Type-Options: nosniff"));
    assert!(!html.contains("<script>"));
    assert!(!html.contains("<style>"));
    assert!(!html.contains("/mobile/style.css"));

    // 1b) 所有拆分的 CSS / JS 模块静态路由均可 200 访问。
    for (asset_path, expected_ct) in [
        ("/mobile/tokens.css", "text/css"),
        ("/mobile/layout.css", "text/css"),
        ("/mobile/markdown.css", "text/css"),
        ("/mobile/views.css", "text/css"),
        ("/mobile/app.js", "application/javascript"),
        ("/mobile/app_workspace.js", "application/javascript"),
        ("/mobile/chat_items.js", "application/javascript"),
        ("/mobile/highlight.js", "application/javascript"),
        ("/mobile/icons.js", "application/javascript"),
        ("/mobile/markdown.js", "application/javascript"),
        ("/mobile/modals.js", "application/javascript"),
        ("/mobile/terminal.js", "application/javascript"),
    ] {
        let resp = send_raw_http(
            port,
            &format!("GET {asset_path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(
            resp.starts_with("HTTP/1.1 200 OK") && resp.contains(expected_ct),
            "asset {asset_path} unexpected response: {}",
            &resp[..resp.len().min(200)]
        );
    }

    // 2) 未带 Token 访问受保护 API 返回 401。
    let unauth = send_raw_http(
        port,
        "GET /mobile/api/live-sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized"));

    // 3) 伪造跨站 Origin 调 POST /mobile/api/auth 被 403 拦截。
    let csrf_body = r#"{"token":"MOB-TOK"}"#;
    let csrf = send_raw_http(
        port,
        &format!(
            "POST /mobile/api/auth HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{csrf_body}",
            csrf_body.len()
        ),
    )
    .await;
    assert!(csrf.starts_with("HTTP/1.1 403 Forbidden"));

    // 4) GET /?token=MOB-TOK 应 302 去参数并下发 HttpOnly; SameSite=Strict Cookie。
    let redir = send_raw_http(
        port,
        "GET /?token=MOB-TOK HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(redir.starts_with("HTTP/1.1 302 Found"));
    assert!(redir.contains("Location: /mobile\r\n"));
    assert!(redir.contains("HttpOnly; SameSite=Strict; Path=/"));

    // 5) 携带 Cookie 可访问实时会话与二维码 SVG 接口（同时校验 /v1/live-sessions）。
    let live = send_raw_http(
        port,
        "GET /mobile/api/live-sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: zhuye_mobile_auth=MOB-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(live.starts_with("HTTP/1.1 200 OK") && live.contains("live-1"));

    let v1_live = send_raw_http(
        port,
        "GET /v1/live-sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer MOB-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(v1_live.starts_with("HTTP/1.1 200 OK") && v1_live.contains("live-1"));

    let v1_bad_method = send_raw_http(
        port,
        "POST /v1/live-sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer MOB-TOK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(v1_bad_method.starts_with("HTTP/1.1 405 Method Not Allowed"));

    let qr = send_raw_http(
        port,
        "GET /mobile/api/qr.svg?url=http%3A%2F%2F100.64.0.1%3A4732%2F HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: zhuye_mobile_auth=MOB-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        qr.starts_with("HTTP/1.1 200 OK") && qr.contains("image/svg+xml") && qr.contains("<svg ")
    );

    // 6) Chunked 请求显式返回 501。
    let chunked = send_raw_http(
        port,
        "POST /v1/fs/list HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: zhuye_mobile_auth=MOB-TOK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n",
    )
    .await;
    assert!(chunked.starts_with("HTTP/1.1 501 Not Implemented"));

    // 7) 关闭 enable_mobile_web 后网页返回 404，而 /status 仍返回 200。
    let mut off_cfg = state.config();
    off_cfg.enable_mobile_web = false;
    state.update_config(off_cfg, Default::default());
    let off_html = send_raw_http(
        port,
        "GET /mobile HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(off_html.starts_with("HTTP/1.1 404 Not Found"));
    let status_ok = send_raw_http(
        port,
        "GET /status HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer MOB-TOK\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        status_ok.starts_with("HTTP/1.1 200 OK")
            && status_ok.contains("\"mobile_web_enabled\":false")
    );

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn auth_helpers_and_readonly_op_whitelist_enforce_boundaries() {
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    assert!(matches!(
        authorize_request(
            ip,
            &[],
            TailscaleTrustMode::TokenOnly,
            Some("abc"),
            None,
            None
        )
        .await,
        AuthOutcome::Unauthorized(_)
    ));
    assert!(matches!(
        authorize_web_shell(
            ip,
            &[],
            TailscaleTrustMode::TokenOnly,
            Some("abc"),
            None,
            None
        )
        .await,
        AuthOutcome::ShowLogin
    ));
    // SameUserAuto 下公网 IP 访问静态外壳也必须 403 Forbidden。
    let public_ip = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
    assert!(matches!(
        authorize_web_shell(
            public_ip,
            &[],
            TailscaleTrustMode::SameUserAuto,
            None,
            Some(1),
            None
        )
        .await,
        AuthOutcome::Forbidden(_)
    ));
    assert!(
        verify_same_origin(&[
            ("Host".into(), "100.64.0.1:4732".into()),
            ("Origin".into(), "http://100.64.0.1:4732".into()),
        ])
        .is_ok()
    );
    assert!(
        verify_same_origin(&[
            ("Host".into(), "100.64.0.1:4732".into()),
            ("Origin".into(), "null".into()),
        ])
        .is_err()
    );

    // allow_remote_write = false 仅放行只读 Query*。
    assert!(is_readonly_op(&Op::QueryPendingInteractions));
    assert!(is_readonly_op(&Op::QueryPlugins));
    assert!(!is_readonly_op(&Op::user_input_text("hi")));
    assert!(!is_readonly_op(&Op::Steer {
        priority: SteeringPriorityMirror::Now,
        items: vec![],
    }));
    assert!(!is_readonly_op(&Op::ToolApproval {
        id: "r1".into(),
        decision: ReviewDecision::Approve,
    }));
    assert!(!is_readonly_op(&Op::PlanApproval {
        id: "p1".into(),
        choice: PlanApprovalChoice::AutoMode,
    }));
    assert!(!is_readonly_op(&Op::Interrupt { child_id: None }));
    assert!(!is_readonly_op(&Op::SetPermissionMode {
        mode: PermissionMode::Auto,
    }));
    assert!(!is_readonly_op(&Op::Shutdown));
}

#[tokio::test]
async fn identity_fetches_tailscale_for_non_loopback_and_auth_checks_work() {
    let ts_ip: IpAddr = "100.64.0.10".parse().unwrap();
    let ts_v6: IpAddr = "fd7a:115c:a1e0::1".parse().unwrap();
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    // H1：非回环地址（含 /v1/identity）必须触发 Tailscale 身份拉取。
    assert!(super::auth::should_fetch_tailscale(ts_ip));
    assert!(super::auth::should_fetch_tailscale(ts_v6));
    assert!(!super::auth::should_fetch_tailscale(loopback));

    // 当缺少 self_user_id 时，非回环 SameUserAuto / SameUserPlusToken 确实会返回 403，
    // 这正是此前 /v1/identity 跳过拉取导致失败的根因。
    assert!(matches!(
        authorize_request(
            ts_ip,
            &[],
            TailscaleTrustMode::SameUserAuto,
            None,
            None,
            None
        )
        .await,
        AuthOutcome::Forbidden(_)
    ));
    assert!(matches!(
        authorize_request(
            ts_ip,
            &[],
            TailscaleTrustMode::SameUserPlusToken,
            Some("TOK"),
            None,
            Some("TOK")
        )
        .await,
        AuthOutcome::Forbidden(_)
    ));
}

#[test]
fn http_header_parser_rejects_invalid_or_conflicting_content_length_and_classifies_accept_errs() {
    // M5：非法、冲突 Content-Length 及与 Transfer-Encoding 共存必须返回 400。
    let bad_cl = b"POST /v1/fs/read HTTP/1.1\r\nHost: x\r\nContent-Length: abc\r\n\r\n";
    assert_eq!(
        super::http::parse_http_headers(bad_cl).err().map(|e| e.0),
        Some(400)
    );

    let neg_cl = b"POST /v1/fs/read HTTP/1.1\r\nHost: x\r\nContent-Length: -5\r\n\r\n";
    assert_eq!(
        super::http::parse_http_headers(neg_cl).err().map(|e| e.0),
        Some(400)
    );

    let dup_conflict =
        b"POST /v1/fs/read HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nContent-Length: 9\r\n\r\n";
    assert_eq!(
        super::http::parse_http_headers(dup_conflict)
            .err()
            .map(|e| e.0),
        Some(400)
    );

    let te_and_cl = b"POST /v1/fs/read HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 4\r\n\r\n";
    assert_eq!(
        super::http::parse_http_headers(te_and_cl)
            .err()
            .map(|e| e.0),
        Some(400)
    );

    let ok_req =
        b"POST /v1/fs/read HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nContent-Length: 4\r\n\r\n";
    assert_eq!(
        super::http::parse_http_headers(ok_req)
            .unwrap()
            .content_length,
        4
    );

    // M6：瞬时错误继续重试，非瞬时致命错误退出。
    let transient = std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "aborted");
    assert!(super::http::is_transient_accept_error(&transient));
    let fatal = std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad fd");
    assert!(!super::http::is_transient_accept_error(&fatal));
}

#[test]
fn qr_host_whitelist_and_constant_time_eq_work() {
    // L2：仅允许回环、Tailscale IP、*.ts.net 或已知本机地址，拒绝伪造 Host 头。
    let u = |s: &str| url::Url::parse(s).unwrap();
    assert!(super::mobile_api::is_allowed_qr_host(
        &u("http://127.0.0.1:4732/"),
        &[]
    ));
    assert!(super::mobile_api::is_allowed_qr_host(
        &u("http://100.64.0.9:4732/"),
        &[]
    ));
    assert!(super::mobile_api::is_allowed_qr_host(
        &u("https://mac.tail123.ts.net/mobile"),
        &[]
    ));
    assert!(super::mobile_api::is_allowed_qr_host(
        &u("http://my-lan.local:4732/"),
        &["my-lan.local".to_string()]
    ));
    assert!(!super::mobile_api::is_allowed_qr_host(
        &u("http://evil.example:4732/"),
        &[]
    ));
    assert!(!super::mobile_api::is_allowed_qr_host(
        &u("https://evil.example/phish"),
        &["100.64.0.9".to_string()]
    ));

    // L3：定长摘要恒定时间比对覆盖等长、不等长与空串。
    assert!(super::auth::constant_time_eq(b"secret", b"secret"));
    assert!(!super::auth::constant_time_eq(b"secret", b"secret2"));
    assert!(!super::auth::constant_time_eq(b"a", b"b"));
    assert!(super::auth::constant_time_eq(b"", b""));
}

#[tokio::test]
async fn server_rejects_malformed_content_length_with_400_and_closes() {
    let state = SidecarState::new();
    let (tx, rx) = mpsc::unbounded_channel();
    state.configure_hello(
        "0.1.31".into(),
        None,
        true,
        RemoteConfig {
            auth_token: Some("TOK".into()),
            trust_mode: TailscaleTrustMode::TokenOnly,
            ..Default::default()
        },
        Default::default(),
        tx,
    );
    spawn_mock_host(state.clone(), rx);
    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");
    let resp = send_raw_http(
        port,
        "POST /v1/fs/read HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer TOK\r\nContent-Length: nope\r\n\r\n",
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 400"), "got: {resp}");
    assert!(resp.to_ascii_lowercase().contains("connection: close"));
    let te_resp = send_raw_http(
        port,
        "POST /v1/fs/read HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer TOK\r\nTransfer-Encoding: gzip\r\n\r\n",
    )
    .await;
    assert!(te_resp.starts_with("HTTP/1.1 501"), "got: {te_resp}");
    let _ = stop_tx.send(true);
}
