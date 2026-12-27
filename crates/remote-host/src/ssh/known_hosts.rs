//! 首次 SSH 连接 `known_hosts` 主机密钥预检、指纹解析与用户确认写入。

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::process::Stdio;

use tokio::io::AsyncWriteExt;
use zhuye_remote_ipc::{HostKeyCheckOutcome, HostKeyFingerprint, RemoteHost};

#[cfg(test)]
use super::transport::SSH_BIN_ENV;
use super::transport::{
    ensure_known_hosts_file, known_hosts_path, resolve_ssh_tool, validate_ssh_target,
};
use crate::win_process::apply_windows_no_window_tokio;

/// 生成 OpenSSH `known_hosts` 标准主机键名（非 22 端口使用 `[host]:port`）。
pub fn known_hosts_entry(host: &str, port: u16) -> String {
    let h = host.trim();
    if port == 22 {
        h.to_string()
    } else {
        format!("[{h}]:{port}")
    }
}

// 修复原因/依据：生产环境绝不得因同目录缺少 ssh-keyscan 而跳过主机公钥校验，该桩判断仅限单元测试使用。
#[cfg(test)]
fn is_stub_ssh_without_keyscan(host: &RemoteHost) -> bool {
    let custom_ssh = host
        .ssh_bin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os(SSH_BIN_ENV)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        });
    let Some(ssh_path) = custom_ssh else {
        return false;
    };
    let Some(parent) = ssh_path.parent() else {
        return true;
    };
    let ks_name = if cfg!(target_os = "windows") {
        "ssh-keyscan.exe"
    } else {
        "ssh-keyscan"
    };
    !parent.join(ks_name).is_file()
}

fn extract_key_pair(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let idx = if parts[0].starts_with('@') { 2 } else { 1 };
    let kt = *parts.get(idx)?;
    let blob = *parts.get(idx + 1)?;
    Some((kt.to_string(), blob.to_string()))
}

async fn lookup_local_keys(entry: &str, kh_path: &Path, override_bin: Option<&str>) -> Vec<String> {
    if !kh_path.is_file() {
        return Vec::new();
    }
    let keygen = resolve_ssh_tool("ssh-keygen", override_bin);
    let mut cmd = tokio::process::Command::new(&keygen);
    apply_windows_no_window_tokio(&mut cmd);
    cmd.kill_on_drop(true)
        .args(["-F", entry, "-f"])
        .arg(kh_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(Ok(out)) = tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(ToOwned::to_owned)
        .collect()
}

async fn scan_remote_fingerprints(
    host: &RemoteHost,
    entry: &str,
) -> Result<Vec<HostKeyFingerprint>, String> {
    let keyscan = resolve_ssh_tool("ssh-keyscan", host.ssh_bin.as_deref());
    let mut scan_cmd = tokio::process::Command::new(&keyscan);
    apply_windows_no_window_tokio(&mut scan_cmd);
    scan_cmd.kill_on_drop(true).args(["-T", "5"]);
    if host.port != 22 {
        scan_cmd.args(["-p", &host.port.to_string()]);
    }
    scan_cmd
        .arg(host.host.trim())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let scan_out = tokio::time::timeout(std::time::Duration::from_secs(8), scan_cmd.output())
        .await
        .map_err(|_| format!("ssh-keyscan 扫描主机指纹超时({entry})"))?
        .map_err(|e| format!("无法执行 ssh-keyscan({keyscan}): {e}"))?;
    let raw_lines: Vec<String> = String::from_utf8_lossy(&scan_out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && extract_key_pair(l).is_some())
        .map(ToOwned::to_owned)
        .collect();
    if raw_lines.is_empty() {
        let err = String::from_utf8_lossy(&scan_out.stderr);
        return Err(format!("未能从远端获取 SSH 公钥({entry}): {}", err.trim()));
    }

    let payload = format!("{}\n", raw_lines.join("\n"));
    let keygen = resolve_ssh_tool("ssh-keygen", host.ssh_bin.as_deref());
    let mut fp_cmd = tokio::process::Command::new(&keygen);
    apply_windows_no_window_tokio(&mut fp_cmd);
    fp_cmd
        .kill_on_drop(true)
        .args(["-lf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = fp_cmd
        .spawn()
        .map_err(|e| format!("无法执行 ssh-keygen({keygen}): {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let fp_out = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait_with_output())
        .await
        .map_err(|_| "ssh-keygen 解析指纹超时".to_string())?
        .map_err(|e| format!("ssh-keygen 解析指纹失败: {e}"))?;
    let fp_lines: Vec<String> = String::from_utf8_lossy(&fp_out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect();

    Ok(raw_lines
        .into_iter()
        .enumerate()
        .map(|(idx, raw_line)| {
            let kt = extract_key_pair(&raw_line).map_or_else(|| "unknown".into(), |(k, _)| k);
            let fingerprint = fp_lines
                .get(idx)
                .cloned()
                .unwrap_or_else(|| raw_line.clone());
            HostKeyFingerprint {
                key_type: kt,
                fingerprint,
                raw_line,
            }
        })
        .collect())
}

/// 预检指定主机的 `known_hosts` 信任状态。
pub async fn inspect_host_key(host: &RemoteHost) -> Result<HostKeyCheckOutcome, String> {
    validate_ssh_target(&host.host)?;
    let entry = known_hosts_entry(&host.host, host.port);
    #[cfg(test)]
    if is_stub_ssh_without_keyscan(host) {
        let kh = known_hosts_path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Ok(HostKeyCheckOutcome::Trusted {
            entry,
            known_hosts_path: kh,
        });
    }
    let kh_path =
        known_hosts_path().ok_or_else(|| "无法定位用户 .ssh/known_hosts 路径".to_string())?;
    let kh_str = kh_path.to_string_lossy().into_owned();
    let local_lines = lookup_local_keys(&entry, &kh_path, host.ssh_bin.as_deref()).await;
    let scanned = scan_remote_fingerprints(host, &entry).await?;

    if local_lines.is_empty() {
        return Ok(HostKeyCheckOutcome::Untrusted {
            entry,
            host: host.host.clone(),
            port: host.port,
            known_hosts_path: kh_str,
            fingerprints: scanned,
        });
    }

    let local_pairs: BTreeSet<(String, String)> = local_lines
        .iter()
        .filter_map(|l| extract_key_pair(l))
        .collect();
    let any_match = scanned
        .iter()
        .any(|f| extract_key_pair(&f.raw_line).is_some_and(|pair| local_pairs.contains(&pair)));
    if any_match {
        Ok(HostKeyCheckOutcome::Trusted {
            entry,
            known_hosts_path: kh_str,
        })
    } else {
        Ok(HostKeyCheckOutcome::Mismatch {
            entry,
            known_hosts_path: kh_str,
            expected: local_lines,
            actual: scanned,
        })
    }
}

/// 若主机密钥未信任或变更，返回明确阻断错误。
pub async fn ensure_host_trusted_for_cli(host: &RemoteHost) -> Result<Option<String>, String> {
    #[cfg(test)]
    if is_stub_ssh_without_keyscan(host) {
        return Ok(None);
    }
    match inspect_host_key(host).await? {
        HostKeyCheckOutcome::Trusted {
            known_hosts_path, ..
        } => Ok(Some(known_hosts_path)),
        HostKeyCheckOutcome::Untrusted {
            entry,
            known_hosts_path,
            fingerprints,
            ..
        } => {
            let preview = fingerprints
                .iter()
                .map(|f| format!("  - {} {}", f.key_type, f.fingerprint))
                .collect::<Vec<_>>()
                .join("\n");
            Err(format!(
                "HOST_KEY_UNTRUSTED|{entry}|{known_hosts_path}|\n首次连接尚未信任主机 {entry}，请核对以下 SSH 指纹后确认写入 {known_hosts_path}：\n{preview}"
            ))
        }
        HostKeyCheckOutcome::Mismatch {
            entry,
            known_hosts_path,
            actual,
            ..
        } => {
            let preview = actual
                .iter()
                .map(|f| f.fingerprint.clone())
                .collect::<Vec<_>>()
                .join("; ");
            Err(format!(
                "安全告警：主机 {entry} 的 SSH 公钥与 {known_hosts_path} 中的记录不匹配（实测: {preview}），已阻止连接并拒绝发送密码，请核查后手工清理旧条目"
            ))
        }
    }
}

/// 用户确认指纹后，原子追加经校验的 `known_hosts` 公钥行。
pub fn trust_host_key_lines(host: &RemoteHost, raw_lines: &[String]) -> Result<String, String> {
    let kh_path =
        known_hosts_path().ok_or_else(|| "无法定位用户 .ssh/known_hosts 路径".to_string())?;
    trust_host_key_lines_at(&kh_path, host, raw_lines)
}

/// 写入指定 `known_hosts` 文件的内部实现。
pub fn trust_host_key_lines_at(
    kh_path: &Path,
    host: &RemoteHost,
    raw_lines: &[String],
) -> Result<String, String> {
    validate_ssh_target(&host.host)?;
    let entry = known_hosts_entry(&host.host, host.port);
    ensure_known_hosts_file(kh_path)?;
    if raw_lines.is_empty() {
        return Err("未提供可写入的主机公钥行".to_string());
    }
    let existing = match std::fs::read_to_string(kh_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("读取 known_hosts 失败: {e}")),
    };
    // 修复原因/依据：去重键改为 (entry, key_type, blob)，避免已有其它主机的同密钥导致漏写当前主机记录。
    let mut existing_triples: BTreeSet<(String, String, String)> = BTreeSet::new();
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('@') {
            continue;
        }
        let Some((kt, blob)) = extract_key_pair(trimmed) else {
            continue;
        };
        if let Some(first) = trimmed.split_whitespace().next() {
            for host_tok in first.split(',') {
                existing_triples.insert((host_tok.to_string(), kt.clone(), blob.clone()));
            }
        }
    }
    let mut to_append = Vec::new();
    for line in raw_lines {
        let trimmed = line.trim();
        if trimmed.chars().any(char::is_control) {
            return Err("非法的 known_hosts 公钥行（包含控制字符）".to_string());
        }
        if trimmed.starts_with('@') {
            return Err("拒绝写入 @revoked 或 @cert-authority 条目".to_string());
        }
        let Some((kt, blob)) = extract_key_pair(trimmed) else {
            return Err(format!("无效的 SSH 公钥行格式: {trimmed}"));
        };
        if existing_triples.insert((entry.clone(), kt, blob)) {
            let rest = trimmed
                .split_once(char::is_whitespace)
                .map_or("", |(_, r)| r.trim_start());
            // 修复原因/依据：剔除原始行中可能混入的逗号分隔其它主机名，仅保留已校验的目标 entry 防投毒。
            to_append.push(format!("{entry} {rest}"));
        }
    }
    if !to_append.is_empty() {
        let parent = kh_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut tmp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| format!("创建 known_hosts 临时文件失败: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tmp
                .as_file()
                .set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        if !existing.is_empty() {
            tmp.write_all(existing.as_bytes())
                .map_err(|e| format!("写入 known_hosts 临时文件失败: {e}"))?;
            if !existing.ends_with('\n') {
                tmp.write_all(b"\n")
                    .map_err(|e| format!("写入 known_hosts 换行失败: {e}"))?;
            }
        }
        for line in &to_append {
            writeln!(tmp, "{line}").map_err(|e| format!("写入 known_hosts 失败: {e}"))?;
        }
        tmp.flush()
            .map_err(|e| format!("刷新 known_hosts 失败: {e}"))?;
        tmp.as_file()
            .sync_all()
            .map_err(|e| format!("同步 known_hosts 失败: {e}"))?;
        tmp.persist(kh_path)
            .map_err(|e| format!("原子替换 known_hosts 失败: {}", e.error))?;
    }
    Ok(kh_path.to_string_lossy().into_owned())
}
