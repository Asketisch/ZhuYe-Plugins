//! 远端 `zhuye` 缺失时的桌面端 `gh-proxy` 中继兜底与平台探测。
//!
//! 本模块只负责探测远端平台及通过 SSH stdin 推送归档，
//! 实际下载与 SHA-256 校验通过 `HostReverseReq::PrepareSubmoduleCliRelay` 委托桌面宿主单一源完成。

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use zhuye_remote_ipc::{
    CliArchiveKind, CliTargetPlatform, HostReverseReq, HostReverseResp, RemoteHost,
};

use super::bootstrap_win::{probe_windows_remote_platform, stream_windows_zip_over_ssh};
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{SshCommandOpts, prepare_ssh_command_with_opts, spawn_error_message};
use crate::runtime_state::SidecarState;

/// 解析 `uname -s; uname -m` 输出为受支持的目标平台；不支持时返回约定退出码 `4`/`5`。
pub fn parse_remote_platform(stdout: &str) -> Result<CliTargetPlatform, (Option<i32>, String)> {
    let mut lines = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let os_raw = lines.next().unwrap_or("");
    let arch_raw = lines.next().unwrap_or("");
    CliTargetPlatform::from_uname(os_raw, arch_raw)
}

/// 判定建连/同步错误信息是否源自远端缺失 `zhuye` 可执行文件。
pub fn is_zhuye_not_found_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    if lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("host_key_untrusted")
        || lower.contains("安全告警")
    {
        return false;
    }
    lower.contains("zhuye: not found")
        || lower.contains("zhuye: command not found")
        || lower.contains("command not found: zhuye")
        || lower.contains("exec: zhuye:")
        || (lower.contains("zhuye")
            && (lower.contains("not found")
                || lower.contains("no such file")
                || lower.contains("未找到命令")
                || lower.contains("找不到文件")
                || lower.contains("is not recognized")))
        || lower.contains("退出码 some(127)")
        || lower.contains("exit code 127")
}

/// 探测远端主机 OS 与 CPU 架构（先尝试 POSIX `uname`，若失败回退 Windows PowerShell 探测）。
pub async fn probe_remote_platform_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
) -> Result<CliTargetPlatform, String> {
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut cmd, bin, guard) =
        prepare_ssh_command_with_opts(host, "uname -s; uname -m", password, opts)?;
    cmd.stdin(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| "探测远端平台架构超时".to_string())?
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    if out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Ok(plat) = parse_remote_platform(&stdout) {
            return Ok(plat);
        }
    }
    if let Ok(win_plat) = probe_windows_remote_platform(host, password, kh).await {
        return Ok(win_plat);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "探测远端平台失败(退出码 {:?}): {}",
        out.status.code(),
        stderr.trim()
    ))
}

/// 通过 SSH `stdin` 将桌面端已下载并校验的归档流式写入远端解压安装。
async fn stream_archive_install_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
    archive_path: &Path,
    kind: CliArchiveKind,
) -> Result<String, String> {
    if kind == CliArchiveKind::Zip {
        return stream_windows_zip_over_ssh(host, password, kh, archive_path).await;
    }
    let remote_script = if kind == CliArchiveKind::Dmg {
        r#"set -eu
TMP=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-relay.XXXXXX")
cleanup() {
  if [ -d "$TMP/mnt" ]; then hdiutil detach "$TMP/mnt" -force -quiet >/dev/null 2>&1 || true; fi
  rm -rf "$TMP"
}
trap cleanup EXIT
cat > "$TMP/pkg.dmg"
mkdir -p "$TMP/mnt"
hdiutil attach -nobrowse -readonly -mountpoint "$TMP/mnt" "$TMP/pkg.dmg" >/dev/null
SRC_BIN="$TMP/mnt/zhuye"
[ -f "$SRC_BIN" ] || SRC_BIN=$(find "$TMP/mnt" -maxdepth 2 -type f -name zhuye | head -n 1)
[ -n "$SRC_BIN" ] || { echo "zhuye-relay: binary missing inside dmg" >&2; exit 1; }
mkdir -p "$HOME/.local/bin"
install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
"$HOME/.local/bin/zhuye" --version
"#
    } else {
        r#"set -eu
TMP=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-relay.XXXXXX")
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/pkg.tar.gz"
tar -tzf "$TMP/pkg.tar.gz" >/dev/null 2>&1
tar xzf "$TMP/pkg.tar.gz" -C "$TMP"
SRC_BIN=$(find "$TMP" -maxdepth 3 -type f -name zhuye | head -n 1)
[ -n "$SRC_BIN" ] || { echo "zhuye-relay: binary missing inside archive" >&2; exit 1; }
mkdir -p "$HOME/.local/bin"
install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
"$HOME/.local/bin/zhuye" --version
"#
    };

    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, remote_script, password, opts)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    // 修复原因/依据：远端提前失败时会关闭 stdin 触发 BrokenPipe，先暂存写入错误并在等待子进程结束后合并 stderr。
    let mut write_err: Option<String> = None;
    if let Some(mut stdin) = child.stdin.take() {
        match tokio::fs::File::open(archive_path).await {
            Ok(mut file) => {
                let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remain, tokio::io::copy(&mut file, &mut stdin)).await {
                    Ok(Ok(_)) => {
                        let _ = stdin.shutdown().await;
                    }
                    Ok(Err(e)) => {
                        write_err = Some(format!("经 SSH 推送安装包失败: {e}"));
                    }
                    Err(_) => {
                        let _ = child.kill().await;
                        drop(guard);
                        return Err("经 SSH 推送安装 zhuye 超时".to_string());
                    }
                }
            }
            Err(e) => {
                let _ = child.kill().await;
                drop(guard);
                return Err(format!("打开本地缓存安装包失败: {e}"));
            }
        }
    }
    let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
    let out = tokio::time::timeout(remain, child.wait_with_output())
        .await
        .map_err(|_| "经 SSH 推送安装 zhuye 超时".to_string())?
        .map_err(|e| format!("等待远端解压安装失败: {e}"))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail = stderr.lines().last().unwrap_or("");
        return Err(match (write_err, tail.is_empty()) {
            (Some(we), true) => we,
            (Some(we), false) => format!("{we}: {tail}"),
            (None, _) => format!("SSH 推送安装失败(退出码 {:?}): {tail}", out.status.code()),
        });
    }
    if let Some(we) = write_err {
        return Err(we);
    }
    let version = String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("installed")
        .trim()
        .to_string();
    Ok(version)
}

/// 桌面端中继兜底：请求宿主经 `gh-proxy` 缓存校验下载匹配平台包，再经 SSH stdin 安装。
pub async fn install_via_desktop_relay(
    state: &SidecarState,
    host: &RemoteHost,
    password: Option<&str>,
) -> Result<String, String> {
    let kh = ensure_host_trusted_for_cli(host).await?;
    let platform = probe_remote_platform_over_ssh(host, password, kh.clone()).await?;
    let resp = state
        .call_host(HostReverseReq::PrepareSubmoduleCliRelay {
            os: platform.os.clone(),
            arch: platform.arch.clone(),
        })
        .await?;
    let val = match resp {
        HostReverseResp::Json(v) => v,
        _ => return Err("宿主返回非预期 CLI 中继载荷".to_string()),
    };
    let archive_path = val
        .get("archive_path")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "宿主未返回有效归档路径".to_string())?;
    let used_mirror = val
        .get("mirror")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let kind_str = val.get("kind").and_then(|v| v.as_str()).unwrap_or("tar_gz");
    let kind = match kind_str {
        "dmg" => CliArchiveKind::Dmg,
        "zip" => CliArchiveKind::Zip,
        _ => CliArchiveKind::TarGz,
    };
    tracing::info!(
        target: "zhuye_remote",
        mirror = %used_mirror,
        triple = %platform.triple,
        "Sidecar 已从宿主获得远端 CLI 归档，开始 SSH 流式推送"
    );
    stream_archive_install_over_ssh(host, password, kh, Path::new(archive_path), kind).await
}
