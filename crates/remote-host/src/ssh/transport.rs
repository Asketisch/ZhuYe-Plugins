//! 跨平台 OpenSSH 二进制解析、`CREATE_NO_WINDOW` 封装、`known_hosts` 路径解析与 Unix ControlMaster 复用。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use zhuye_remote_ipc::RemoteHost;

use super::askpass;

/// 传输二进制覆盖 env（测试 stub 注入点；生产不设）。
pub const SSH_BIN_ENV: &str = "ZHUYE_REMOTE_SSH_BIN";
/// 测试隔离用 `known_hosts` 文件路径覆盖 env。
pub const KNOWN_HOSTS_ENV: &str = "ZHUYE_REMOTE_KNOWN_HOSTS";
/// 远端执行 `zhuye` 命令时统一注入的 PATH 前导。
pub const REMOTE_PATH_PRELUDE: &str = "PATH=\"$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:/opt/homebrew/bin:$PATH\"; export PATH";

/// 拼装含 GUI 常见目录的 `PATH` 字符串（Finder / Dock 启动兜底）。
pub fn effective_path() -> Option<String> {
    let raw = std::env::var("PATH").unwrap_or_default();
    #[cfg(unix)]
    let extras: &[&str] = &[
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ];
    #[cfg(not(unix))]
    let extras: &[&str] = &[];
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&raw).collect();
    for extra in extras {
        let ep = PathBuf::from(extra);
        if !dirs.contains(&ep) {
            dirs.push(ep);
        }
    }
    std::env::join_paths(dirs)
        .ok()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
}

/// 校验 SSH 主机/用户目标参数，拒绝 `-` 前缀选项注入与空白/控制字符。
pub fn validate_ssh_target(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("SSH 主机不能为空".to_string());
    }
    if trimmed.starts_with('-') {
        return Err(format!("非法的 SSH 主机参数（禁止以 '-' 开头）: {trimmed}"));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("SSH 主机不能包含空白或控制字符: {trimmed:?}"));
    }
    Ok(trimmed)
}

/// 校验独立 SSH 用户名字段（禁止 `-` 开头、`@` 及空白/控制字符）。
pub fn validate_ssh_user(raw: &str) -> Result<&str, String> {
    let trimmed = validate_ssh_target(raw)?;
    if trimmed.contains('@') {
        return Err(format!("SSH 用户名不能包含 '@': {trimmed:?}"));
    }
    Ok(trimmed)
}

/// POSIX sh 单引号引用（内嵌单引号按 `'\''` 转义）。
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 解析本机 `known_hosts` 规范路径（测试允许通过 `ZHUYE_REMOTE_KNOWN_HOSTS` 隔离）。
pub fn known_hosts_path() -> Option<PathBuf> {
    if let Some(ov) = std::env::var_os(KNOWN_HOSTS_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(ov));
    }
    let home = if cfg!(target_os = "windows") {
        std::env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
            .or_else(|| dirs::home_dir().map(|p| p.into_os_string()))
    } else {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .or_else(|| dirs::home_dir().map(|p| p.into_os_string()))
    }?;
    Some(PathBuf::from(home).join(".ssh").join("known_hosts"))
}

/// 确保 `known_hosts` 父目录（Unix `0o700`）与空文件（Unix `0o600`）已就绪。
pub fn ensure_known_hosts_file(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("创建 SSH 目录失败({}): {e}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    if !path.exists() {
        std::fs::write(path, b"")
            .map_err(|e| format!("初始化 known_hosts 失败({}): {e}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

/// 在给定目录列表中按当前平台（含 `.exe`）查找可执行工具路径。
pub fn find_tool_in_dirs(tool: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") && !tool.ends_with(".exe") {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    };
    for dir in dirs {
        let candidate = dir.join(&exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 解析跨平台 SSH 工具路径（`ssh` / `ssh-keygen` / `ssh-keyscan`）。
pub fn resolve_ssh_tool(tool: &str, override_bin: Option<&str>) -> String {
    if tool == "ssh" {
        if let Some(explicit) = override_bin.map(str::trim).filter(|s| !s.is_empty()) {
            return explicit.to_string();
        }
        if let Some(env_bin) = std::env::var_os(SSH_BIN_ENV).filter(|v| !v.is_empty()) {
            return PathBuf::from(env_bin).to_string_lossy().into_owned();
        }
    }
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Some(explicit) = override_bin.map(str::trim).filter(|s| !s.is_empty())
        && let Some(parent) = PathBuf::from(explicit).parent()
        && !parent.as_os_str().is_empty()
    {
        candidate_dirs.push(parent.to_path_buf());
    }
    if let Some(env_bin) = std::env::var_os(SSH_BIN_ENV).filter(|v| !v.is_empty())
        && let Some(parent) = PathBuf::from(env_bin).parent()
        && !parent.as_os_str().is_empty()
    {
        candidate_dirs.push(parent.to_path_buf());
    }
    if let Some(path_str) = effective_path() {
        candidate_dirs.extend(std::env::split_paths(path_str.as_str()));
    } else if let Some(path_os) = std::env::var_os("PATH") {
        candidate_dirs.extend(std::env::split_paths(&path_os));
    }
    if cfg!(target_os = "windows") {
        if let Some(sysroot) = std::env::var_os("SystemRoot").filter(|v| !v.is_empty()) {
            candidate_dirs.push(PathBuf::from(sysroot).join("System32").join("OpenSSH"));
        }
        for key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(pf) = std::env::var_os(key).filter(|v| !v.is_empty()) {
                candidate_dirs.push(PathBuf::from(pf).join("Git").join("usr").join("bin"));
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            candidate_dirs.push(
                PathBuf::from(local)
                    .join("Programs")
                    .join("Git")
                    .join("usr")
                    .join("bin"),
            );
        }
    }
    if let Some(found) = find_tool_in_dirs(tool, &candidate_dirs) {
        return found.to_string_lossy().into_owned();
    }
    if cfg!(target_os = "windows") && !tool.ends_with(".exe") {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    }
}

/// SSH 命令装配选项。
#[derive(Debug, Clone, Default)]
pub struct SshCommandOpts {
    pub use_password: bool,
    pub known_hosts_file: Option<String>,
    pub strict_host_key: Option<&'static str>,
    pub control_path: Option<String>,
}

#[cfg(unix)]
const CONTROL_PATH_PERCENT_C_EXTRA: usize = 38;
#[cfg(unix)]
const OPENSSH_MUX_TEMP_SUFFIX_LEN: usize = 17;
#[cfg(unix)]
const MAX_UNIX_SOCKET_LISTENER_LEN: usize = 100;

/// 拼装 OpenSSH `-o key=path` 参数：仅在路径包含空白字符时追加双引号，避免词法切分。
pub(crate) fn format_ssh_path_option(key: &str, path: &str) -> String {
    if path.chars().any(char::is_whitespace) {
        format!("{key}=\"{path}\"")
    } else {
        format!("{key}={path}")
    }
}

#[cfg(unix)]
pub(crate) fn select_unix_control_path(
    candidates: &[PathBuf],
    owner_uid: Option<u32>,
) -> Option<String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    for dir in candidates {
        let Some(dir_str) = dir.to_str() else {
            continue;
        };
        if dir_str
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '%')
        {
            continue;
        }
        let sock = dir.join("c-%C");
        if sock.as_os_str().len() + CONTROL_PATH_PERCENT_C_EXTRA + OPENSSH_MUX_TEMP_SUFFIX_LEN
            >= MAX_UNIX_SOCKET_LISTENER_LEN
        {
            continue;
        }
        if !dir.exists() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            if builder.create(dir).is_err() {
                continue;
            }
        }
        let Ok(meta) = std::fs::symlink_metadata(dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Some(uid) = owner_uid
            && meta.uid() != uid
        {
            continue;
        }
        if std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).is_err() {
            continue;
        }
        return Some(sock.to_string_lossy().into_owned());
    }
    None
}

/// Unix ControlMaster 复用的短 socket 路径（总长 < 100 字节 SunPath 上限）。
pub fn unix_control_path() -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let owner_uid = dirs::home_dir()
            .and_then(|h| std::fs::metadata(h).ok())
            .map(|m| m.uid());
        let user_suffix = match owner_uid {
            Some(uid) => uid.to_string(),
            None => {
                let user = std::env::var("USER").unwrap_or_else(|_| "u".into());
                let user_tag: String = user
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(8)
                    .collect();
                if user_tag.is_empty() {
                    "u".to_string()
                } else {
                    user_tag
                }
            }
        };
        let zcm_dir_name = format!("zcm-{user_suffix}");

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
            candidates.push(PathBuf::from(xdg).join("zcm"));
        }
        let temp_candidate = std::env::temp_dir().join(&zcm_dir_name);
        candidates.push(temp_candidate.clone());
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".zhuye").join("cm"));
        }
        let tmp_fallback = PathBuf::from(format!("/tmp/{zcm_dir_name}"));
        if tmp_fallback != temp_candidate {
            candidates.push(tmp_fallback);
        }

        select_unix_control_path(&candidates, owner_uid)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// 根据认证策略、`known_hosts` 与复用选项拼装 OpenSSH CLI 参数列表。
pub fn ssh_argv_with_options(
    host: &RemoteHost,
    script: &str,
    opts: &SshCommandOpts,
) -> Vec<String> {
    let target = match &host.user {
        Some(user) => format!("{user}@{}", host.host),
        None => host.host.clone(),
    };
    let bin = resolve_ssh_tool("ssh", host.ssh_bin.as_deref());
    let mut argv = vec![bin];
    if opts.use_password {
        argv.extend([
            "-o".into(),
            "NumberOfPasswordPrompts=1".into(),
            "-o".into(),
            "PreferredAuthentications=publickey,keyboard-interactive,password".into(),
        ]);
    } else {
        argv.extend(["-o".into(), "BatchMode=yes".into()]);
    }
    argv.extend(["-o".into(), "ConnectTimeout=10".into()]);
    if let Some(strict) = opts.strict_host_key {
        argv.extend(["-o".into(), format!("StrictHostKeyChecking={strict}")]);
    }
    if let Some(ref kh) = opts.known_hosts_file {
        argv.extend([
            "-o".into(),
            format_ssh_path_option("UserKnownHostsFile", kh),
        ]);
    }
    if let Some(ref cp) = opts.control_path {
        argv.extend([
            "-o".into(),
            "ControlMaster=auto".into(),
            "-o".into(),
            format_ssh_path_option("ControlPath", cp),
            "-o".into(),
            "ControlPersist=120s".into(),
        ]);
    }
    if host.port != 22 {
        argv.push("-p".into());
        argv.push(host.port.to_string());
    }
    argv.push(target);
    argv.push("--".into());
    argv.push("sh".into());
    argv.push("-lc".into());
    argv.push(sh_quote(script));
    argv
}

/// 构造可执行 SSH 子进程，自动装配 `PATH`、`CREATE_NO_WINDOW`、`known_hosts` 与 `AskpassGuard`。
pub fn prepare_ssh_command_with_opts(
    host: &RemoteHost,
    script: &str,
    password: Option<&str>,
    mut opts: SshCommandOpts,
) -> Result<
    (
        tokio::process::Command,
        String,
        Option<askpass::AskpassGuard>,
    ),
    String,
> {
    validate_ssh_target(&host.host)?;
    if let Some(ref user) = host.user {
        validate_ssh_user(user)?;
    }
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    opts.use_password = clean_pw.is_some();
    if opts.known_hosts_file.is_none()
        && let Some(kh) = known_hosts_path()
    {
        opts.known_hosts_file = Some(kh.to_string_lossy().into_owned());
    }
    let mut argv = ssh_argv_with_options(host, script, &opts);
    let bin = argv.remove(0);
    let mut command = tokio::process::Command::new(&bin);
    if let Some(path) = effective_path() {
        command.env("PATH", path);
    }
    crate::win_process::apply_windows_no_window_tokio(&mut command);
    command
        .kill_on_drop(true)
        .args(&argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let guard = if let Some(pw) = clean_pw {
        let g = askpass::AskpassGuard::new(pw)?;
        g.apply_to(&mut command);
        Some(g)
    } else {
        None
    };
    Ok((command, bin, guard))
}

async fn drain_pipe_bounded<R: tokio::io::AsyncRead + Unpin>(
    pipe: Option<R>,
    max_bytes: usize,
) -> Vec<u8> {
    use tokio::io::AsyncReadExt;
    let mut kept = Vec::new();
    let Some(mut reader) = pipe else {
        return kept;
    };
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if kept.len() < max_bytes {
                    let take = n.min(max_bytes - kept.len());
                    kept.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
    kept
}

/// 在超时与字节上限内并发排空 stdout/stderr 到 EOF；超时立即 drop 管道任务并 kill/wait 子进程。
pub(crate) async fn run_child_bounded(
    child: &mut tokio::process::Child,
    timeout: std::time::Duration,
    max_stdout: usize,
    max_stderr: usize,
    timeout_msg: &str,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String> {
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let work = async {
        let (stdout, stderr, status) = tokio::join!(
            drain_pipe_bounded(stdout_pipe, max_stdout),
            drain_pipe_bounded(stderr_pipe, max_stderr),
            child.wait(),
        );
        status.map(|s| (s, stdout, stderr))
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(Ok(res)) => Ok(res),
        Ok(Err(e)) => Err(format!("读取远端命令输出失败: {e}")),
        Err(_) => {
            let _ = child.kill().await;
            let _ = tokio::time::timeout(std::time::Duration::from_millis(200), child.wait()).await;
            Err(timeout_msg.to_string())
        }
    }
}

/// ssh 进程 spawn 失败的错误文案。
pub fn spawn_error_message(bin: &str, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        return format!(
            "未找到 ssh 可执行文件({bin}):{};可在主机设置填写 ssh 路径或设置 {SSH_BIN_ENV}",
            if cfg!(target_os = "windows") {
                "Windows 需在「设置 → 应用 → 可选功能」安装 OpenSSH 客户端，或安装 Git for Windows"
            } else {
                "macOS/Linux 系统自带 ssh，PATH 可能异常"
            }
        );
    }
    format!("ssh 进程启动失败({bin}): {e}")
}
