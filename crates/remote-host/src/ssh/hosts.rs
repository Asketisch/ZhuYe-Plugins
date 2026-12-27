//! SSH 主机注册表（`$ZHUYE_HOME/remote-hosts.json`）持久化与反向 RPC 密钥读写。

use std::path::PathBuf;

use zhuye_remote_ipc::{HostReverseReq, HostReverseResp, RemoteHost};

use super::transport::{validate_ssh_target, validate_ssh_user};
use crate::runtime_state::{SidecarState, write_atomic};

fn hosts_file(state: &SidecarState) -> Option<PathBuf> {
    state.data_path(&["remote-hosts.json"])
}

/// 读取已保存的 SSH 远程主机清单（缺失则返回空列表）。
pub fn load_hosts(state: &SidecarState) -> Vec<RemoteHost> {
    let Some(path) = hosts_file(state) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// 原子保存 SSH 主机清单。
pub fn save_hosts(state: &SidecarState, hosts: &[RemoteHost]) -> Result<(), String> {
    let path = hosts_file(state).ok_or_else(|| "无法定位数据目录以保存主机清单".to_string())?;
    let json = serde_json::to_string_pretty(hosts).map_err(|e| e.to_string())?;
    write_atomic(&path, json.as_bytes()).map_err(|e| format!("写入 remote-hosts.json 失败: {e}"))
}

/// 按显示名称查找已保存主机。
pub fn find_host(state: &SidecarState, host_name: &str) -> Result<RemoteHost, String> {
    load_hosts(state)
        .into_iter()
        .find(|h| h.name == host_name)
        .ok_or_else(|| format!("远程主机不存在: {host_name}"))
}

/// 通过宿主反向 RPC 安全解析指定主机的有效 SSH 密码。
pub async fn resolve_password(
    state: &SidecarState,
    entry: &RemoteHost,
    explicit: Option<String>,
) -> Option<String> {
    if let Some(pw) = explicit.filter(|s| !s.trim_end_matches(['\r', '\n']).is_empty()) {
        return Some(pw);
    }
    if !entry.has_password {
        return None;
    }
    let resp = state
        .call_host(HostReverseReq::GetSshSecret {
            host_name: entry.name.clone(),
        })
        .await
        .ok()?;
    match resp {
        HostReverseResp::OptionalString(val) => val,
        _ => None,
    }
}

/// 新增或更新 SSH 主机配置并同步密库密码，返回最新主机列表。
pub async fn save_host_full(
    state: &SidecarState,
    mut entry: RemoteHost,
    password: Option<String>,
    preserve_existing_secret: bool,
) -> Result<Vec<RemoteHost>, String> {
    entry.name = entry.name.trim().to_string();
    entry.host = validate_ssh_target(&entry.host)?.to_string();
    if entry.name.is_empty() {
        return Err("name 与 host 不能为空".to_string());
    }
    if entry.port == 0 {
        entry.port = 22;
    }
    entry.user = match entry
        .user
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
    {
        Some(u) => Some(validate_ssh_user(&u)?.to_string()),
        None => None,
    };
    entry.default_cwd = entry
        .default_cwd
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    entry.ssh_bin = entry
        .ssh_bin
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut hosts = load_hosts(state);
    let existing = hosts.iter().find(|h| h.name == entry.name).cloned();
    let existing_has_pw = existing.as_ref().is_some_and(|h| h.has_password);

    let clean_pw = password
        .as_deref()
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    entry.has_password = if let Some(pw) = clean_pw {
        state
            .call_host(HostReverseReq::StoreSshSecret {
                host_name: entry.name.clone(),
                password: pw.to_string(),
            })
            .await?;
        true
    } else if preserve_existing_secret {
        existing_has_pw
    } else {
        false
    };

    if preserve_existing_secret && let Some(prev) = existing {
        if entry.default_cwd.is_none() {
            entry.default_cwd = prev.default_cwd;
        }
        if entry.ssh_bin.is_none() {
            entry.ssh_bin = prev.ssh_bin;
        }
    }

    match hosts.iter_mut().find(|h| h.name == entry.name) {
        Some(slot) => *slot = entry,
        None => hosts.push(entry),
    }
    save_hosts(state, &hosts)?;
    Ok(hosts)
}

/// 删除指定 SSH 主机并清理加密密码（best-effort）。
pub async fn remove_host(state: &SidecarState, name: &str) -> Result<Vec<RemoteHost>, String> {
    let mut hosts = load_hosts(state);
    hosts.retain(|h| h.name != name);
    save_hosts(state, &hosts)?;
    let _ = state
        .call_host(HostReverseReq::DeleteSshSecret {
            host_name: name.to_string(),
        })
        .await;
    Ok(hosts)
}

/// 更新指定 SSH 主机的 `default_cwd`。
pub fn update_default_cwd(state: &SidecarState, host_name: &str, cwd: &str) -> Result<(), String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let mut hosts = load_hosts(state);
    if let Some(entry) = hosts.iter_mut().find(|h| h.name == host_name) {
        entry.default_cwd = Some(trimmed.to_string());
        save_hosts(state, &hosts)?;
    }
    Ok(())
}
