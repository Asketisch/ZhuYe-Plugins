//! SSH 交互伪终端（PTY）池实现（经 `SidecarPushEvent::PtyEvent` 转发输入输出）。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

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
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _askpass: Option<AskpassGuard>,
}

enum SshTerminalSlot {
    Starting { generation: u64 },
    Active { generation: u64, term: SshTerminal },
}

impl SshTerminalSlot {
    fn generation(&self) -> u64 {
        match self {
            Self::Starting { generation } | Self::Active { generation, .. } => *generation,
        }
    }
}

struct ReservationGuard {
    id: String,
    generation: u64,
    active: bool,
}

impl Drop for ReservationGuard {
    fn drop(&mut self) {
        if self.active
            && let Ok(mut map) = SSH_TERMINALS.lock()
            && map
                .get(&self.id)
                .is_some_and(|s| s.generation() == self.generation)
        {
            map.remove(&self.id);
        }
    }
}

static NEXT_SSH_PTY_GEN: AtomicU64 = AtomicU64::new(1);
static SSH_TERMINALS: LazyLock<Mutex<HashMap<String, SshTerminalSlot>>> =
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
    // 修复原因/依据：先原子占位再 openpty/spawn，消除 contains_key -> insert 之间的 TOCTOU 竞态。
    let generation = NEXT_SSH_PTY_GEN.fetch_add(1, Ordering::Relaxed);
    {
        let mut map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
        if map.contains_key(&id) {
            return Err("terminal id already exists".to_string());
        }
        map.insert(id.clone(), SshTerminalSlot::Starting { generation });
    }
    let mut reservation = ReservationGuard {
        id: id.clone(),
        generation,
        active: true,
    };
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
    let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    // 修复原因/依据：spawn_command 成功后任一步失败都必须 kill+wait 回收子进程，防止残留孤儿 ssh 进程。
    let mut reader = match pair.master.try_clone_reader() {
        Ok(r) => r,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.to_string());
        }
    };
    let writer = match pair.master.take_writer() {
        Ok(w) => Arc::new(Mutex::new(w)),
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.to_string());
        }
    };
    {
        let mut map = match SSH_TERMINALS.lock() {
            Ok(m) => m,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        };
        if map.get(&id).is_some_and(|s| s.generation() == generation) {
            map.insert(
                id.clone(),
                SshTerminalSlot::Active {
                    generation,
                    term: SshTerminal {
                        master: pair.master,
                        writer,
                        child,
                        _askpass: guard,
                    },
                },
            );
            reservation.active = false;
        } else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("terminal closed while starting".to_string());
        }
    }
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
        // 仅当条目仍属于当前代际时才移除，避免误删已复用的同名终端会话。
        if let Ok(mut map) = SSH_TERMINALS.lock()
            && map.get(&id).is_some_and(|s| s.generation() == generation)
        {
            map.remove(&id);
        }
        state_c.push_event(SidecarPushEvent::PtyEvent(PtyEventDto::Exit {
            id,
            code: None,
        }));
    });
    Ok(())
}

pub fn try_write(id: &str, data: &[u8]) -> Result<bool, String> {
    // 修复原因/依据：短锁克隆 writer 句柄后立即释放全局表锁，避免阻塞写入冻结其他终端操作。
    let writer = {
        let map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
        let Some(SshTerminalSlot::Active { term, .. }) = map.get(id) else {
            return Ok(false);
        };
        Arc::clone(&term.writer)
    };
    let mut w = writer.lock().map_err(|e| e.to_string())?;
    w.write_all(data).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn try_resize(id: &str, cols: u16, rows: u16) -> Result<bool, String> {
    let map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
    let Some(SshTerminalSlot::Active { term, .. }) = map.get(id) else {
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
    let slot = {
        let mut map = SSH_TERMINALS.lock().map_err(|e| e.to_string())?;
        map.remove(id)
    };
    match slot {
        Some(SshTerminalSlot::Active { mut term, .. }) => {
            let _ = term.child.kill();
            let _ = term.child.wait();
            Ok(true)
        }
        Some(SshTerminalSlot::Starting { .. }) => Ok(true),
        None => Ok(false),
    }
}
