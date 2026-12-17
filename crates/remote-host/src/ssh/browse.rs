//! SSH 远端主机目录与子目录浏览（含远端 `zhuye` 状态及平台版本检测）。

use std::time::Duration;

use zhuye_remote_ipc::{
    RemoteDirBrowseListing, RemoteDirEntry, is_cli_version_compatible, parse_cli_version_output,
};

use super::hosts;
use super::transport::{REMOTE_PATH_PRELUDE, sh_quote};
use super::workspace_proxy::run_remote_ws_cmd;
use crate::runtime_state::SidecarState;

fn normalize_posix_path(raw: &str) -> String {
    let trimmed = raw.trim_matches(['\r', '\n', '\0']);
    if trimmed == "/" {
        return "/".to_string();
    }
    let collapsed = if let Some(rest) = trimmed.strip_prefix("//") {
        format!("/{}", rest.trim_start_matches('/'))
    } else {
        trimmed.to_string()
    };
    let no_trail = collapsed.trim_end_matches('/');
    if no_trail.is_empty() && collapsed.starts_with('/') {
        "/".to_string()
    } else {
        no_trail.to_string()
    }
}

pub(crate) fn compute_parent_dir(cur: &str) -> Option<String> {
    if cur == "/" || cur.is_empty() {
        return None;
    }
    if let Some((parent, _)) = cur.rsplit_once('/') {
        if parent.is_empty() {
            Some("/".to_string())
        } else {
            Some(parent.to_string())
        }
    } else {
        None
    }
}

/// 解析 SSH 远端目录探测脚本 stdout。
pub fn parse_remote_browse_output(
    stdout: &str,
    submodule_version: &str,
) -> Result<RemoteDirBrowseListing, String> {
    let mut current_dir = String::new();
    let mut dirs = Vec::new();
    let mut zhuye_installed = None;
    let mut remote_platform = None;
    let mut zhuye_version = None;
    for line in stdout.lines() {
        let trimmed = line.trim_end_matches('\r');
        if let Some(pwd) = trimmed.strip_prefix("__ZHUYE_PWD__\t") {
            let norm = normalize_posix_path(pwd);
            if !norm.is_empty() {
                current_dir = norm;
            }
            continue;
        }
        if let Some(flag) = trimmed.strip_prefix("__ZHUYE_CLI__\t") {
            zhuye_installed = match flag.trim() {
                "1" => Some(true),
                "0" => Some(false),
                _ => zhuye_installed,
            };
            continue;
        }
        if let Some(ver_raw) = trimmed.strip_prefix("__ZHUYE_CLI_VER__\t") {
            zhuye_version = parse_cli_version_output(ver_raw);
            continue;
        }
        if let Some(sys_raw) = trimmed.strip_prefix("__ZHUYE_SYS__\t") {
            let mut parts = sys_raw.splitn(2, '\t');
            let os = parts.next().unwrap_or("").trim();
            let arch = parts.next().unwrap_or("").trim();
            if !os.is_empty() && os != "unknown" {
                let label = if !arch.is_empty() && arch != "unknown" {
                    format!("{os} {arch}")
                } else {
                    os.to_string()
                };
                remote_platform = Some(label);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("__ZHUYE_DIR__\t") {
            let mut parts = rest.splitn(2, '\t');
            let name = parts.next().unwrap_or("").trim_matches(['\r', '\n', '\0']);
            let full = parts.next().unwrap_or("").trim_matches(['\r', '\n', '\0']);
            if name.trim().is_empty() || matches!(name, "." | "..") || full.trim().is_empty() {
                continue;
            }
            dirs.push(RemoteDirEntry {
                name: name.to_string(),
                path: normalize_posix_path(full),
            });
        }
    }
    if current_dir.is_empty() {
        return Err("未能解析远端当前目录".to_string());
    }
    dirs.sort_by(|a, b| {
        let a_dot = a.name.starts_with('.');
        let b_dot = b.name.starts_with('.');
        a_dot
            .cmp(&b_dot)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    let parent_dir = compute_parent_dir(&current_dir);
    let clean_sub = submodule_version.trim().to_string();
    let needs_cli_upgrade = zhuye_installed == Some(true)
        && zhuye_version
            .as_deref()
            .is_some_and(|v| !is_cli_version_compatible(v, &clean_sub));
    Ok(RemoteDirBrowseListing {
        current_dir,
        parent_dir,
        dirs,
        zhuye_installed,
        remote_platform,
        zhuye_version,
        submodule_version: clean_sub,
        needs_cli_upgrade,
    })
}

/// 浏览已保存 SSH 主机上的任意目录与子目录列表（`path = None` / 空 / `"~"` 默认定位远端 `$HOME`）。
pub async fn browse_remote_dirs(
    state: &SidecarState,
    host_name: &str,
    path: Option<String>,
    password: Option<String>,
) -> Result<RemoteDirBrowseListing, String> {
    let req = path.as_deref().map(str::trim).unwrap_or("");
    if req.chars().any(|c| matches!(c, '\0' | '\n' | '\r')) {
        return Err("目录路径包含非法控制字符".into());
    }
    let entry = hosts::find_host(state, host_name)?;
    let pw = hosts::resolve_password(state, &entry, password).await;
    let script = format!(
        "req={}\n\
         if [ -z \"$req\" ] || [ \"$req\" = \"~\" ]; then\n\
           target=\"$HOME\"\n\
         else\n\
           case \"$req\" in\n\
             \"~/\"*) target=\"$HOME/${{req#\\~/}}\" ;;\n\
             *) target=\"$req\" ;;\n\
           esac\n\
         fi\n\
         cur=$(cd -P -- \"$target\" 2>/dev/null && pwd -P) || {{ echo \"无法进入远端目录: $target\" >&2; exit 42; }}\n\
         printf '__ZHUYE_PWD__\\t%s\\n' \"$cur\"\n\
         prefix=\"$cur\"; [ \"$cur\" = \"/\" ] && prefix=\"\"\n\
         for d in \"$prefix\"/* \"$prefix\"/.[!.]* \"$prefix\"/..?*; do\n\
           [ -d \"$d\" ] || continue\n\
           name=$(basename -- \"$d\")\n\
           printf '__ZHUYE_DIR__\\t%s\\t%s\\n' \"$name\" \"$d\"\n\
         done | head -n 300\n\
         {REMOTE_PATH_PRELUDE}\n\
         if command -v zhuye >/dev/null 2>&1; then printf '__ZHUYE_CLI__\\t1\\n'; v=$(zhuye --version 2>/dev/null | head -n 1 || true); [ -n \"$v\" ] && printf '__ZHUYE_CLI_VER__\\t%s\\n' \"$v\"; else printf '__ZHUYE_CLI__\\t0\\n'; fi\n\
         printf '__ZHUYE_SYS__\\t%s\\t%s\\n' \"$(uname -s 2>/dev/null || echo unknown)\" \"$(uname -m 2>/dev/null || echo unknown)\"\n",
        sh_quote(req),
    );
    let out = run_remote_ws_cmd(
        &entry,
        pw.as_deref(),
        &script,
        None,
        Duration::from_secs(15),
    )
    .await?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("浏览远端目录失败（退出码 {:?}）", out.code)
        } else {
            stderr
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_remote_browse_output(&stdout, &state.submodule_version())
}
