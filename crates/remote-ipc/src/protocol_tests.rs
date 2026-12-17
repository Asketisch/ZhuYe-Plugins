//! `remote-ipc` 全量协议帧往返序列化测试（重点覆盖序列/Option/基本类型等新类型变体）。

use serde_json::json;

use crate::{
    HostReverseResp, PtyEventDto, RemoteConnectedSessionDto, RemoteHost, RemoteToHostMsg,
    SharedWorkspaceEntry, SidecarPushEvent, SidecarResponse, encode_frame, read_frame,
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
    ];
    for rev in rev_resps {
        let s = serde_json::to_string(&rev).expect("HostReverseResp serialize");
        let _: HostReverseResp = serde_json::from_str(&s).expect("HostReverseResp deserialize");
    }

    let push = SidecarPushEvent::PtyEvent(PtyEventDto::Output {
        id: "p1".into(),
        data_b64: "YQ==".into(),
    });
    let s = serde_json::to_string(&push).expect("PtyEvent push serialize");
    let _: SidecarPushEvent = serde_json::from_str(&s).expect("PtyEvent push deserialize");
}
