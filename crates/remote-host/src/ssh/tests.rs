//! `remote-host::ssh` 单元测试（覆盖参数转义、目录解析、history/known_hosts 与 askpass 守护）。

#[cfg(not(windows))]
use super::askpass::AskpassGuard;
use super::bootstrap::script_with_accel;
use super::bootstrap_relay::parse_remote_platform;
use super::bootstrap_win::{build_windows_probe_command, build_windows_zip_install_command};
use super::browse::parse_remote_browse_output;
use super::known_hosts::{known_hosts_entry, trust_host_key_lines_at};
use super::pty::build_remote_pty_argv;
use super::sessions::parse_remote_history_lines;
use super::transport::{sh_quote, validate_ssh_target, validate_ssh_user};
use crate::runtime_state::base64_decode;
use zhuye_remote_ipc::{DownloadAccelSnapshot, RemoteHost};

#[test]
fn ssh_validation_and_quoting_prevent_injection() {
    assert!(validate_ssh_target("-oProxyCommand=bad").is_err());
    assert!(validate_ssh_target("host with space").is_err());
    assert_eq!(
        validate_ssh_target("100.107.6.115").unwrap(),
        "100.107.6.115"
    );
    assert!(validate_ssh_user("u@host").is_err());
    assert_eq!(sh_quote("a'b"), "'a'\\''b'");
}

#[test]
fn browse_output_parses_directories_spaces_and_upgrade_flag() {
    let sample = "__ZHUYE_PWD__\t/Users/dev/My Workspace\n\
                  __ZHUYE_DIR__\tsub proj\t/Users/dev/My Workspace/sub proj\n\
                  __ZHUYE_DIR__\t.git\t/Users/dev/My Workspace/.git\n\
                  __ZHUYE_CLI__\t1\n\
                  __ZHUYE_CLI_VER__\tzhuye 0.1.25\n\
                  __ZHUYE_SYS__\tDarwin\tarm64\n";
    let parsed = parse_remote_browse_output(sample, "0.1.27").expect("parse browse");
    assert_eq!(parsed.current_dir, "/Users/dev/My Workspace");
    assert_eq!(parsed.parent_dir.as_deref(), Some("/Users/dev"));
    assert_eq!(parsed.dirs[0].name, "sub proj");
    assert_eq!(parsed.dirs[0].path, "/Users/dev/My Workspace/sub proj");
    assert_eq!(parsed.dirs[1].name, ".git");
    assert_eq!(parsed.zhuye_installed, Some(true));
    assert_eq!(parsed.zhuye_version.as_deref(), Some("0.1.25"));
    assert!(parsed.needs_cli_upgrade);
}

#[test]
fn known_hosts_trust_writes_normalized_entry() {
    let dir = tempfile::tempdir().unwrap();
    let kh = dir.path().join("known_hosts");
    let host = RemoteHost {
        host: "100.107.6.115".into(),
        port: 2222,
        ..Default::default()
    };
    assert_eq!(
        known_hosts_entry(&host.host, host.port),
        "[100.107.6.115]:2222"
    );
    trust_host_key_lines_at(
        &kh,
        &host,
        &["100.107.6.115 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAItestBlob".to_string()],
    )
    .expect("write known_hosts");
    let raw = std::fs::read_to_string(&kh).unwrap();
    assert!(raw.contains("[100.107.6.115]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAItestBlob"));
}

#[test]
fn bootstrap_script_prefers_gh_proxy_and_submodule_tag() {
    let accel = DownloadAccelSnapshot::default();
    let script = script_with_accel(&accel, "0.1.27");
    assert!(script.contains("PIN_TAG=\"v0.1.27\""));
    assert!(script.contains("https://gh-proxy.com/"));
    assert!(script.contains("[ -z \"$EXPECTED_SHA\" ]"));
    assert!(script.contains("exit 6"));
    assert!(script.contains("command -v sha256sum"));
    assert!(script.contains("command -v shasum"));
}

#[test]
fn remote_platform_and_history_parsing() {
    let plat = parse_remote_platform("Linux\naarch64\n").expect("linux arm64");
    assert_eq!(plat.triple, "aarch64-unknown-linux-gnu");

    let hist = "__ZHUYE_HIST__\t11111111-1111-1111-1111-111111111111\t3\tMy Title\t{\"type\":\"session_meta\",\"session_id\":\"11111111-1111-1111-1111-111111111111\",\"model\":\"gpt-5\",\"started_at\":\"2026-01-01T00:00:00Z\",\"workspace\":\"/tmp/w\",\"parent_session_id\":null}\t";
    let items = parse_remote_history_lines("box", hist);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title.as_deref(), Some("My Title"));
    assert_eq!(items[0].message_count, 2);
}

#[test]
fn remote_pty_argv_builds_non_interactive_options() {
    let host = RemoteHost {
        host: "example.com".into(),
        port: 2200,
        user: Some("alice".into()),
        ..Default::default()
    };
    let argv = build_remote_pty_argv(&host, true, "/srv/app", Some("/tmp/kh")).unwrap();
    assert!(argv.contains(&"-tt".to_string()));
    assert!(argv.contains(&"2200".to_string()));
    assert!(argv.contains(&"alice@example.com".to_string()));
    assert!(argv.iter().any(|a| a.contains("StrictHostKeyChecking=yes")));
}

#[cfg(not(windows))]
#[tokio::test]
async fn askpass_guard_executes_and_cleans_up() {
    let tricky = "p@&|<>\"^%!$ 'quoted'";
    let guard = AskpassGuard::new(tricky).expect("askpass guard");
    let pairs = guard.env_pairs();
    let script_path = std::path::PathBuf::from(&pairs[0].1);
    let mut cmd = tokio::process::Command::new(&script_path);
    guard.apply_to(&mut cmd);
    let out = cmd.output().await.expect("run askpass");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']),
        tricky
    );
    drop(guard);
    assert!(!script_path.exists());
}

#[test]
fn windows_powershell_commands_avoid_shell_expansion() {
    let prefix = "powershell -NoProfile -NonInteractive -EncodedCommand ";
    let decode_utf16_b64 = |cmd: &str| -> String {
        let encoded = cmd
            .strip_prefix(prefix)
            .expect("Windows SSH 命令必须使用 -EncodedCommand");
        assert!(
            cmd.len() < 8000,
            "命令长度需低于 cmd.exe 限制: {}",
            cmd.len()
        );
        assert!(
            !encoded.is_empty()
                && encoded
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')),
            "EncodedCommand 仅允许 Base64 字符，避免 Git Bash/cmd.exe 展开: {encoded}"
        );
        let raw = base64_decode(encoded).expect("合法 Base64");
        assert!(raw.len().is_multiple_of(2), "UTF-16LE 字节数必须为偶数");
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16(&units).expect("合法 UTF-16LE PowerShell 脚本")
    };

    let probe = decode_utf16_b64(&build_windows_probe_command());
    assert!(probe.contains("$env:OS"));
    assert!(probe.contains("OSArchitecture"));

    let install = decode_utf16_b64(&build_windows_zip_install_command());
    assert!(install.contains("$ProgressPreference='SilentlyContinue'"));
    assert!(install.contains("Expand-Archive"));
    assert!(install.contains("FromBase64String"));
    assert!(install.contains("zhuye.exe"));
    assert!(install.contains(".local\\bin"));
}

#[test]
fn trust_host_key_lines_enforces_entry_dedup_and_rejects_poisoning() {
    let dir = tempfile::TempDir::new().unwrap();
    let kh = dir.path().join("known_hosts");
    let host_a = RemoteHost {
        name: "a".into(),
        host: "host-a.example".into(),
        port: 22,
        sync_local_models: false,
        ..RemoteHost::default()
    };
    let host_b = RemoteHost {
        name: "b".into(),
        host: "host-b.example".into(),
        port: 22,
        sync_local_models: false,
        ..RemoteHost::default()
    };
    let key_blob = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMockKeyData1234567890";

    // 逗号分隔的无关主机名必须被剥离，仅写入目标 entry
    trust_host_key_lines_at(
        &kh,
        &host_a,
        &[format!("host-a.example,evil.example {key_blob}")],
    )
    .unwrap();
    let content1 = std::fs::read_to_string(&kh).unwrap();
    assert!(content1.contains("host-a.example ssh-ed25519"));
    assert!(
        !content1.contains("evil.example"),
        "不得保留无关主机名: {content1}"
    );

    // 相同密钥但不同主机仍必须写入（三元组去重）
    trust_host_key_lines_at(&kh, &host_b, &[format!("host-b.example {key_blob}")]).unwrap();
    let content2 = std::fs::read_to_string(&kh).unwrap();
    assert!(content2.contains("host-a.example ssh-ed25519"));
    assert!(content2.contains("host-b.example ssh-ed25519"));

    // 拒绝 @revoked / @cert-authority 标记行
    assert!(
        trust_host_key_lines_at(
            &kh,
            &host_b,
            &[format!("@revoked host-b.example {key_blob}")]
        )
        .is_err()
    );
    assert!(
        trust_host_key_lines_at(
            &kh,
            &host_b,
            &[format!("@cert-authority *.example {key_blob}")]
        )
        .is_err()
    );

    // 拒绝非法目标主机名
    let bad_host = RemoteHost {
        host: "-oProxyCommand=id".into(),
        ..host_a
    };
    assert!(trust_host_key_lines_at(&kh, &bad_host, &[format!("x {key_blob}")]).is_err());
}
