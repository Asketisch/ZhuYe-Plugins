//! Tailscale 拓扑、P2P 同账户互信与共享工作区共享数据模型。

use serde::{Deserialize, Serialize};

/// 桌面 daemon / Tailscale P2P 监听默认端口。
pub const DEFAULT_DAEMON_PORT: u16 = 4732;

/// 测试隔离或手动覆盖 `tailscale` CLI 路径的环境变量名。
pub const TAILSCALE_BIN_ENV: &str = "ZHUYE_TAILSCALE_BIN";

fn default_port() -> u16 {
    DEFAULT_DAEMON_PORT
}

fn default_true() -> bool {
    true
}

/// Tailscale 跨设备来访鉴权策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TailscaleTrustMode {
    /// 默认：校验来访 IP 归属 Tailnet 网段并通过 `tailscale whois` 验证同一 UserID 自动互信。
    #[default]
    SameUserAuto,
    /// 同 Tailscale UserID 校验之外，同时要求匹配 Bearer Token。
    SameUserPlusToken,
    /// 兼容传统局域网/移动端模式，强制校验 Bearer Token。
    TokenOnly,
}

/// 远端连接与 Tailscale P2P 共享运行时配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RemoteConfig {
    /// 手动远端 daemon 主机（如 iOS / 手动 P2P 目标）。
    #[serde(default)]
    pub host: String,
    /// 监听或连接端口；默认 4732。
    #[serde(default = "default_port")]
    pub port: u16,
    /// 可选共享 Bearer Token。
    #[serde(default)]
    pub auth_token: Option<String>,
    /// 是否启动时自动连接手工配置的远端目标。
    #[serde(default)]
    pub auto_connect: bool,
    /// 是否向同 Tailscale 账号其他桌面端共享本机工作区目录。
    #[serde(default = "default_true")]
    pub share_workspaces: bool,
    /// 扩展启用后是否随 Sidecar 启动自动开启 P2P 监听服务。
    #[serde(default = "default_true")]
    pub auto_start_daemon: bool,
    /// 是否随 Sidecar 端口提供移动端 Web 控制界面（`/`、`/mobile` 与 `/mobile/api/*`）。
    #[serde(default = "default_true")]
    pub enable_mobile_web: bool,
    /// Tailscale 跨设备访问信任模式。
    #[serde(default)]
    pub trust_mode: TailscaleTrustMode,
    /// 是否允许同一 Tailscale 账号的对端设备读写文件、Git 提交与 PTY。
    #[serde(default = "default_true")]
    pub allow_remote_write: bool,
    /// 本机 CLI 下载安装是否优先锁定 `zhuye-agent` submodule 版本。
    #[serde(default = "default_true")]
    pub local_cli_pin_submodule: bool,
    /// 可选手动指定的 P2P 对端列表（逗号分隔，支持 `IP` / `IP:port` / `URL`）。
    #[serde(default)]
    pub manual_peers: String,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: default_port(),
            auth_token: None,
            auto_connect: false,
            share_workspaces: true,
            auto_start_daemon: true,
            enable_mobile_web: true,
            trust_mode: TailscaleTrustMode::SameUserAuto,
            allow_remote_write: true,
            local_cli_pin_submodule: true,
            manual_peers: String::new(),
        }
    }
}

impl RemoteConfig {
    /// 渲染为 `host:port` 字符串。
    pub fn endpoint(&self) -> String {
        if self.host.contains(':') {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// 当 host 和 auth_token 均已配置时返回 true（兼容手工远端目标判定）。
    pub fn is_ready(&self) -> bool {
        !self.host.is_empty() && self.auth_token.as_deref().is_some_and(|t| !t.is_empty())
    }
}

/// 远程控制扩展运行态快照。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    /// `connected` | `disconnected` | `error`。
    pub state: String,
    pub message: Option<String>,
    pub endpoint: Option<String>,
    pub since_ms: Option<i64>,
}

impl RemoteStatus {
    pub fn disconnected(message: impl Into<String>) -> Self {
        let since_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        Self {
            state: "disconnected".into(),
            message: Some(message.into()),
            endpoint: None,
            since_ms: Some(since_ms),
        }
    }
}

/// 当前登录的 Tailscale 用户身份资料（来自 `Self.UserID` + `User` 映射）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleUserProfile {
    pub user_id: i64,
    pub login_name: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_pic_url: Option<String>,
}

/// 同一 Tailnet 中的对端设备信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeerDevice {
    pub node_id: String,
    pub host_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<i64>,
    pub is_same_user: bool,
    #[serde(default)]
    pub ipv4: Vec<String>,
    #[serde(default)]
    pub ipv6: Vec<String>,
    pub online: bool,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    pub has_ssh_host_keys: bool,
}

/// 本地 Tailscale daemon 自身状态、用户资料与对端设备清单快照。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleStatus {
    pub installed: bool,
    pub running: bool,
    pub version: Option<String>,
    pub dns_name: Option<String>,
    pub host_name: Option<String>,
    pub tailnet_name: Option<String>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub suggested_remote_host: Option<String>,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_user: Option<TailscaleUserProfile>,
    #[serde(default)]
    pub peers: Vec<TailscalePeerDevice>,
}

/// 对端共享的身份快照（`/v1/identity`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailscalePeerIdentity {
    pub node_id: String,
    pub dns_name: String,
    pub host_name: String,
    pub tailscale_ips: Vec<String>,
    pub user_id: Option<i64>,
    pub login_name: String,
    pub display_name: String,
    pub profile_pic_url: Option<String>,
    pub os: String,
    pub desktop_version: String,
    pub submodule_version: String,
    pub share_workspaces: bool,
    pub allow_remote_write: bool,
    pub server_port: u16,
}

/// 暴露给同账户对端的共享工作区摘要（`/v1/workspaces`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedWorkspaceEntry {
    pub path: String,
    pub label: String,
    pub last_used: u64,
    pub session_count: usize,
    pub is_current: bool,
}

/// 网格中探测到的同账号 / 手动对端设备状态与共享工作区清单。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredTailscalePeer {
    pub node_id: String,
    pub peer_key: String,
    pub display_name: String,
    pub dns_name: String,
    pub host_name: String,
    pub tailscale_ips: Vec<String>,
    pub os: String,
    pub online: bool,
    pub same_user: bool,
    pub has_ssh_host_keys: bool,
    pub owner_login: String,
    pub owner_display_name: String,
    pub profile_pic_url: Option<String>,
    pub server_port: u16,
    pub base_url: String,
    pub service_reachable: bool,
    pub share_workspaces: bool,
    pub allow_remote_write: bool,
    pub desktop_version: Option<String>,
    pub submodule_version: Option<String>,
    pub workspaces: Vec<SharedWorkspaceEntry>,
    pub probe_error: Option<String>,
    /// 本次直连探测耗时（毫秒）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    /// 是否由手动 IP / 地址添加的直连节点。
    #[serde(default)]
    pub manual: bool,
}

impl DiscoveredTailscalePeer {
    pub fn to_endpoint(&self, auth_token: Option<String>) -> TailscalePeerEndpoint {
        TailscalePeerEndpoint {
            node_id: self.node_id.clone(),
            display_name: self.display_name.clone(),
            base_url: self.base_url.clone(),
            dns_name: self.dns_name.clone(),
            owner_login: self.owner_login.clone(),
            auth_token,
        }
    }
}

/// 一次完整的本机 + 对端 Tailscale 桌面端拓扑发现快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleMeshDiscovery {
    pub local_status: TailscaleStatus,
    pub local_server_port: Option<u16>,
    pub local_shared_workspaces: Vec<SharedWorkspaceEntry>,
    pub peers: Vec<DiscoveredTailscalePeer>,
}

/// 远程工作区传输协议类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTransportKind {
    #[default]
    Ssh,
    TailscalePeer,
}

/// Tailscale P2P 对端节点访问端点快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeerEndpoint {
    pub node_id: String,
    pub display_name: String,
    pub base_url: String,
    #[serde(default)]
    pub dns_name: String,
    #[serde(default)]
    pub owner_login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
}

/// 构造 `WorkspaceInfo.remote_host` 与前景槽使用的规范 Tailscale 节点键名（`ts:<node_id>`）。
pub fn tailscale_peer_key(node_id: &str) -> String {
    let clean = node_id.trim().strip_prefix("ts:").unwrap_or(node_id.trim());
    format!("ts:{clean}")
}

/// 桌面端实时活跃会话摘要（前台 / 后台保活 / 托管 / 远程占位）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionSummary {
    pub session_id: String,
    pub title: String,
    pub workspace: String,
    pub model: String,
    /// `foreground` | `background` | `hosted` | `remote`。
    pub slot: String,
    pub running: bool,
    pub pending_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// `slot == "remote"` 或服务端关闭 `allow_remote_write` 时标记为只读提示。
    #[serde(default)]
    pub readonly: bool,
}

/// 从 `remote_host` 标识解析是否为 Tailscale P2P 对端键名。
pub fn parse_tailscale_peer_key(remote_host: &str) -> Option<&str> {
    remote_host
        .trim()
        .strip_prefix("ts:")
        .filter(|id| !id.is_empty())
}
