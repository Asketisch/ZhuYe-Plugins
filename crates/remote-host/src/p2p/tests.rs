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
