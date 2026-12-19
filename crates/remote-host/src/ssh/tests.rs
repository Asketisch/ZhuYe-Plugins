//! `remote-host::ssh` 单元测试（覆盖参数转义、目录解析、history/known_hosts 与 askpass 守护）。

#[cfg(not(windows))]
use super::askpass::AskpassGuard;
use super::bootstrap::script_with_accel;
use super::bootstrap_relay::parse_remote_platform;
use super::browse::parse_remote_browse_output;
use super::known_hosts::{known_hosts_entry, trust_host_key_lines_at};
use super::pty::build_remote_pty_argv;
use super::sessions::parse_remote_history_lines;
use super::transport::{sh_quote, validate_ssh_target, validate_ssh_user};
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
