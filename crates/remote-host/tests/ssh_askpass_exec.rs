//! `zhuye-remote-host` 自包含 `ZHUYE_ASKPASS_SELF=1` 执行集成测试（跨平台，无 shell 元字符损坏）。

#[test]
fn zhuye_remote_host_askpass_outputs_special_chars_verbatim() {
    let bin = env!("CARGO_BIN_EXE_zhuye-remote-host");
    let tricky = "p@&|<>\"^%!$ 'quoted'#end";
    let out = std::process::Command::new(bin)
        .env("ZHUYE_ASKPASS_SELF", "1")
        .env("ZHUYE_SSH_ASKPASS_SECRET", format!("{tricky}\r\n"))
        .output()
        .expect("spawn zhuye-remote-host askpass");
    assert!(out.status.success(), "ZHUYE_ASKPASS_SELF=1 应成功退出");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']),
        tricky
    );
}

#[test]
fn zhuye_remote_host_askpass_fails_when_secret_env_missing() {
    let bin = env!("CARGO_BIN_EXE_zhuye-remote-host");
    let out = std::process::Command::new(bin)
        .env("ZHUYE_ASKPASS_SELF", "1")
        .env_remove("ZHUYE_SSH_ASKPASS_SECRET")
        .output()
        .expect("spawn zhuye-remote-host askpass");
    assert!(!out.status.success(), "缺少口令环境变量时应以非 0 退出");
}
