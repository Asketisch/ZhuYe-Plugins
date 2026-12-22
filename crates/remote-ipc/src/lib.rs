//! 烛夜远程连接扩展（`remote-connect` / Tailscale P2P / SSH）IPC 协议层。
//!
//! 本 crate 仅定义跨进程消息与共享数据结构，不包含网络服务与 GUI 逻辑，
//! 供 `desktop-host` 与独立 Sidecar 二进制 `zhuye-remote-host` 共同依赖。

pub mod codec;
pub mod protocol;
#[cfg(test)]
mod protocol_tests;
pub mod qr;
mod qr_layout;
pub mod types_ssh;
pub mod types_tailscale;

pub use codec::{
    MAX_REMOTE_IPC_FRAME_BYTES, REMOTE_IPC_PROTOCOL_VERSION, encode_frame, read_frame, write_frame,
};
pub use protocol::{
    HostPushEvent, HostReverseReq, HostReverseResp, HostToRemoteMsg, RemoteToHostMsg,
    SidecarPushEvent, SidecarRequest, SidecarResponse, WorkspaceRpcKind,
};
pub use qr::{QrMatrix, encode_qr};
pub use types_ssh::{
    BootstrapStrategy, CliArchiveKind, CliPinPolicy, CliTargetPlatform, DownloadAccelSnapshot,
    HostKeyCheckOutcome, HostKeyFingerprint, PtyEventDto, RemoteConnectStage,
    RemoteConnectedSessionDto, RemoteDirBrowseListing, RemoteDirEntry, RemoteExtensionHealth,
    RemoteHistorySession, RemoteHost, RemoteSessionInfo, RemoteSessionRecordDto,
    is_cli_version_compatible, parse_cli_version_output,
};
pub use types_tailscale::{
    DEFAULT_DAEMON_PORT, DiscoveredTailscalePeer, LiveSessionSummary, RemoteConfig, RemoteStatus,
    RemoteTransportKind, SharedWorkspaceEntry, TAILSCALE_BIN_ENV, TailscaleMeshDiscovery,
    TailscalePeerDevice, TailscalePeerEndpoint, TailscalePeerIdentity, TailscaleStatus,
    TailscaleTrustMode, TailscaleUserProfile, parse_tailscale_peer_key, tailscale_peer_key,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_key_and_remote_config_helpers_behave_cleanly() {
        assert_eq!(tailscale_peer_key("n123"), "ts:n123");
        assert_eq!(tailscale_peer_key("ts:n123"), "ts:n123");
        assert_eq!(parse_tailscale_peer_key("ts:n123"), Some("n123"));
        assert_eq!(parse_tailscale_peer_key("prod-box"), None);

        let mut cfg = RemoteConfig {
            host: "100.107.6.115".into(),
            ..Default::default()
        };
        assert_eq!(cfg.endpoint(), "100.107.6.115:4732");
        assert!(!cfg.is_ready());
        cfg.auth_token = Some("tok".into());
        assert!(cfg.is_ready());
    }
}
