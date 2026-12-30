//! SSH 远程开发主机、目录浏览、主机指纹核验、镜像策略与 PTY 事件共享模型。

use serde::{Deserialize, Serialize};

fn default_port() -> u16 {
    22
}

fn default_true() -> bool {
    true
}

/// 上游 CLI 版本锁定策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliPinPolicy {
    /// 优先下载与 `zhuye-agent` submodule 同版本 Release（未发布该 tag 时自动回退 `latest`）。
    #[default]
    SubmodulePinned,
    /// 严格仅使用与 submodule 同版本的 Release，不回退 `latest`。
    SubmoduleStrict,
    /// 始终追踪上游 `releases/latest`。
    TrackLatest,
}

/// SSH 远端缺失/旧版 `zhuye` CLI 时的下载分发策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BootstrapStrategy {
    /// 命中本地缓存时直接由桌面端推送；否则先远端安装，失败自动切换桌面端 `gh-proxy` 中继兜底。
    #[default]
    Auto,
    /// 优先由桌面端通过 `gh-proxy` 下载校验缓存并经 SSH `stdin` 推送安装。
    DesktopRelayFirst,
    /// 强制在远端直接下载安装，不使用桌面端中继。
    RemoteOnly,
}

/// 进程级全局 GitHub 下载镜像加速策略快照（跨 IPC 传递到 Sidecar）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAccelSnapshot {
    /// `"gh_proxy"` | `"github_direct"` | `"custom"`。
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_mirror: Option<String>,
}

impl Default for DownloadAccelSnapshot {
    fn default() -> Self {
        Self {
            mode: "gh_proxy".to_string(),
            custom_mirror: None,
        }
    }
}

/// 一台 SSH 远程主机注册表条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHost {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default = "default_true")]
    pub sync_local_models: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_bin: Option<String>,
    #[serde(default = "default_true")]
    pub auto_upgrade_cli: bool,
    #[serde(default)]
    pub bootstrap_strategy: BootstrapStrategy,
}

impl Default for RemoteHost {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: default_port(),
            user: None,
            has_password: false,
            sync_local_models: true,
            default_cwd: None,
            ssh_bin: None,
            auto_upgrade_cli: true,
            bootstrap_strategy: BootstrapStrategy::default(),
        }
    }
}

/// SSH 远程会话建连阶段进度事件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum RemoteConnectStage {
    Connecting,
    InstallingCli {
        relay: bool,
    },
    UpgradingCli {
        from_version: String,
        to_version: String,
        relay: bool,
    },
    InstalledCli {
        version: String,
    },
    SyncingConfig,
    StartingServe,
}

/// 活跃或断线可恢复远程会话信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionInfo {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub is_foreground: bool,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disconnect_reason: Option<String>,
}

/// 远程会话摘要（供 `sessions::list_sessions` / UI 展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionRecordDto {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disconnect_reason: Option<String>,
}

/// 远端磁盘上的历史会话摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHistorySession {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub model: Option<String>,
    pub title: Option<String>,
    pub started_at: Option<String>,
    pub message_count: usize,
}

/// 探测到的远端 SSH 主机公钥与指纹。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyFingerprint {
    pub key_type: String,
    pub fingerprint: String,
    pub raw_line: String,
}

/// SSH 建连前主机指纹检查结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum HostKeyCheckOutcome {
    Trusted {
        entry: String,
        known_hosts_path: String,
    },
    Untrusted {
        entry: String,
        host: String,
        port: u16,
        known_hosts_path: String,
        fingerprints: Vec<HostKeyFingerprint>,
    },
    Mismatch {
        entry: String,
        known_hosts_path: String,
        expected: Vec<String>,
        actual: Vec<HostKeyFingerprint>,
    },
}

/// 远端文件浏览器目录条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirEntry {
    pub name: String,
    pub path: String,
}

/// 远端目录浏览结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirBrowseListing {
    pub current_dir: String,
    pub parent_dir: Option<String>,
    pub dirs: Vec<RemoteDirEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zhuye_installed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zhuye_version: Option<String>,
    pub submodule_version: String,
    pub needs_cli_upgrade: bool,
}

/// 跨进程回传的 PTY 事件载荷（与 `services::pty::PtyEvent` 一一对应）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PtyEventDto {
    Output { id: String, data_b64: String },
    Exit { id: String, code: Option<i32> },
}

/// Sidecar 进程运行健康状态摘要（供扩展中心卡片与设置页面展示）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteExtensionHealth {
    pub installed: bool,
    pub enabled: bool,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Sidecar 建连或 `--resume` 成功后回传给宿主的远程会话元数据快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConnectedSessionDto {
    pub sid: String,
    pub host_name: String,
    pub cwd: String,
    #[serde(default)]
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_rfc3339: Option<String>,
    #[serde(default)]
    pub message_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub running: bool,
}

/// 上游预编译 `zhuye` CLI 归档格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliArchiveKind {
    /// Linux / 通用 `.tar.gz`。
    TarGz,
    /// macOS `.dmg` 安装镜像。
    Dmg,
    /// Windows `.zip` 压缩包。
    Zip,
}

/// 归一化后的 CLI 目标平台信息（覆盖 Linux / macOS / Windows 6 大官方发布目标）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliTargetPlatform {
    pub os: String,
    pub arch: String,
    pub triple: String,
    pub dmg_arch: String,
    pub is_darwin: bool,
    pub is_windows: bool,
}

impl CliTargetPlatform {
    /// 返回当前桌面宿主机对应的目标平台。
    pub fn current_host() -> Option<Self> {
        let arch = match std::env::consts::ARCH {
            "x86_64" | "amd64" => "x86_64",
            "aarch64" | "arm64" => "aarch64",
            _ => return None,
        };
        match std::env::consts::OS {
            "linux" => Some(Self::linux(arch)),
            "macos" => Some(Self::darwin(arch)),
            "windows" => Some(Self::windows(arch)),
            _ => None,
        }
    }

    pub fn linux(arch: &str) -> Self {
        Self {
            os: "Linux".into(),
            arch: arch.into(),
            triple: format!("{arch}-unknown-linux-gnu"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" }.into(),
            is_darwin: false,
            is_windows: false,
        }
    }

    pub fn darwin(arch: &str) -> Self {
        Self {
            os: "Darwin".into(),
            arch: arch.into(),
            triple: format!("{arch}-apple-darwin"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" }.into(),
            is_darwin: true,
            is_windows: false,
        }
    }

    pub fn windows(arch: &str) -> Self {
        Self {
            os: "Windows".into(),
            arch: arch.into(),
            triple: format!("{arch}-pc-windows-msvc"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" }.into(),
            is_darwin: false,
            is_windows: true,
        }
    }

    /// 根据远端探测输出的 `OS` 与 `ARCH` 解析目标平台。
    pub fn from_uname(os_raw: &str, arch_raw: &str) -> Result<Self, (Option<i32>, String)> {
        let arch = match arch_raw.trim() {
            "x86_64" | "amd64" | "AMD64" => "x86_64",
            "aarch64" | "arm64" | "ARM64" => "aarch64",
            other => {
                return Err((
                    Some(5),
                    format!(
                        "远端架构 `{other}` 暂无上游产物: 上游 Release 仅提供 x86_64 / aarch64 构建"
                    ),
                ));
            }
        };
        let os_clean = os_raw.trim();
        if os_clean.eq_ignore_ascii_case("Linux") {
            Ok(Self::linux(arch))
        } else if os_clean.eq_ignore_ascii_case("Darwin") {
            Ok(Self::darwin(arch))
        } else if os_clean.eq_ignore_ascii_case("Windows")
            || os_clean.eq_ignore_ascii_case("Windows_NT")
            || os_clean.starts_with("MINGW")
            || os_clean.starts_with("MSYS")
            || os_clean.starts_with("CYGWIN")
        {
            Ok(Self::windows(arch))
        } else {
            Err((
                Some(4),
                format!("远端 OS `{os_clean}` 不支持: zhuye 远端运行支持 Linux / macOS / Windows"),
            ))
        }
    }

    pub fn default_asset_name(&self, version: &str) -> String {
        let ver = version.trim().trim_start_matches(['v', 'V']);
        if self.is_darwin {
            format!("zhuye-{ver}-{}-apple-darwin.dmg", self.dmg_arch)
        } else if self.is_windows {
            format!("zhuye-{ver}-{}.zip", self.triple)
        } else {
            format!("zhuye-{ver}-{}.tar.gz", self.triple)
        }
    }

    pub fn binary_filename(&self) -> &'static str {
        if self.is_windows {
            "zhuye.exe"
        } else {
            "zhuye"
        }
    }
}

/// 从 `zhuye --version` 的输出中提取规范化版本号（如 `"zhuye 0.1.27"` → `Some("0.1.27")`）。
pub fn parse_cli_version_output(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        for tok in trimmed.split_whitespace() {
            let clean = tok.trim_start_matches(['v', 'V']);
            let core = clean.split(['-', '+']).next().unwrap_or("");
            let mut parts = core.split('.');
            let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            if parts.next().is_none()
                && !a.is_empty()
                && !b.is_empty()
                && !c.is_empty()
                && a.chars().all(|ch| ch.is_ascii_digit())
                && b.chars().all(|ch| ch.is_ascii_digit())
                && c.chars().all(|ch| ch.is_ascii_digit())
            {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// 比较核心 SemVer 三元组是否一致（例如 `"0.1.27"` 与 `"0.1.27-9-g38269f1c"` 视为同版本系列）。
pub fn is_cli_version_compatible(installed: &str, expected: &str) -> bool {
    fn core_tuple(v: &str) -> Option<(u64, u64, u64)> {
        let clean = v.trim().trim_start_matches(['v', 'V']);
        let core = clean.split(['-', '+']).next()?;
        let mut p = core.split('.');
        let major = p.next()?.parse().ok()?;
        let minor = p.next()?.parse().ok()?;
        let patch = p.next()?.parse().ok()?;
        Some((major, minor, patch))
    }
    match (core_tuple(installed), core_tuple(expected)) {
        (Some(a), Some(b)) => a == b,
        _ => installed.trim() == expected.trim(),
    }
}
