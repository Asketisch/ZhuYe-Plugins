//! 全量本地模型组与 `secret://` 加密凭据向远端主机 `$ZHUYE_HOME` 的安全同步。
//!
//! 本地模型配置提取、密钥解密和 TOML 合并均通过 `HostReverseReq::PrepareModelSync` 在桌面宿主完成，
//! Sidecar 不直接读取本机 `.machine.key` 密钥库。

use std::process::Stdio;

use tokio::io::AsyncWriteExt;
use zhuye_remote_ipc::{HostReverseReq, HostReverseResp, RemoteHost};

use super::transport::{
    REMOTE_PATH_PRELUDE, SshCommandOpts, prepare_ssh_command_with_opts, sh_quote,
    spawn_error_message,
};
use crate::runtime_state::SidecarState;

fn validate_secret_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '-'))
    {
        return Err(format!("非法的 secret 引用键名: {name:?}"));
    }
    Ok(trimmed)
}

async fn run_ssh_script_with_stdin(
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
    script: &str,
    stdin_bytes: Option<&[u8]>,
) -> Result<String, String> {
    let opts = SshCommandOpts {
        known_hosts_file: known_hosts_file.clone(),
        strict_host_key: known_hosts_file.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, script, password, opts)?;
    if stdin_bytes.is_none() {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    let (write_err, status, stdout, stderr) = super::workspace_proxy::run_child_with_stdin_bounded(
        &mut child,
        std::time::Duration::from_secs(20),
        256 * 1024,
        256 * 1024,
        "同步远端模型配置超时",
        |mut stdin| async move {
            if let Some(bytes) = stdin_bytes {
                stdin
                    .write_all(bytes)
                    .await
                    .map_err(|e| format!("写入远端配置/凭据管道失败: {e}"))?;
                let _ = stdin.shutdown().await;
            }
            Ok(())
        },
    )
    .await?;
    drop(guard);
    if !status.success() {
        let stderr_s = String::from_utf8_lossy(&stderr);
        return Err(match (write_err, stderr_s.trim().is_empty()) {
            (Some(we), true) => we,
            (Some(we), false) => format!("{we}: {}", stderr_s.trim()),
            (None, _) => format!(
                "远端同步失败(退出码 {:?}): {}",
                status.code(),
                stderr_s.trim()
            ),
        });
    }
    if let Some(we) = write_err {
        return Err(we);
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// 当开关开启且本地已配置模型组时，将全量本地模型组与凭据同步至远端 `~/.zhuye/`。
pub async fn sync_local_models_to_remote(
    state: &SidecarState,
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
) -> Result<(), String> {
    if !host.sync_local_models {
        return Ok(());
    }
    let resp = state
        .call_host(HostReverseReq::PrepareModelSync {
            remote_existing_toml: None,
        })
        .await?;
    let plan = match resp {
        HostReverseResp::Json(v) => v,
        _ => return Err("宿主返回非预期 PrepareModelSync 载荷".to_string()),
    };
    if !plan
        .get("needed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Ok(());
    }

    // 1. 推送引用的加密凭据到远端 `zhuye secrets set <name>`（stdin）。
    if let Some(arr) = plan.get("secrets").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(pair) = item.as_array() else {
                continue;
            };
            let (Some(name), Some(val)) = (
                pair.first().and_then(|v| v.as_str()),
                pair.get(1).and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            let safe_name = validate_secret_name(name)?;
            let script = format!(
                "{REMOTE_PATH_PRELUDE}; exec zhuye secrets set {}",
                sh_quote(safe_name)
            );
            let mut payload = val.as_bytes().to_vec();
            payload.push(b'\n');
            run_ssh_script_with_stdin(
                host,
                password,
                known_hosts_file.clone(),
                &script,
                Some(&payload),
            )
            .await?;
        }
    }

    // 2. 读取远端现有 config.toml 并委托宿主合并模型配置段。
    let read_script = "dir=\"${ZHUYE_HOME:-$HOME/.zhuye}\"; [ -f \"$dir/config.toml\" ] && cat \"$dir/config.toml\" || true";
    let remote_raw =
        run_ssh_script_with_stdin(host, password, known_hosts_file.clone(), read_script, None)
            .await?;

    let merged_resp = state
        .call_host(HostReverseReq::PrepareModelSync {
            remote_existing_toml: Some(remote_raw),
        })
        .await?;
    let merged_toml = match merged_resp {
        HostReverseResp::Json(v) => v
            .get("merged_toml")
            .and_then(|s| s.as_str())
            .ok_or_else(|| "宿主未返回合并后的 merged_toml".to_string())?
            .to_string(),
        _ => return Err("宿主返回非预期 merged_toml 载荷".to_string()),
    };

    // 3. 首次备份远端 config.toml，再用唯一临时文件（mktemp + umask 077）原子替换，避免固定名竞态/符号链接攻击。
    let write_script = "dir=\"${ZHUYE_HOME:-$HOME/.zhuye}\"; mkdir -p \"$dir\" && chmod 700 \"$dir\" && { [ ! -f \"$dir/config.toml\" ] || [ -f \"$dir/config.toml.bak\" ] || cp \"$dir/config.toml\" \"$dir/config.toml.bak\"; } && tmp=$(umask 077; mktemp \"$dir/.config.toml.tmp.XXXXXX\") && trap 'rm -f \"$tmp\"' EXIT && (umask 077; cat > \"$tmp\") && mv \"$tmp\" \"$dir/config.toml\" && trap - EXIT";
    run_ssh_script_with_stdin(
        host,
        password,
        known_hosts_file,
        write_script,
        Some(merged_toml.as_bytes()),
    )
    .await?;

    Ok(())
}
