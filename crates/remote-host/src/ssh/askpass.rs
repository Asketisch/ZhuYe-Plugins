//! SSH 密码认证临时 `SSH_ASKPASS` 守护与多行握手辅助（Sidecar 自包含自回调实现）。
//!
//! Windows 下直接将 `SSH_ASKPASS` 指向当前 `zhuye-remote-host.exe` 并注入 `ZHUYE_ASKPASS_SELF=1`，
//! 无需独立随包分发的 `zhuye-ssh-askpass.exe` 辅助二进制。

use std::path::PathBuf;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout};
use zhuye_protocol::{Event, EventMsg};

const ASKPASS_SECRET_ENV: &str = "ZHUYE_SSH_ASKPASS_SECRET";

/// 临时 `SSH_ASKPASS` 守护（Unix 写入 `0700` 临时脚本；Windows 自指 `zhuye-remote-host.exe`）。
pub struct AskpassGuard {
    _dir: Option<tempfile::TempDir>,
    script_path: PathBuf,
    secret: String,
    use_self_fallback: bool,
}

#[cfg(windows)]
fn resolve_windows_askpass_exe() -> Result<(PathBuf, bool), String> {
    if let Some(env_bin) = std::env::var_os("ZHUYE_SSH_ASKPASS_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env_bin);
        if p.is_file() {
            return Ok((p, false));
        }
    }
    if let Ok(cur) = std::env::current_exe()
        && cur.is_file()
    {
        return Ok((cur, true));
    }
    Err("Windows 下无法解析自包含 ASKPASS 可执行文件路径".to_string())
}

impl AskpassGuard {
    /// 创建受权限保护的跨平台 `SSH_ASKPASS` 守护。
    pub fn new(password: &str) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let (script_path, use_self_fallback) = resolve_windows_askpass_exe()?;
            Ok(Self {
                _dir: None,
                script_path,
                secret: password.to_string(),
                use_self_fallback,
            })
        }
        #[cfg(not(windows))]
        {
            let dir = tempfile::Builder::new()
                .prefix("zhuye-askpass-")
                .tempdir()
                .map_err(|e| format!("创建临时 askpass 目录失败: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| format!("设置临时目录权限失败: {e}"))?;
            }
            let script_path = {
                #[cfg(unix)]
                use std::os::unix::fs::PermissionsExt;
                let p = dir.path().join("askpass.sh");
                std::fs::write(
                    &p,
                    format!("#!/bin/sh\nprintf '%s\\n' \"${ASKPASS_SECRET_ENV}\"\n"),
                )
                .map_err(|e| format!("写入 askpass 脚本失败: {e}"))?;
                #[cfg(unix)]
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| format!("设置 askpass 权限失败: {e}"))?;
                p
            };
            Ok(Self {
                _dir: Some(dir),
                script_path,
                secret: password.to_string(),
                use_self_fallback: false,
            })
        }
    }

    /// 导出 OpenSSH 非交互 `SSH_ASKPASS_REQUIRE=force` 环境变量键值对。
    pub(crate) fn env_pairs(&self) -> Vec<(&'static str, std::ffi::OsString)> {
        let mut pairs = vec![
            ("SSH_ASKPASS", self.script_path.as_os_str().to_os_string()),
            ("SSH_ASKPASS_REQUIRE", std::ffi::OsString::from("force")),
            ("DISPLAY", std::ffi::OsString::from("zhuye-ssh:0")),
            (ASKPASS_SECRET_ENV, std::ffi::OsString::from(&self.secret)),
        ];
        if self.use_self_fallback {
            pairs.push(("ZHUYE_ASKPASS_SELF", std::ffi::OsString::from("1")));
        }
        pairs
    }

    /// 注入 OpenSSH 非交互 `SSH_ASKPASS_REQUIRE=force` 环境变量到子进程。
    pub fn apply_to(&self, cmd: &mut tokio::process::Command) {
        for (k, v) in self.env_pairs() {
            cmd.env(k, v);
        }
    }
}

impl Drop for AskpassGuard {
    fn drop(&mut self) {
        self.secret.clear();
    }
}

async fn read_eof_stderr(stderr: &mut Option<ChildStderr>) -> String {
    let Some(mut err) = stderr.take() else {
        return String::new();
    };
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        err.read_to_end(&mut buf),
    )
    .await;
    String::from_utf8_lossy(&buf).trim().to_string()
}

/// 读取远端 `zhuye serve` 握手输出，兼容先发 `PluginsConfigured` / 空白行再发 `SessionConfigured`。
pub async fn read_handshake_session_id(
    reader: &mut BufReader<ChildStdout>,
    stderr: &mut Option<ChildStderr>,
    timeout: std::time::Duration,
) -> Result<(String, Vec<Event>), String> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut pre_events = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        let n = tokio::time::timeout_at(deadline, reader.read_line(&mut line))
            .await
            .map_err(|_| {
                "握手超时:远端 serve 未在时限内报告会话(检查密码/密钥、网络或 zhuye 是否已安装)"
                    .to_string()
            })?
            .map_err(|e| format!("读取握手失败: {e}"))?;
        if n == 0 {
            let err_msg = read_eof_stderr(stderr).await;
            return if err_msg.is_empty() {
                Err("远端 serve 提前退出(无握手输出)".to_string())
            } else {
                Err(format!("SSH/远端 serve 提前退出: {err_msg}"))
            };
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Event>(trimmed) else {
            tracing::debug!(target: "zhuye_remote", "忽略握手前非 Event 行: {trimmed:.120}");
            continue;
        };
        match &event.msg {
            EventMsg::SessionConfigured(configured) => {
                let sid = configured.session_id.to_string();
                pre_events.push(event);
                return Ok((sid, pre_events));
            }
            EventMsg::Error(e) => {
                return Err(format!("远端 serve 报错: {}", e.message));
            }
            _ => {
                pre_events.push(event);
            }
        }
    }
}
