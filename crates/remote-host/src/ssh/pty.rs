//! SSH 交互伪终端（PTY）池实现（经 `SidecarPushEvent::PtyEvent` 转发输入输出）。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{LazyLock, Mutex};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use zhuye_remote_ipc::{PtyEventDto, RemoteHost, SidecarPushEvent};

use super::askpass::AskpassGuard;
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{
    effective_path, format_ssh_path_option, resolve_ssh_tool, sh_quote, validate_ssh_target,
    validate_ssh_user,
};
use crate::runtime_state::{SidecarState, base64_encode};

struct SshTerminal {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _askpass: Option<AskpassGuard>,
}

static SSH_TERMINALS: LazyLock<Mutex<HashMap<String, SshTerminal>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 组装远程 SSH 交互终端 PTY 的 CLI 参数列表。
pub fn build_remote_pty_argv(
    host: &RemoteHost,
    use_password: bool,
    remote_cwd: &str,
    known_hosts_file: Option<&str>,
) -> Result<Vec<String>, String> {
    validate_ssh_target(&host.host)?;
    if let Some(ref user) = host.user {
        validate_ssh_user(user)?;
    }
    let bin = resolve_ssh_tool("ssh", host.ssh_bin.as_deref());
    let mut argv = vec![bin, "-tt".to_string()];
    if use_password {
        argv.extend([
            "-o".into(),
            "NumberOfPasswordPrompts=1".into(),
            "-o".into(),
            "PreferredAuthentications=publickey,keyboard-interactive,password".into(),
        ]);
    }
    argv.extend(["-o".into(), "ConnectTimeout=10".into()]);
    if let Some(kh) = known_hosts_file {
        argv.extend([
            "-o".into(),
            "StrictHostKeyChecking=yes".into(),
            "-o".into(),
            format_ssh_path_option("UserKnownHostsFile", kh),
        ]);
    }
    if host.port != 22 {
        argv.push("-p".into());
        argv.push(host.port.to_string());
    }
    let target = match &host.user {
        Some(user) => format!("{user}@{}", host.host),
        None => host.host.clone(),
    };
    argv.push(target);
    let cwd = remote_cwd.trim_matches(['\r', '\n', '\0']);
    if !cwd.trim().is_empty() {
        let quoted_cwd = sh_quote(cwd);
        let script = format!(
            "cd -- {quoted_cwd} 2>/dev/null || printf 'warning: cannot enter %s\\n' {quoted_cwd} >&2; exec \"${{SHELL:-/bin/sh}}\" -l"
        );
        argv.push("--".into());
        argv.push("sh".into());
        argv.push("-lc".into());
        argv.push(sh_quote(&script));
    }
    Ok(argv)
}

/// 构造远程 SSH 交互终端 PTY 的 `CommandBuilder` 与密码守护。
pub fn build_remote_pty_command(
    host: &RemoteHost,
    password: Option<&str>,
    remote_cwd: &str,
    known_hosts_file: Option<&str>,
) -> Result<(CommandBuilder, Option<AskpassGuard>), String> {
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let argv = build_remote_pty_argv(host, clean_pw.is_some(), remote_cwd, known_hosts_file)?;
    let mut cmd = CommandBuilder::new(&argv[0]);
    for arg in &argv[1..] {
        cmd.arg(arg);
    }
    let guard = if let Some(pw) = clean_pw {
        let g = AskpassGuard::new(pw)?;
        for (k, v) in g.env_pairs() {
            cmd.env(k, v);
        }
        Some(g)
    } else {
        None
    };
    Ok((cmd, guard))
}

/// 启动 SSH 远程交互式终端。
pub async fn start_ssh_pty(
    state: &SidecarState,
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let kh = ensure_host_trusted_for_cli(host).await?;
    let (mut cmd, guard) = build_remote_pty_command(host, password, cwd, kh.as_deref())?;
    {
        let map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
        if map.contains_key(&id) {
            return Err("terminal id already exists".to_string());
        }
    }
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| e.to_string())?;
    cmd.env("TERM", "xterm-256color");
    if let Some(path) = effective_path() {
        cmd.env("PATH", path);
    }
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    SSH_TERMINALS.lock().map_err(|e| e.to_string())?.insert(
        id.clone(),
        SshTerminal {
            master: pair.master,
            writer,
            child,
            _askpass: guard,
        },
    );
    let state_c = state.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    state_c.push_event(SidecarPushEvent::PtyEvent(PtyEventDto::Output {
                        id: id.clone(),
                        data_b64: base64_encode(&buf[..n]),
                    }));
                }
            }
        }
        state_c.push_event(SidecarPushEvent::PtyEvent(PtyEventDto::Exit {
            id,
            code: None,
        }));
    });
    Ok(())
}

pub fn try_write(id: &str, data: &[u8]) -> Result<bool, String> {
    let mut map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
    let Some(term) = map.get_mut(id) else {
        return Ok(false);
    };
    term.writer.write_all(data).map_err(|e| e.to_string())?;
    term.writer.flush().map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn try_resize(id: &str, cols: u16, rows: u16) -> Result<bool, String> {
    let map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
    let Some(term) = map.get(id) else {
        return Ok(false);
    };
    term.master
        .resize(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn try_close(id: &str) -> Result<bool, String> {
    let term = {
        let mut map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
        map.remove(id)
    };
    let Some(mut t) = term else {
        return Ok(false);
    };
    let _ = t.child.kill();
    Ok(true)
}
