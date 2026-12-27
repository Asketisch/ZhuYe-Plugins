//! 远端 zhuye CLI 一键安装与版本对齐引导（bootstrap）。

use std::time::Duration;

use tokio::io::AsyncWriteExt;
use zhuye_remote_ipc::{
    BootstrapStrategy, DownloadAccelSnapshot, RemoteConnectStage, RemoteHost, SidecarPushEvent,
};

use super::bootstrap_relay::install_via_desktop_relay;
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{SshCommandOpts, prepare_ssh_command_with_opts, spawn_error_message};
use crate::runtime_state::SidecarState;

const RELEASE_BASE: &str = "https://github.com/Asketisch/ZhuYe/releases/latest";

/// bootstrap 退出码 -> 可行动错误文案。
pub fn exit_message(code: Option<i32>, stderr: &str) -> String {
    match code {
        Some(4) => "远端 OS 不支持:zhuye 远端运行时支持 Linux / macOS / Windows".to_string(),
        Some(5) => {
            "远端架构暂无上游产物:上游 Release 仅提供 x86_64 / aarch64 构建".to_string()
        }
        Some(6) => "无法解析或下载上游对应版本:远端需 curl/wget 且能访问 gh-proxy.com 或 GitHub Releases(或手动安装后重试)".to_string(),
        Some(7) => "远端缺少 curl / wget,无法下载安装包;请先在远端安装 curl 后重试".to_string(),
        Some(code) => format!(
            "远端安装失败(退出码 {code}):{};可手动执行:curl -fsSL https://gh-proxy.com/{RELEASE_BASE}/download/latest 或直连 {RELEASE_BASE}/download/latest 后安装 zhuye",
            stderr.lines().last().unwrap_or("")
        ),
        None => format!(
            "远端安装进程异常终止:{}",
            stderr.lines().last().unwrap_or("")
        ),
    }
}

fn is_auth_or_hostkey_failure(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("host_key_untrusted")
        || lower.contains("安全告警")
}

fn sanitize_proxy_prefix(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if !(s.starts_with("https://") || s.starts_with("http://")) {
        return None;
    }
    if s.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '\'' | '"' | '$' | ';' | '`' | '\\' | '|' | '&' | '<' | '>' | '(' | ')'
            )
    }) {
        return None;
    }
    let clean = s.trim_end_matches('/');
    Some(format!("{clean}/"))
}

fn build_shell_prefix_lists(opts: &DownloadAccelSnapshot) -> (String, String) {
    let custom = sanitize_proxy_prefix(opts.custom_mirror.as_deref());
    let mut meta = Vec::<String>::new();
    let mut asset = Vec::<String>::new();
    let push_unique = |list: &mut Vec<String>, item: &str| {
        if !list.iter().any(|x| x == item) {
            list.push(item.to_string());
        }
    };

    match opts.mode.as_str() {
        "github_direct" => {
            push_unique(&mut meta, "__DIRECT__");
            push_unique(&mut asset, "__DIRECT__");
            if let Some(c) = custom.as_deref() {
                push_unique(&mut meta, c);
                push_unique(&mut asset, c);
            }
            push_unique(&mut meta, "https://gh-proxy.com/");
            push_unique(&mut meta, "https://gh-proxy.org/");
            push_unique(&mut asset, "https://gh-proxy.com/");
            push_unique(&mut asset, "https://gh-proxy.org/");
            push_unique(&mut asset, "https://ghfast.top/");
        }
        "custom" => {
            if let Some(c) = custom.as_deref() {
                push_unique(&mut meta, c);
                push_unique(&mut asset, c);
            }
            if meta.is_empty() {
                push_unique(&mut meta, "__DIRECT__");
                push_unique(&mut asset, "__DIRECT__");
            }
        }
        _ => {
            if let Some(c) = custom.as_deref() {
                push_unique(&mut meta, c);
                push_unique(&mut asset, c);
            }
            push_unique(&mut meta, "https://gh-proxy.com/");
            push_unique(&mut meta, "https://gh-proxy.org/");
            push_unique(&mut meta, "__DIRECT__");
            push_unique(&mut asset, "https://gh-proxy.com/");
            push_unique(&mut asset, "https://gh-proxy.org/");
            push_unique(&mut asset, "__DIRECT__");
            push_unique(&mut asset, "https://ghfast.top/");
        }
    }

    let fmt = |items: Vec<String>| -> String {
        items
            .into_iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(" ")
    };
    (fmt(meta), fmt(asset))
}

/// 生成锁定 submodule 版本且优先通过 `gh-proxy` 加速的 POSIX 安装脚本。
pub fn script_with_accel(opts: &DownloadAccelSnapshot, submodule_ver: &str) -> String {
    let clean_ver = submodule_ver.trim().trim_start_matches(['v', 'V']);
    // 修复原因/依据：对版本号执行严格字符白名单校验，防止拼入远端 POSIX shell 脚本时发生注入。
    let valid_ver = !clean_ver.is_empty()
        && clean_ver
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    let sub_tag = if valid_ver {
        format!("v{clean_ver}")
    } else {
        "v0.1.27".to_string()
    };
    let (meta_prefixes, asset_prefixes) = build_shell_prefix_lists(opts);
    let template = r#"set -eu
OS=$(uname -s)
ARCH=$(uname -m)
case "$ARCH" in
  x86_64|amd64) ARCH=x86_64; DMG_ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64; DMG_ARCH=arm64 ;;
  *) echo "zhuye-bootstrap: unsupported arch: $ARCH" >&2; exit 5 ;;
esac
case "$OS" in
  Linux) TRIPLE="$ARCH-unknown-linux-gnu" ;;
  Darwin) TRIPLE="$ARCH-apple-darwin" ;;
  *) echo "zhuye-bootstrap: unsupported os: $OS" >&2; exit 4 ;;
esac
PIN_TAG="__SUBMODULE_TAG__"
BASE="https://github.com/Asketisch/ZhuYe/releases/latest"
PIN_SUMS="https://github.com/Asketisch/ZhuYe/releases/download/$PIN_TAG/SHA256SUMS.txt"
SUMS="https://github.com/Asketisch/ZhuYe/releases/latest/download/SHA256SUMS.txt"
ATOM="https://github.com/Asketisch/ZhuYe/releases.atom"
API="https://api.github.com/repos/Asketisch/ZhuYe/releases/latest"
if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
  echo "zhuye-bootstrap: need curl or wget on the remote host" >&2
  exit 7
fi
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
  echo "zhuye-bootstrap: need sha256sum or shasum to verify download integrity" >&2
  exit 6
fi
fetch_stdout() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --connect-timeout 6 --max-time 15 "$1" 2>/dev/null || true
  else
    wget -qO- --timeout=15 --tries=2 "$1" 2>/dev/null || true
  fi
}
sha256_check_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print tolower($1)}'
  else
    return 1
  fi
}
is_html_file() {
  head -c 64 "$1" 2>/dev/null | tr '[:upper:]' '[:lower:]' | grep -qE '^[[:space:]]*(<!doctype|<html)'
}
match_asset_from_sums() {
  if [ "$OS" = "Linux" ]; then
    printf '%s\n' "$1" | awk -v suf="-${TRIPLE}.tar.gz" '
      length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/ {
        f=$2; sub(/^\*/, "", f)
        if (index(f, "zhuye-") == 1 && index(f, "zhuye-plugin-") == 0 && index(f, "/") == 0 && length(f) > length(suf) && substr(f, length(f)-length(suf)+1) == suf) {
          print tolower($1), f; exit
        }
      }'
  else
    printf '%s\n' "$1" | awk -v s1="-${TRIPLE}.tar.gz" -v s2="-${DMG_ARCH}-apple-darwin.dmg" '
      length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/ {
        f=$2; sub(/^\*/, "", f)
        if (index(f, "zhuye-") == 1 && index(f, "zhuye-plugin-") == 0 && index(f, "/") == 0) {
          if (length(f) > length(s1) && substr(f, length(f)-length(s1)+1) == s1) { print tolower($1), f; exit }
          if (length(f) > length(s2) && substr(f, length(f)-length(s2)+1) == s2) { print tolower($1), f; exit }
        }
      }'
  fi
}
ASSET=""
EXPECTED_SHA=""
DL_URL=""
for P in __ASSET_PREFIXES__; do
  PREFIX=""
  [ "$P" != "__DIRECT__" ] && PREFIX="$P"
  BODY=$(fetch_stdout "${PREFIX}${PIN_SUMS}")
  if [ -n "$BODY" ]; then
    LINE=$(match_asset_from_sums "$BODY")
    if [ -n "$LINE" ]; then
      EXPECTED_SHA=${LINE%% *}
      ASSET=${LINE#* }
      DL_URL="https://github.com/Asketisch/ZhuYe/releases/download/$PIN_TAG/$ASSET"
      break
    fi
  fi
  BODY=$(fetch_stdout "${PREFIX}${SUMS}")
  if [ -n "$BODY" ]; then
    LINE=$(match_asset_from_sums "$BODY")
    if [ -n "$LINE" ]; then
      EXPECTED_SHA=${LINE%% *}
      ASSET=${LINE#* }
      DL_URL="https://github.com/Asketisch/ZhuYe/releases/latest/download/$ASSET"
      break
    fi
  fi
done
TAG=""
if [ -z "$ASSET" ]; then
  for P in __META_PREFIXES__; do
    PREFIX=""
    [ "$P" != "__DIRECT__" ] && PREFIX="$P"
    BODY=$(fetch_stdout "${PREFIX}${ATOM}")
    TAG=$(printf '%s\n' "$BODY" | sed -n 's|.*/releases/tag/\(v[^"<]*\).*|\1|p' | head -n 1)
    [ -n "$TAG" ] && break
  done
  if [ -z "$TAG" ] && command -v curl >/dev/null 2>&1; then
    for P in __META_PREFIXES__; do
      PREFIX=""
      [ "$P" != "__DIRECT__" ] && PREFIX="$P"
      TAG_URL=$(curl -fsSLI --connect-timeout 6 --max-time 12 -o /dev/null -w '%{url_effective}' "${PREFIX}${BASE}" 2>/dev/null || true)
      case "$TAG_URL" in
        */tag/*)
          TAG=${TAG_URL##*/tag/}
          TAG=${TAG%%\?*}
          ;;
      esac
      [ -n "$TAG" ] && break
    done
  fi
  if [ -z "$TAG" ]; then
    for P in __META_PREFIXES__; do
      PREFIX=""
      [ "$P" != "__DIRECT__" ] && PREFIX="$P"
      BODY=$(fetch_stdout "${PREFIX}${API}")
      TAG=$(printf '%s\n' "$BODY" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
      [ -n "$TAG" ] && break
    done
  fi
  if [ -z "$TAG" ]; then
    echo "zhuye-bootstrap: cannot resolve latest tag (need curl + GitHub/gh-proxy.com access)" >&2
    exit 6
  fi
  VER=${TAG#v}
  if [ "$OS" = "Linux" ]; then
    ASSET="zhuye-$VER-$TRIPLE.tar.gz"
  else
    ASSET="zhuye-$VER-$DMG_ARCH-apple-darwin.dmg"
  fi
  DL_URL="https://github.com/Asketisch/ZhuYe/releases/download/$TAG/$ASSET"
fi
if [ -z "$EXPECTED_SHA" ]; then
  echo "zhuye-bootstrap: missing SHA256SUMS.txt digest for $ASSET, refusing unverified install" >&2
  exit 6
fi
TMP=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-bootstrap.XXXXXX")
cleanup() {
  if [ -d "$TMP/mnt" ]; then hdiutil detach "$TMP/mnt" -force -quiet >/dev/null 2>&1 || true; fi
  rm -rf "$TMP"
}
trap cleanup EXIT
PKG="$TMP/pkg"
OK=0
for P in __ASSET_PREFIXES__; do
  PREFIX=""
  [ "$P" != "__DIRECT__" ] && PREFIX="$P"
  URL="${PREFIX}${DL_URL}"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --connect-timeout 10 --speed-limit 16384 --speed-time 15 --max-time 240 "$URL" -o "$PKG" || true
  else
    wget -q --timeout=15 --tries=2 "$URL" -O "$PKG" || true
  fi
  if [ -s "$PKG" ] && ! is_html_file "$PKG"; then
    GOT_SHA=$(sha256_check_file "$PKG" || true)
    if [ -z "$GOT_SHA" ] || [ "$GOT_SHA" != "$EXPECTED_SHA" ]; then
      rm -f "$PKG"
      continue
    fi
    case "$ASSET" in
      *.tar.gz)
        if tar -tzf "$PKG" >/dev/null 2>&1; then OK=1; break; fi
        ;;
      *.dmg)
        if hdiutil verify "$PKG" >/dev/null 2>&1; then OK=1; break; fi
        ;;
    esac
  fi
  rm -f "$PKG"
done
if [ "$OK" -ne 1 ] || [ ! -s "$PKG" ]; then
  echo "zhuye-bootstrap: failed to download $ASSET from all mirrors" >&2
  exit 6
fi
mkdir -p "$HOME/.local/bin"
case "$ASSET" in
  *.dmg)
    mkdir -p "$TMP/mnt"
    hdiutil attach -nobrowse -readonly -mountpoint "$TMP/mnt" "$PKG" >/dev/null
    SRC_BIN="$TMP/mnt/zhuye"
    [ -f "$SRC_BIN" ] || SRC_BIN=$(find "$TMP/mnt" -maxdepth 2 -type f -name zhuye | head -n 1)
    [ -n "$SRC_BIN" ] || { echo "zhuye-bootstrap: binary missing inside dmg" >&2; exit 1; }
    install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
    ;;
  *)
    tar xzf "$PKG" -C "$TMP"
    STEM=${ASSET%.tar.gz}
    SRC_BIN="$TMP/$STEM/zhuye"
    [ -f "$SRC_BIN" ] || SRC_BIN=$(find "$TMP" -maxdepth 3 -type f -name zhuye | head -n 1)
    [ -n "$SRC_BIN" ] || { echo "zhuye-bootstrap: binary missing inside archive" >&2; exit 1; }
    install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
    ;;
esac
"$HOME/.local/bin/zhuye" --version
"#;
    template
        .replace("__SUBMODULE_TAG__", &sub_tag)
        .replace("__META_PREFIXES__", &meta_prefixes)
        .replace("__ASSET_PREFIXES__", &asset_prefixes)
}

async fn run_remote_bootstrap_script(
    state: &SidecarState,
    host: &RemoteHost,
    password: Option<&str>,
) -> Result<String, (Option<i32>, String)> {
    let kh = ensure_host_trusted_for_cli(host)
        .await
        .map_err(|e| (None, e))?;
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut command, bin, askpass_guard) =
        prepare_ssh_command_with_opts(host, "exec sh", password, opts).map_err(|e| (None, e))?;
    let payload = script_with_accel(&state.download_accel(), &state.submodule_version());
    let mut child = command
        .spawn()
        .map_err(|e| (None, spawn_error_message(&bin, e)))?;
    // 修复原因/依据：并发写入安装脚本与有界排空 stdout/stderr，避免大脚本/大输出引发管道死锁与无界缓冲。
    let (write_err, status, stdout, stderr_bytes) =
        super::workspace_proxy::run_child_with_stdin_bounded(
            &mut child,
            Duration::from_secs(300),
            256 * 1024,
            256 * 1024,
            "远端安装脚本执行超时",
            |mut stdin| async move {
                stdin
                    .write_all(payload.as_bytes())
                    .await
                    .map_err(|e| format!("写入安装脚本失败: {e}"))?;
                let _ = stdin.shutdown().await;
                Ok(())
            },
        )
        .await
        .map_err(|e| (Some(6), e))?;
    drop(askpass_guard);
    let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
    if !status.success() {
        let code = status.code();
        if let Some(we) = write_err
            && stderr.trim().is_empty()
        {
            return Err((code, we));
        }
        return Err((code, exit_message(code, &stderr)));
    }
    if let Some(we) = write_err {
        return Err((None, we));
    }
    let version = String::from_utf8_lossy(&stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("installed")
        .trim()
        .to_string();
    Ok(version)
}

fn push_stage(state: &SidecarState, op_id: Option<&str>, stage: RemoteConnectStage) {
    if let Some(id) = op_id {
        state.push_event(SidecarPushEvent::ConnectProgress {
            op_id: id.to_string(),
            stage,
        });
    }
}

/// 远端一键安装 zhuye CLI（支持实时进度推送与自动切换宿主 `gh-proxy` 中继）。
pub async fn run_with_progress(
    state: &SidecarState,
    host: &RemoteHost,
    password: Option<&str>,
    op_id: Option<&str>,
) -> Result<String, String> {
    if host.bootstrap_strategy == BootstrapStrategy::DesktopRelayFirst {
        push_stage(
            state,
            op_id,
            RemoteConnectStage::InstallingCli { relay: true },
        );
        return install_via_desktop_relay(state, host, password).await;
    }
    push_stage(
        state,
        op_id,
        RemoteConnectStage::InstallingCli { relay: false },
    );
    match run_remote_bootstrap_script(state, host, password).await {
        Ok(ver) => Ok(ver),
        Err((_, remote_err)) => {
            if host.bootstrap_strategy == BootstrapStrategy::RemoteOnly
                || is_auth_or_hostkey_failure(&remote_err)
            {
                return Err(remote_err);
            }
            tracing::warn!(
                target: "zhuye_remote",
                host = %host.name,
                %remote_err,
                "远端直连镜像安装失败，切换为宿主经 gh-proxy 下载中继"
            );
            push_stage(
                state,
                op_id,
                RemoteConnectStage::InstallingCli { relay: true },
            );
            install_via_desktop_relay(state, host, password)
                .await
                .map_err(|relay_err| format!("{remote_err}；桌面端中继亦失败: {relay_err}"))
        }
    }
}

/// 远端已有旧版本时触发自动升级并广播 `UpgradingCli` 阶段。
pub async fn run_upgrade_with_progress(
    state: &SidecarState,
    host: &RemoteHost,
    password: Option<&str>,
    from_version: &str,
    to_version: &str,
    op_id: Option<&str>,
) -> Result<String, String> {
    push_stage(
        state,
        op_id,
        RemoteConnectStage::UpgradingCli {
            from_version: from_version.to_string(),
            to_version: to_version.to_string(),
            relay: host.bootstrap_strategy == BootstrapStrategy::DesktopRelayFirst,
        },
    );
    run_with_progress(state, host, password, op_id).await
}
