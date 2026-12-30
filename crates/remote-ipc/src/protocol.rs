//! 宿主 ↔ `zhuye-remote-host` Sidecar 双向多路复用帧协议定义。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zhuye_protocol::{Event, RolloutRecord, SessionInfo, Submission};

use crate::types_ssh::{
    DownloadAccelSnapshot, HostKeyCheckOutcome, PtyEventDto, RemoteConnectStage,
    RemoteConnectedSessionDto, RemoteDirBrowseListing, RemoteHistorySession, RemoteHost,
    RemoteSessionInfo,
};
use crate::types_tailscale::{
    DiscoveredTailscalePeer, LiveSessionSummary, RemoteConfig, SharedWorkspaceEntry,
    TailscaleMeshDiscovery, TailscalePeerEndpoint, TailscaleStatus,
};

/// 宿主发送给 `zhuye-remote-host` Sidecar 的协议帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostToRemoteMsg {
    /// 握手确认并下发初始配置、submodule 版本与加速镜像选项。
    Hello {
        token: String,
        protocol_version: u32,
        submodule_version: String,
        zhuye_home: Option<String>,
        is_isolated: bool,
        config: RemoteConfig,
        download_accel: DownloadAccelSnapshot,
    },
    /// 动态配置/镜像选项热更新。
    UpdateConfig {
        config: RemoteConfig,
        download_accel: DownloadAccelSnapshot,
    },
    /// 调用 Sidecar RPC（对应回传 `RemoteToHostMsg::Response`）。
    Request { req_id: u64, req: SidecarRequest },
    /// 响应 Sidecar 发起的反向宿主 RPC。
    ReverseResponse {
        rev_id: u64,
        result: Result<HostReverseResp, String>,
    },
    /// 宿主向 Sidecar 主动下推本地 HostedSession / 本地 PTY 输出帧（转发给入站 WebSocket 客户端）。
    Push { event: HostPushEvent },
    /// 请求优雅停机（关闭 4732 监听与全部远端连接并退出）。
    Shutdown,
}

/// 宿主向 Sidecar 下推的入站服务中继事件。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "push", rename_all = "snake_case")]
pub enum HostPushEvent {
    HostedSessionEvent { stream_id: u64, event: Box<Event> },
    HostedPtyEvent { id: String, frame_json: String },
}

/// `zhuye-remote-host` Sidecar 发送给宿主的协议帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteToHostMsg {
    /// 子端首帧身份认证（携带宿主注入的随机 Token，供宿主常量时间校验后再下发 `Hello`）。
    ClientAuth { token: String },
    /// 连接并鉴权成功，汇报版本与已绑定监听端口（若启用自启）。
    Ready {
        protocol_version: u32,
        sidecar_version: String,
        status_port: Option<u16>,
    },
    /// 响应宿主的 RPC 调用。
    Response {
        req_id: u64,
        result: Result<SidecarResponse, String>,
    },
    /// 发起反向宿主 RPC（如入站 P2P 工作区数据、HostedSession 托管、SSH 凭据读取）。
    ReverseRequest { rev_id: u64, req: HostReverseReq },
    /// Sidecar 主动推送异步事件（远端会话 EventMsg、PTY 输出、建连进度、状态口变化）。
    Push { event: SidecarPushEvent },
}

/// 宿主调用 Sidecar 的全量 RPC 指令集。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SidecarRequest {
    // ── Tailscale / P2P 网格与状态服务 ──
    TailscaleDetect,
    TailscaleDaemonCommand,
    DiscoverMesh {
        extra_manual_targets: Vec<String>,
    },
    ProbeManualPeer {
        target: String,
        port_override: Option<u16>,
    },
    BrowsePeerDirs {
        endpoint: TailscalePeerEndpoint,
        path: Option<String>,
    },
    ListPeerSessions {
        endpoint: TailscalePeerEndpoint,
        workspace: Option<String>,
        limit: Option<usize>,
        offset: Option<usize>,
    },
    /// 拉取同账号 Tailscale 对端当前打开的前台 / 后台 / 托管实时会话摘要。
    ListPeerLiveSessions {
        endpoint: TailscalePeerEndpoint,
    },
    /// 拉取同账号 Tailscale 对端指定会话快照（历史记录、运行态、挂起交互与在途预览）。
    FetchPeerSessionSnapshot {
        endpoint: TailscalePeerEndpoint,
        sid: String,
        workspace: Option<String>,
    },
    PeerResumeSession {
        op_id: Option<String>,
        endpoint: TailscalePeerEndpoint,
        cwd: String,
        sid: Option<String>,
        unhide: bool,
    },
    ResolvePeerEndpoint {
        host_key: String,
    },
    RegisterPeerEndpoint {
        endpoint: TailscalePeerEndpoint,
    },
    StatusServerStart {
        port: Option<u16>,
    },
    StatusServerStop,
    StatusServerState,

    // ── SSH 主机管理与建连会话 ──
    SshListHosts,
    SshSaveHost {
        entry: RemoteHost,
        password: Option<String>,
        preserve_existing_secret: bool,
    },
    SshRemoveHost {
        name: String,
    },
    SshInspectHostKey {
        host_name: Option<String>,
        host: String,
        port: Option<u16>,
        ssh_bin: Option<String>,
    },
    SshTrustHostKey {
        host: String,
        port: Option<u16>,
        raw_lines: Vec<String>,
    },
    SshTestHost {
        host_name: Option<String>,
        host: String,
        port: Option<u16>,
        user: Option<String>,
        password: Option<String>,
    },
    SshBrowseDirs {
        host_name: String,
        path: Option<String>,
        password: Option<String>,
    },
    SshUpdateDefaultCwd {
        host_name: String,
        cwd: String,
    },
    SshBootstrap {
        op_id: Option<String>,
        host_name: String,
        password: Option<String>,
    },
    SshConnect {
        op_id: Option<String>,
        host_name: String,
        cwd: String,
        password: Option<String>,
        resume_sid: Option<String>,
    },
    SshListHistory {
        host_name: String,
        password: Option<String>,
    },

    // ── 统一远端会话管理（SSH + Tailscale） ──
    RemoteListSessions,
    RemoteIsSession {
        sid: String,
    },
    RemoteSubmit {
        sid: String,
        submission: Box<Submission>,
    },
    RemoteSwitchCwd {
        sid: String,
        new_cwd: String,
    },
    RemoteDisconnect {
        sid: String,
    },
    RemoteTakeReplay {
        sid: String,
    },
    RemoteGetTargetMeta {
        host_key: String,
        cwd: String,
    },

    // ── 透明工作区数据代理（供 services::{files,search,git,pty} 调用） ──
    WorkspaceRpc {
        host_key: String,
        cwd: String,
        kind: WorkspaceRpcKind,
    },
    PtyStart {
        host_key: String,
        cwd: String,
        id: String,
        cols: u16,
        rows: u16,
    },
    PtyWrite {
        id: String,
        data_b64: String,
    },
    PtyResize {
        id: String,
        cols: u16,
        rows: u16,
    },
    PtyClose {
        id: String,
    },

    // ── SSH 受控命令代理（供 files/git/search/shell 使用，不暴露私钥到宿主） ──
    SshExecRaw {
        host_name: String,
        script: String,
        stdin_bytes: Option<Vec<u8>>,
        timeout_secs: u64,
    },
    SshShellStart {
        id: String,
        host: String,
        cmd: String,
    },
    SshShellKill {
        id: String,
    },
}

/// 透明工作区数据代理子操作类型（载荷以 JSON 传递，解耦 Git/Search 大型结构体）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WorkspaceRpcKind {
    FsList {
        path: Option<String>,
        max_depth: Option<usize>,
    },
    FsRead {
        path: String,
    },
    FsWrite {
        path: String,
        content: String,
    },
    Search {
        query: String,
        path: Option<String>,
        max_results: Option<usize>,
        rank: Option<Value>,
    },
    GitStatus,
    GitDiff {
        staged: Option<bool>,
    },
    GitWorkingDiff,
    GitLog {
        limit: Option<usize>,
    },
    GitStage {
        paths: Vec<String>,
    },
    GitUnstage {
        paths: Vec<String>,
    },
    GitCommit {
        message: String,
    },
    GitBranches,
    GitCheckout {
        branch: String,
    },
    GitWorktreesList,
    GitWorktreeCreate {
        name: String,
        branch: Option<String>,
        path: Option<String>,
    },
    GitWorktreeRemove {
        path: String,
        force: bool,
    },
}

/// Sidecar 返回给宿主的 RPC 结果枚举。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "res", content = "payload", rename_all = "snake_case")]
pub enum SidecarResponse {
    Unit,
    String(String),
    OptionalU16(Option<u16>),
    Bool(bool),
    TailscaleStatus(Box<TailscaleStatus>),
    MeshDiscovery(Box<TailscaleMeshDiscovery>),
    DiscoveredPeer(Box<DiscoveredTailscalePeer>),
    DirListing(RemoteDirBrowseListing),
    PeerSessions(Vec<SessionInfo>),
    LiveSessions(Vec<LiveSessionSummary>),
    OptionalEndpoint(Option<TailscalePeerEndpoint>),
    Hosts(Vec<RemoteHost>),
    HostKeyCheck(HostKeyCheckOutcome),
    RemoteSessions(Vec<RemoteSessionInfo>),
    HistorySessions(Vec<RemoteHistorySession>),
    RolloutRecords(Vec<RolloutRecord>),
    ConnectedSession(RemoteConnectedSessionDto),
    Json(Value),
    TargetMeta {
        transport: String,
        host_display: String,
        cwd: String,
    },
    RawCmdOutput {
        code: Option<i32>,
        success: bool,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
}

/// Sidecar 反向调用宿主的请求。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HostReverseReq {
    GetHostStatus,
    ListLocalSharedWorkspaces,
    /// 列出 Desktop 当前已打开的前台 / 后台保活 / 托管会话摘要。
    ListLiveSessions,
    /// 获取指定会话快照（历史记录、挂起交互、运行态、权限模式与在途流缓冲预览）。
    GetSessionSnapshot {
        sid: String,
        workspace: Option<String>,
    },
    GetSshSecret {
        host_name: String,
    },
    StoreSshSecret {
        host_name: String,
        password: String,
    },
    DeleteSshSecret {
        host_name: String,
    },
    /// 请求宿主准备模型与加密凭据同步载荷（`remote_existing_toml: None` 先校验开关与读取密钥；再传远端原 TOML 合并）。
    PrepareModelSync {
        remote_existing_toml: Option<String>,
    },
    LocalWorkspaceHttpRpc {
        method: String,
        path: String,
        query: std::collections::HashMap<String, String>,
        body: Vec<u8>,
    },
    HostedSessionOpen {
        stream_id: u64,
        workspace: String,
        sid: Option<String>,
    },
    HostedSessionSubmit {
        stream_id: u64,
        submission: Box<Submission>,
    },
    HostedSessionClose {
        stream_id: u64,
    },
    LocalPtyStart {
        id: String,
        cwd: String,
        cols: u16,
        rows: u16,
    },
    LocalPtyWrite {
        id: String,
        data_b64: String,
    },
    LocalPtyResize {
        id: String,
        cols: u16,
        rows: u16,
    },
    LocalPtyClose {
        id: String,
    },
    /// 请求宿主经 `gh-proxy` 下载校验并按目标平台预备 submodule CLI 归档（返回本地路径、命中源与归档类型）。
    PrepareSubmoduleCliRelay {
        os: String,
        arch: String,
    },
}

/// 宿主回传给 Sidecar 反向 RPC 的结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "res", content = "payload", rename_all = "snake_case")]
pub enum HostReverseResp {
    Unit,
    OptionalString(Option<String>),
    Json(Value),
    SharedWorkspaces(Vec<SharedWorkspaceEntry>),
    LiveSessions(Vec<LiveSessionSummary>),
    HttpReply {
        status: u16,
        body: String,
    },
    HostedSessionOpened {
        sid: String,
        plugins_event: Box<Event>,
        session_event: Box<Event>,
    },
}

/// Sidecar 主动异步推送给宿主的实时事件。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "push", content = "payload", rename_all = "snake_case")]
pub enum SidecarPushEvent {
    ConnectProgress {
        op_id: String,
        stage: RemoteConnectStage,
    },
    ScopedRemoteEvent {
        sid: String,
        event: Box<Event>,
    },
    PtyEvent(PtyEventDto),
    StatusServerStateChanged {
        port: Option<u16>,
    },
    SshShellOutput {
        id: String,
        stream: String,
        data: String,
    },
    SshShellExited {
        id: String,
        data: String,
    },
}
