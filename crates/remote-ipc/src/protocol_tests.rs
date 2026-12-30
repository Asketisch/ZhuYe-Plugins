//! `remote-ipc` 全量协议帧往返序列化测试（重点覆盖序列/Option/基本类型等新类型变体）。

use serde_json::json;

use crate::{
    HostReverseReq, HostReverseResp, LiveSessionSummary, PtyEventDto, RemoteConnectedSessionDto,
    RemoteHost, RemoteToHostMsg, SharedWorkspaceEntry, SidecarPushEvent, SidecarResponse,
    encode_frame, read_frame,
};

#[tokio::test]
async fn sidecar_and_reverse_response_variants_roundtrip_without_serde_tag_errors() {
    let responses = vec![
        SidecarResponse::Unit,
        SidecarResponse::String("ok".into()),
        SidecarResponse::OptionalU16(None),
        SidecarResponse::OptionalU16(Some(4732)),
        SidecarResponse::Bool(true),
        SidecarResponse::Hosts(vec![RemoteHost {
            name: "mac".into(),
            host: "100.107.6.115".into(),
            port: 22,
            ..Default::default()
        }]),
        SidecarResponse::PeerSessions(vec![]),
        SidecarResponse::LiveSessions(vec![LiveSessionSummary {
            session_id: "sid-live".into(),
            title: "Active chat".into(),
            workspace: "/tmp/proj".into(),
            model: "gpt-test".into(),
            slot: "foreground".into(),
            running: true,
            pending_count: 1,
            permission_mode: Some("auto".into()),
            readonly: false,
        }]),
        SidecarResponse::OptionalEndpoint(None),
        SidecarResponse::RemoteSessions(vec![]),
        SidecarResponse::HistorySessions(vec![]),
        SidecarResponse::RolloutRecords(vec![]),
        SidecarResponse::Json(json!([1, "plain", null])),
        SidecarResponse::ConnectedSession(RemoteConnectedSessionDto {
            sid: "sid-1".into(),
            host_name: "mac".into(),
            cwd: "/srv/app".into(),
            model: "stub/m".into(),
            started_at_rfc3339: None,
            message_count: 1,
            title: Some("hello".into()),
            running: true,
        }),
        SidecarResponse::RawCmdOutput {
            code: Some(0),
            success: true,
            stdout: b"out".to_vec(),
            stderr: Vec::new(),
        },
    ];

    for (idx, resp) in responses.into_iter().enumerate() {
        let msg = RemoteToHostMsg::Response {
            req_id: idx as u64 + 1,
            result: Ok(resp),
        };
        let bytes = encode_frame(&msg).expect("SidecarResponse 帧应可完整序列化");
        let mut slice = &bytes[..];
        let decoded: RemoteToHostMsg = read_frame(&mut slice).await.expect("decode response");
        assert!(matches!(
            decoded,
            RemoteToHostMsg::Response { result: Ok(_), .. }
        ));
    }

    let rev_resps = vec![
        HostReverseResp::Unit,
        HostReverseResp::OptionalString(Some("secret".into())),
        HostReverseResp::Json(json!(["x"])),
        HostReverseResp::SharedWorkspaces(vec![SharedWorkspaceEntry {
            path: "/tmp/proj ".into(),
            label: "proj".into(),
            last_used: 1,
            session_count: 2,
            is_current: true,
        }]),
        HostReverseResp::LiveSessions(vec![LiveSessionSummary {
            session_id: "sid-live".into(),
            title: "Active chat".into(),
            workspace: "/tmp/proj".into(),
            model: "gpt-test".into(),
            slot: "foreground".into(),
            running: true,
            pending_count: 1,
            permission_mode: Some("prompt".into()),
            readonly: false,
        }]),
    ];
    for rev in rev_resps {
        let s = serde_json::to_string(&rev).expect("HostReverseResp serialize");
        let _: HostReverseResp = serde_json::from_str(&s).expect("HostReverseResp deserialize");
    }

    for req in [
        HostReverseReq::ListLiveSessions,
        HostReverseReq::GetSessionSnapshot {
            sid: "sid-live".into(),
            workspace: Some("/tmp/proj".into()),
        },
    ] {
        let s = serde_json::to_string(&req).expect("HostReverseReq serialize");
        let _: HostReverseReq = serde_json::from_str(&s).expect("HostReverseReq deserialize");
    }

    let push = SidecarPushEvent::PtyEvent(PtyEventDto::Output {
        id: "p1".into(),
        data_b64: "YQ==".into(),
    });
    let s = serde_json::to_string(&push).expect("PtyEvent push serialize");
    let _: SidecarPushEvent = serde_json::from_str(&s).expect("PtyEvent push deserialize");
}
