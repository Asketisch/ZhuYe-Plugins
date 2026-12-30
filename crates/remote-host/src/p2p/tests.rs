//! P2P 客户端标准化地址、6s DERP 延迟探活容错与手动 IP 直连单元测试。

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zhuye_remote_ipc::RemoteConfig;

use super::mesh::{P2pManager, normalize_manual_base_url, probe_manual_peer};
use crate::runtime_state::SidecarState;

#[test]
fn normalizes_manual_ipv4_ipv6_and_url_targets() {
    assert_eq!(
        normalize_manual_base_url("100.107.6.115", None).unwrap(),
        "http://100.107.6.115:4732"
    );
    assert_eq!(
        normalize_manual_base_url("100.107.6.115:4888", None).unwrap(),
        "http://100.107.6.115:4888"
    );
    assert_eq!(
        normalize_manual_base_url("fd7a:115c:a1e0::f01:6ce", None).unwrap(),
        "http://[fd7a:115c:a1e0::f01:6ce]:4732"
    );
    assert_eq!(
        normalize_manual_base_url("https://company-mac.tail64baa.ts.net", Some(4732)).unwrap(),
        "https://company-mac.tail64baa.ts.net:4732"
    );
}

#[tokio::test]
async fn manual_peer_probe_succeeds_across_2300ms_simulated_derp_latency() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 1024];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            // 模拟超过历史 2s 总超时的 DERP RTT（单次 1.2s -> 合计 2.4s > 2s）。
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let body = if req.contains("/v1/identity") {
                serde_json::json!({
                    "node_id": "nmaN3twREX11CNTRL",
                    "dns_name": "company-mac.tail64baa.ts.net",
                    "host_name": "company-mac",
                    "tailscale_ips": ["100.107.6.115"],
                    "user_id": 6878126249428482_i64,
                    "login_name": "user@example.com",
                    "display_name": "Company",
                    "profile_pic_url": null,
                    "os": "macos",
                    "desktop_version": "0.1.2",
                    "submodule_version": "0.1.27",
                    "share_workspaces": true,
                    "allow_remote_write": true,
                    "server_port": port
                })
                .to_string()
            } else {
                serde_json::json!([{
                    "path": "/Users/admin/Code",
                    "label": "Code",
                    "last_used": 100,
                    "session_count": 1,
                    "is_current": true
                }])
                .to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let state = SidecarState::new();
    state.configure_hello(
        "0.1.27".into(),
        None,
        true,
        RemoteConfig::default(),
        Default::default(),
        tokio::sync::mpsc::unbounded_channel().0,
    );
    let p2p = P2pManager::new();
    let peer = probe_manual_peer(&state, &p2p, &format!("127.0.0.1:{port}"), None)
        .await
        .expect("should succeed within 6s timeout even with 2.4s DERP delay");
    assert!(peer.service_reachable);
    assert!(peer.manual);
    assert_eq!(peer.host_name, "company-mac");
    assert_eq!(peer.workspaces.len(), 1);
    assert!(peer.latency_ms.unwrap_or(0) >= 2000);
}

#[tokio::test]
async fn read_bounded_text_aborts_when_response_exceeds_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf).await;
            let body = "A".repeat(4096);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });
    let resp = reqwest::get(format!("http://127.0.0.1:{port}/big"))
        .await
        .expect("get");
    let err = super::client::read_bounded_text(resp, 1024)
        .await
        .expect_err("oversized response must be rejected");
    assert!(err.contains("上限"), "got: {err}");
}

#[test]
fn ws_clients_send_bearer_header_instead_of_query_token() {
    let ep = zhuye_remote_ipc::TailscalePeerEndpoint {
        node_id: "n1".into(),
        display_name: "peer".into(),
        base_url: "http://100.64.0.9:4732".into(),
        dns_name: "peer.ts.net".into(),
        owner_login: "u@example.com".into(),
        auth_token: Some("WS-HEADER-TOK".into()),
    };
    let sess_url = super::ws_client::to_ws_url(&ep, "/ws/demo", Some("sid-1")).unwrap();
    assert!(
        !sess_url.contains("token="),
        "session url leaked token: {sess_url}"
    );
    let sess_req = super::ws_client::build_ws_request(&sess_url, ep.auth_token.as_deref()).unwrap();
    assert_eq!(
        sess_req
            .headers()
            .get("Authorization")
            .and_then(|v| v.to_str().ok()),
        Some("Bearer WS-HEADER-TOK")
    );

    let pty_url = super::pty_client::build_ws_pty_url(&ep, "/ws/demo", 80, 24).unwrap();
    assert!(
        !pty_url.contains("token="),
        "pty url leaked token: {pty_url}"
    );
    let pty_req = super::ws_client::build_ws_request(&pty_url, ep.auth_token.as_deref()).unwrap();
    assert_eq!(
        pty_req
            .headers()
            .get("Authorization")
            .and_then(|v| v.to_str().ok()),
        Some("Bearer WS-HEADER-TOK")
    );
}

#[tokio::test]
async fn mcp_probe_rejects_non_tailscale_and_manual_probe_never_leaks_local_token() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().unwrap().port();
    let seen_auth = std::sync::Arc::new(tokio::sync::Mutex::new(Option::<String>::None));
    let seen_auth_c = seen_auth.clone();
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            for line in req.lines() {
                if line.to_ascii_lowercase().starts_with("authorization:") {
                    *seen_auth_c.lock().await = Some(line.to_string());
                }
            }
            let body = serde_json::json!({
                "node_id": "n1",
                "dns_name": "demo.ts.net",
                "host_name": "demo",
                "tailscale_ips": [],
                "user_id": 1,
                "login_name": "u",
                "display_name": "u",
                "profile_pic_url": null,
                "os": "linux",
                "desktop_version": "0.1.0",
                "submodule_version": "0.1.0",
                "share_workspaces": false,
                "allow_remote_write": false,
                "server_port": port
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let state = SidecarState::new();
    state.configure_hello(
        "0.1.27".into(),
        None,
        true,
        RemoteConfig {
            auth_token: Some("SUPER-SECRET-LOCAL".into()),
            ..Default::default()
        },
        Default::default(),
        tokio::sync::mpsc::unbounded_channel().0,
    );
    let p2p = P2pManager::new();

    // MCP 入口必须拒绝非 Tailscale 目标
    for bad in [
        format!("http://127.0.0.1:{port}"),
        "http://169.254.169.254".to_string(),
        "https://evil.example".to_string(),
    ] {
        let err = super::mesh::probe_manual_peer_mcp(&state, &p2p, &bad, None, None)
            .await
            .expect_err("MCP 探测必须拦截非 Tailscale 目标");
        assert!(err.contains("Tailscale"), "got: {err}");
    }

    // 桌面手动探测非 Tailscale 目标（如 127.0.0.1）不得携带本机 auth_token
    let _ = probe_manual_peer(&state, &p2p, &format!("127.0.0.1:{port}"), None)
        .await
        .expect("probe ok");
    assert!(
        seen_auth.lock().await.is_none(),
        "非 Tailscale 目标不得收到本机 auth_token"
    );

    assert!(super::probe::is_tailscale_host("100.64.1.2"));
    assert!(super::probe::is_tailscale_host("fd7a:115c:a1e0::1"));
    assert!(super::probe::is_tailscale_host("mac.tail123.ts.net"));
    assert!(!super::probe::is_tailscale_host("192.168.1.1"));
    assert!(!super::probe::is_tailscale_host("evil.example"));
}

#[tokio::test]
async fn list_live_sessions_falls_back_to_mobile_api_on_404() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 1024];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let resp = if req.starts_with("GET /v1/live-sessions ") {
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string()
            } else if req.starts_with("GET /mobile/api/live-sessions ") {
                let body = serde_json::json!([{
                    "sessionId": "live-fb-1",
                    "title": "Running remotely",
                    "workspace": "/mock/proj",
                    "model": "gpt-test",
                    "slot": "foreground",
                    "running": true,
                    "pendingCount": 0,
                    "permissionMode": "auto",
                    "readonly": false
                }])
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            } else {
                "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            };
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let ep = zhuye_remote_ipc::TailscalePeerEndpoint {
        node_id: "node-fb".into(),
        display_name: "peer-fb".into(),
        dns_name: "peer-fb.tail.ts.net".into(),
        owner_login: "user@example.com".into(),
        base_url: format!("http://127.0.0.1:{port}"),
        auth_token: Some("tok".into()),
    };
    let list = super::client::list_live_sessions(&ep)
        .await
        .expect("should fall back to /mobile/api/live-sessions on 404");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].session_id, "live-fb-1");
    assert!(list[0].running);
}
