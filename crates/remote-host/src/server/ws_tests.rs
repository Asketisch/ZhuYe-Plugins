//! 真实 WebSocket 链路集成测试：Cookie 升级、CSWSH 跨站拦截、`live=1` 无工作区挂载、动态只读撤权与 PTY 门控。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use zhuye_protocol::{
    EVENT_ID_NONE, Event, EventMsg, Op, PlanApprovalChoice, PluginsConfiguredEvent, ReviewDecision,
    SessionConfiguredEvent, SteeringPriorityMirror, Submission,
};
use zhuye_remote_ipc::{
    HostReverseReq, HostReverseResp, RemoteConfig, RemoteToHostMsg, TailscaleTrustMode,
};

use super::start_with_options;
use super::ws_bridge::WsRelayHub;
use crate::runtime_state::SidecarState;

fn setup_ws_server(
    allow_remote_write: bool,
) -> (
    SidecarState,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    tokio::sync::mpsc::UnboundedSender<HostReverseReq>,
) {
    let state = SidecarState::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let (req_tx, _) = mpsc::unbounded_channel();
    let submit_count = Arc::new(AtomicUsize::new(0));
    let pty_start_count = Arc::new(AtomicUsize::new(0));
    state.configure_hello(
        "0.1.27".into(),
        None,
        true,
        RemoteConfig {
            auth_token: Some("WS-TOK".into()),
            trust_mode: TailscaleTrustMode::TokenOnly,
            share_workspaces: true,
            allow_remote_write,
            enable_mobile_web: true,
            ..Default::default()
        },
        Default::default(),
        tx,
    );
    let state_c = state.clone();
    let sub_c = submit_count.clone();
    let pty_c = pty_start_count.clone();
    tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
            if let Ok(RemoteToHostMsg::ReverseRequest { rev_id, req }) =
                serde_json::from_slice::<RemoteToHostMsg>(&bytes[4..4 + len])
            {
                let resp = match req {
                    HostReverseReq::HostedSessionOpen { .. } => {
                        Ok(HostReverseResp::HostedSessionOpened {
                            sid: "live-ws-1".into(),
                            plugins_event: Box::new(Event {
                                id: EVENT_ID_NONE.into(),
                                seq: 0,
                                msg: EventMsg::PluginsConfigured(PluginsConfiguredEvent::default()),
                            }),
                            session_event: Box::new(Event {
                                id: EVENT_ID_NONE.into(),
                                seq: 1,
                                msg: EventMsg::SessionConfigured(SessionConfiguredEvent::new(
                                    "stub/m", "stub",
                                )),
                            }),
                        })
                    }
                    HostReverseReq::HostedSessionSubmit { .. } => {
                        sub_c.fetch_add(1, Ordering::SeqCst);
                        Ok(HostReverseResp::Unit)
                    }
                    HostReverseReq::LocalPtyStart { .. } => {
                        pty_c.fetch_add(1, Ordering::SeqCst);
                        Ok(HostReverseResp::Unit)
                    }
                    _ => Ok(HostReverseResp::Unit),
                };
                state_c.resolve_reverse_response(rev_id, resp).await;
            }
        }
    });
    (state, submit_count, pty_start_count, req_tx)
}

#[tokio::test]
async fn ws_enforces_cookie_auth_cswsh_and_allows_live_attach_without_workspace() {
    let (state, _, _, _) = setup_ws_server(true);
    let (port, stop_tx) = start_with_options(state, WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    // 1) 无 Token -> 401
    let unauth = connect_async(format!(
        "ws://127.0.0.1:{port}/v1/ws/session?session_id=live-ws-1&live=1"
    ))
    .await;
    assert!(
        format!("{:?}", unauth.expect_err("unauth ws must fail")).contains("401"),
        "expected HTTP 401 on unauthenticated WS upgrade"
    );

    // 2) 合法 Cookie 但跨站 Origin -> 403 CSWSH 拦截
    let mut bad_req = format!("ws://127.0.0.1:{port}/v1/ws/session?session_id=live-ws-1&live=1")
        .into_client_request()
        .unwrap();
    bad_req
        .headers_mut()
        .insert("Cookie", "zhuye_mobile_auth=WS-TOK".parse().unwrap());
    bad_req
        .headers_mut()
        .insert("Origin", "https://evil.example".parse().unwrap());
    let cswsh = connect_async(bad_req).await;
    assert!(
        format!("{:?}", cswsh.expect_err("cswsh must fail")).contains("403"),
        "expected HTTP 403 on cross-origin WS upgrade"
    );

    // 3) 同源 Origin + Cookie + live=1（无 workspace）-> 升级成功并收到初始化事件。
    let mut ok_req = format!("ws://127.0.0.1:{port}/v1/ws/session?session_id=live-ws-1&live=1")
        .into_client_request()
        .unwrap();
    ok_req
        .headers_mut()
        .insert("Cookie", "zhuye_mobile_auth=WS-TOK".parse().unwrap());
    ok_req.headers_mut().insert(
        "Origin",
        format!("http://127.0.0.1:{port}").parse().unwrap(),
    );
    let (mut ws, resp) = connect_async(ok_req).await.expect("cookie ws upgrade ok");
    assert_eq!(resp.status(), 101);
    let first = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("timeout")
        .expect("stream item")
        .expect("ws msg");
    let second = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("timeout")
        .expect("stream item")
        .expect("ws msg");
    assert!(first.to_text().unwrap().contains("plugins_configured"));
    assert!(second.to_text().unwrap().contains("session_configured"));
    let _ = ws.close(None).await;
    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn ws_blocks_writes_after_mid_session_revoke_and_allows_readonly_queries() {
    let (state, submit_count, pty_start_count, _) = setup_ws_server(true);
    let (port, stop_tx) = start_with_options(state.clone(), WsRelayHub::new(), 0, false)
        .await
        .expect("bind");

    let mut req = format!("ws://127.0.0.1:{port}/v1/ws/session?session_id=live-ws-1&live=1")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Cookie", "zhuye_mobile_auth=WS-TOK".parse().unwrap());
    let (mut ws, _) = connect_async(req).await.expect("connect");
    let _ = ws.next().await; // plugins_configured
    let _ = ws.next().await; // session_configured

    // 可写状态下提交 UserInput 应透传至宿主。
    let sub_ok =
        serde_json::to_string(&Submission::with_id("s1", Op::user_input_text("hi"))).unwrap();
    ws.send(Message::Text(sub_ok.into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(submit_count.load(Ordering::SeqCst), 1);

    // 运行中热关闭 allow_remote_write -> 后续所有写/交互 Op 必须被即时拦截并回发 remote_write_disabled。
    let mut ro = state.config();
    ro.allow_remote_write = false;
    state.update_config(ro, Default::default());

    let blocked_ops = vec![
        ("b1", Op::user_input_text("blocked")),
        (
            "b2",
            Op::Steer {
                priority: SteeringPriorityMirror::Now,
                items: vec![],
            },
        ),
        (
            "b3",
            Op::ToolApproval {
                id: "r1".into(),
                decision: ReviewDecision::Approve,
            },
        ),
        (
            "b4",
            Op::PlanApproval {
                id: "p1".into(),
                choice: PlanApprovalChoice::AutoMode,
            },
        ),
        ("b5", Op::Interrupt { child_id: None }),
    ];
    for (id, op) in blocked_ops {
        let json = serde_json::to_string(&Submission::with_id(id, op)).unwrap();
        ws.send(Message::Text(json.into())).await.unwrap();
        let reply = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("error timeout")
            .expect("frame")
            .expect("ok");
        assert!(
            reply.to_text().unwrap().contains("remote_write_disabled"),
            "expected remote_write_disabled for {id}, got: {reply:?}"
        );
    }
    assert_eq!(submit_count.load(Ordering::SeqCst), 1);

    // 只读 Query* 在只读模式下仍应放行。
    let ro_query =
        serde_json::to_string(&Submission::with_id("q1", Op::QueryPendingInteractions)).unwrap();
    ws.send(Message::Text(ro_query.into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(submit_count.load(Ordering::SeqCst), 2);
    let _ = ws.close(None).await;

    // 只读模式下 /v1/ws/pty 必须拒绝启动并回发 error 帧。
    let mut pty_req = format!("ws://127.0.0.1:{port}/v1/ws/pty?workspace=/tmp")
        .into_client_request()
        .unwrap();
    pty_req
        .headers_mut()
        .insert("Cookie", "zhuye_mobile_auth=WS-TOK".parse().unwrap());
    let (mut pty_ws, _) = connect_async(pty_req).await.expect("pty connect");
    let frame = tokio::time::timeout(Duration::from_secs(3), pty_ws.next())
        .await
        .expect("pty error timeout")
        .expect("frame")
        .expect("ok");
    assert!(frame.to_text().unwrap().contains("remote PTY disabled"));
    assert_eq!(pty_start_count.load(Ordering::SeqCst), 0);

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn ws_reports_invalid_frames_and_broadcast_lag_explicitly() {
    let (state, _, _, _) = setup_ws_server(true);
    let hub = WsRelayHub::new();
    let (port, stop_tx) = start_with_options(state, hub.clone(), 0, false)
        .await
        .expect("bind");

    let mut req = format!("ws://127.0.0.1:{port}/v1/ws/session?session_id=live-ws-1&live=1")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Cookie", "zhuye_mobile_auth=WS-TOK".parse().unwrap());
    let (mut ws, _) = connect_async(req).await.expect("connect");
    let _ = ws.next().await; // plugins_configured
    let _ = ws.next().await; // session_configured

    // 无法解析的 Submission 必须回传 invalid_submission 错误事件。
    ws.send(Message::Text(r#"{"bad":"submission"}"#.into()))
        .await
        .unwrap();
    let bad_reply = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("invalid_submission timeout")
        .expect("ws item")
        .expect("ok");
    assert!(
        bad_reply.to_text().unwrap().contains("invalid_submission"),
        "expected invalid_submission, got: {bad_reply:?}"
    );

    // 无关流突发 2300 条事件不得拖垮当前会话通道。
    for i in 0..2300 {
        hub.dispatch_session_event(
            99999,
            Event {
                id: format!("other-{i}"),
                seq: i,
                msg: EventMsg::Custom(zhuye_protocol::CustomEvent {
                    kind: "test.burst".into(),
                    payload: serde_json::json!({}),
                }),
            },
        );
    }
    let active_sid = *hub.active_session_ids().first().expect("active session id");
    hub.dispatch_session_event(
        active_sid,
        Event {
            id: "keepalive-1".into(),
            seq: 1,
            msg: EventMsg::Custom(zhuye_protocol::CustomEvent {
                kind: "test.ping".into(),
                payload: serde_json::json!({}),
            }),
        },
    );
    let ok_ev = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("keepalive timeout")
        .expect("ws item")
        .expect("ok");
    assert!(
        ok_ev.to_text().unwrap().contains("keepalive-1"),
        "expected isolated keepalive event, got: {ok_ev:?}"
    );
    // 向当前会话本身突发超过 512 容量的事件才应触发 stream_lagged。
    for i in 0..700 {
        hub.dispatch_session_event(
            active_sid,
            Event {
                id: format!("lag-{i}"),
                seq: i,
                msg: EventMsg::Custom(zhuye_protocol::CustomEvent {
                    kind: "test.burst".into(),
                    payload: serde_json::json!({}),
                }),
            },
        );
    }
    let reply = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("lagged error timeout")
        .expect("ws item")
        .expect("ok");
    let reply_json: serde_json::Value =
        serde_json::from_str(reply.to_text().unwrap()).expect("valid lag json");
    assert_eq!(reply_json["msg"]["code"], "stream_lagged", "{reply_json}");
    assert!(
        reply_json["msg"]["details"]["skipped"]
            .as_u64()
            .is_some_and(|n| n > 0),
        "expected details.skipped > 0, got: {reply_json}"
    );
    let _ = ws.close(None).await;

    // PTY：非法控制帧报错；无关 PTY 突发不拖垮当前终端，自身超 512 帧才触发溢出。
    let mut pty_req = format!("ws://127.0.0.1:{port}/v1/ws/pty?workspace=/tmp")
        .into_client_request()
        .unwrap();
    pty_req
        .headers_mut()
        .insert("Cookie", "zhuye_mobile_auth=WS-TOK".parse().unwrap());
    let (mut pty_ws, _) = connect_async(pty_req).await.expect("pty connect");
    pty_ws
        .send(Message::Text(r#"{"type":"bogus"}"#.into()))
        .await
        .unwrap();
    let pty_bad = tokio::time::timeout(Duration::from_secs(3), pty_ws.next())
        .await
        .expect("pty bad timeout")
        .expect("frame")
        .expect("ok");
    assert!(
        pty_bad.to_text().unwrap().contains("无法解析终端控制帧"),
        "expected pty parse error, got {pty_bad:?}"
    );
    for _ in 0..2200 {
        hub.dispatch_pty_frame(
            "other-pty".into(),
            r#"{"type":"output","data_b64":""}"#.into(),
        );
    }
    let active_pty = hub.active_pty_ids().into_iter().next().expect("active pty");
    hub.dispatch_pty_frame(
        active_pty.clone(),
        r#"{"type":"output","data_b64":"b2s="}"#.into(),
    );
    let pty_ok = tokio::time::timeout(Duration::from_secs(3), pty_ws.next())
        .await
        .expect("pty ok timeout")
        .expect("frame")
        .expect("ok");
    assert!(
        pty_ok.to_text().unwrap().contains("b2s="),
        "expected isolated pty frame, got {pty_ok:?}"
    );
    for _ in 0..700 {
        hub.dispatch_pty_frame(
            active_pty.clone(),
            r#"{"type":"output","data_b64":""}"#.into(),
        );
    }
    let pty_lag = tokio::time::timeout(Duration::from_secs(3), pty_ws.next())
        .await
        .expect("pty lag timeout")
        .expect("frame")
        .expect("ok");
    assert!(
        pty_lag.to_text().unwrap().contains("终端输出缓冲溢出"),
        "expected pty lag error, got {pty_lag:?}"
    );

    let _ = stop_tx.send(true);
}
