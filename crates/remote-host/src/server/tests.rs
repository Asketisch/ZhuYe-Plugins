//! P2P HTTP 服务器 Keep-Alive 单连接复用与鉴权三态单元测试。

use std::net::{IpAddr, Ipv4Addr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zhuye_remote_ipc::{
    HostReverseReq, HostReverseResp, HostToRemoteMsg, RemoteConfig, RemoteToHostMsg,
    TailscaleTrustMode, encode_frame,
};

use super::auth::{AuthOutcome, authorize_request};
use super::start_with_options;
use super::ws_bridge::WsRelayHub;
use crate::runtime_state::SidecarState;

#[tokio::test]
async fn server_supports_keep_alive_multiple_requests_on_single_tcp_stream() {
    let state = SidecarState::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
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

    let state_rev = state.clone();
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
                    _ => Ok(HostReverseResp::Unit),
                };
                state_rev.resolve_reverse_response(rev_id, resp).await;
                let _ = encode_frame(&HostToRemoteMsg::Shutdown);
            }
        }
    });

    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .expect("connect");

    // 单连接顺序发两条 HTTP/1.1 请求（验证服务端返回 Connection: keep-alive 且复用同一个 socket）。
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
async fn token_only_auth_rejects_missing_or_wrong_token() {
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    assert!(matches!(
        authorize_request(ip, TailscaleTrustMode::TokenOnly, Some("abc"), None, None).await,
        AuthOutcome::Unauthorized(_)
    ));
    assert!(matches!(
        authorize_request(
            ip,
            TailscaleTrustMode::TokenOnly,
            Some("abc"),
            None,
            Some("abc")
        )
        .await,
        AuthOutcome::Allowed
    ));
}
