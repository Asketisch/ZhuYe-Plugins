//! Windows OpenSSH 远端平台探测与 `.zip` 压缩包 PowerShell 流式安装辅助。

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use zhuye_remote_ipc::{CliTargetPlatform, RemoteHost};

use super::askpass::AskpassGuard;
use super::bootstrap_relay::parse_remote_platform;
use super::transport::{
    SshCommandOpts, resolve_ssh_tool, spawn_error_message, ssh_argv_with_options,
};
use crate::runtime_state::base64_encode;

const WINDOWS_PROBE_PS: &str = "Write-Output $env:OS; Write-Output ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture)";

const WINDOWS_ZIP_INSTALL_PS: &str = "\
$ErrorActionPreference='Stop'; \
$ProgressPreference='SilentlyContinue'; \
$tmp=Join-Path $env:TEMP ('zhuye-relay-' + [Guid]::NewGuid().ToString('N')); \
New-Item -ItemType Directory -Path $tmp | Out-Null; \
try { \
  $b64=[Console]::In.ReadToEnd().Trim(); \
  $zip=Join-Path $tmp 'pkg.zip'; \
  [IO.File]::WriteAllBytes($zip, [Convert]::FromBase64String($b64)); \
  Expand-Archive -Path $zip -DestinationPath $tmp -Force; \
  $bin=Get-ChildItem -Path $tmp -Filter 'zhuye.exe' -Recurse | Select-Object -First 1; \
  if (-not $bin) { throw 'zhuye.exe missing inside zip' }; \
  $dest=Join-Path $env:USERPROFILE '.local\\bin'; \
  New-Item -ItemType Directory -Force -Path $dest | Out-Null; \
  $dstBin=Join-Path $dest 'zhuye.exe'; \
  Copy-Item -Path $bin.FullName -Destination $dstBin -Force; \
  & $dstBin --version; \
} finally { Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue }";

/// 将 PowerShell 脚本编码为 UTF-16LE Base64，避免远端 DefaultShell（Git Bash / cmd.exe / PowerShell）展开 `$` 与引号。
pub(crate) fn encode_powershell_command(script: &str) -> String {
    let utf16_le: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64_encode(&utf16_le)
}

/// 构造 Windows 平台探测远端命令（使用 `-EncodedCommand` 兼容 Git Bash 与 cmd.exe）。
pub(crate) fn build_windows_probe_command() -> String {
    let encoded = encode_powershell_command(WINDOWS_PROBE_PS);
    format!("powershell -NoProfile -NonInteractive -EncodedCommand {encoded}")
}

/// 构造 Windows ZIP 流式安装远端命令（关闭进度 CLIXML 并使用 `-EncodedCommand`）。
pub(crate) fn build_windows_zip_install_command() -> String {
    let encoded = encode_powershell_command(WINDOWS_ZIP_INSTALL_PS);
    format!("powershell -NoProfile -NonInteractive -EncodedCommand {encoded}")
}

/// 通过 Windows OpenSSH PowerShell 探测远端 OS 与架构。
pub async fn probe_windows_remote_platform(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
) -> Result<CliTargetPlatform, String> {
    let mut argv = Vec::new();
    let bin = resolve_ssh_tool("ssh", host.ssh_bin.as_deref());
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let opts = SshCommandOpts {
        use_password: clean_pw.is_some(),
        known_hosts_file: kh,
        strict_host_key: Some("yes"),
        ..Default::default()
    };
    let base_argv = ssh_argv_with_options(host, "echo __WIN__", &opts);
    let dd = base_argv
        .iter()
        .position(|a| a == "--")
        .unwrap_or(base_argv.len());
    argv.extend_from_slice(&base_argv[1..dd]);
    argv.push("--".into());
    argv.push(build_windows_probe_command());

    let mut cmd = tokio::process::Command::new(&bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.kill_on_drop(true)
        .args(&argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let _guard = clean_pw
        .map(AskpassGuard::new)
        .transpose()?
        .inspect(|g| g.apply_to(&mut cmd));
    let out = tokio::time::timeout(Duration::from_secs(12), cmd.output())
        .await
        .map_err(|_| "Windows 远端探测超时".to_string())?
        .map_err(|e| spawn_error_message(&bin, e))?;
    if !out.status.success() {
        return Err("非 Windows PowerShell OpenSSH".to_string());
    }
    parse_remote_platform(&String::from_utf8_lossy(&out.stdout)).map_err(|(_, msg)| msg)
}

/// 通过 SSH `stdin` Base64 流式推送 `.zip` 至 Windows 远端并用 PowerShell 安装到 `%USERPROFILE%\.local\bin\zhuye.exe`。
pub async fn stream_windows_zip_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
    archive_path: &Path,
) -> Result<String, String> {
    let raw = tokio::fs::read(archive_path)
        .await
        .map_err(|e| format!("读取本地 Windows ZIP 失败: {e}"))?;
    let b64 = base64_encode(&raw);
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let opts = SshCommandOpts {
        use_password: clean_pw.is_some(),
        known_hosts_file: kh,
        strict_host_key: Some("yes"),
        ..Default::default()
    };
    let base_argv = ssh_argv_with_options(host, "echo", &opts);
    let bin = base_argv[0].clone();
    let dd = base_argv
        .iter()
        .position(|a| a == "--")
        .unwrap_or(base_argv.len());

    let mut cmd = tokio::process::Command::new(&bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.kill_on_drop(true)
        .args(&base_argv[1..dd])
        .arg("--")
        .arg(build_windows_zip_install_command())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let guard = clean_pw
        .map(AskpassGuard::new)
        .transpose()?
        .inspect(|g| g.apply_to(&mut cmd));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    // 修复原因/依据：远端 PowerShell 启动即失败时 stdin 会先触发 BrokenPipe (os error 109)，
    // 若此处直接返回会吞掉真实 stderr，故先记录写入错误并在释放 stdin 后继续等待输出。
    let mut write_err: Option<String> = None;
    if let Some(mut stdin) = child.stdin.take() {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remain, stdin.write_all(b64.as_bytes())).await {
            Ok(Ok(())) => {
                let _ = stdin.shutdown().await;
            }
            Ok(Err(e)) => {
                write_err = Some(format!("推送 Windows 安装包失败: {e}"));
            }
            Err(_) => {
                let _ = child.kill().await;
                drop(guard);
                return Err("Windows 远端推送安装超时".to_string());
            }
        }
    }
    let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
    let out = tokio::time::timeout(remain, child.wait_with_output())
        .await
        .map_err(|_| "Windows 远端推送安装超时".to_string())?
        .map_err(|e| format!("等待 Windows 远端安装失败: {e}"))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(match (write_err, stderr.is_empty()) {
            (Some(we), true) => we,
            (Some(we), false) => format!("{we}: {stderr}"),
            (None, _) => format!("Windows SSH 推送安装失败: {stderr}"),
        });
    }
    if let Some(we) = write_err {
        return Err(we);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("installed")
        .trim()
        .to_string())
}
