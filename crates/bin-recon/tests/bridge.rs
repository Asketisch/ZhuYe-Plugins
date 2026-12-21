mod common;

use std::path::Path;

use zhuye_bin_recon::bridge::*;
use zhuye_bin_recon::config::ReconConfig;

fn fake(kind: ToolKind) -> Provider {
    Provider {
        name: "fake".into(),
        exe: env!("CARGO_BIN_EXE_zhuye-recon-faketool").to_string(),
        kind,
    }
}

fn cfg(enabled: bool, timeout_secs: u64) -> ReconConfig {
    ReconConfig {
        allow_external_tools: enabled,
        external_timeout_secs: timeout_secs,
        ..Default::default()
    }
}

fn env_mode(mode: &str) -> Vec<(String, String)> {
    vec![("ZHUYE_RECON_FAKETOOL_MODE".to_string(), mode.to_string())]
}

#[test]
fn timeout_does_not_wait_for_pipes_inherited_by_grandchildren() {
    let started = std::time::Instant::now();
    let err = disasm_with(
        &[fake(ToolKind::Objdump)],
        &[],
        &env_mode("spawn-sleep"),
        &cfg(true, 1),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        4,
        64,
    )
    .unwrap_err();
    assert!(err.contains("超时"), "{err}");
    // 孙进程还会再活 5 秒：超时必须在那之前返回
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "timeout must not block until the grandchild exits: {:?}",
        started.elapsed()
    );
}

#[test]
fn target_is_validated_before_use() {
    assert!(validate_target("0x1000").is_ok());
    assert!(validate_target("4096").is_ok());
    assert!(validate_target("sym.main").is_ok());
    assert!(validate_target("demangle::inner").is_ok());
    let long = "l".repeat(300);
    for bad in [
        "",
        "-bad",
        "a; rm -rf /",
        "$(id)",
        "`id`",
        "a b",
        "x|y",
        long.as_str(),
    ] {
        assert!(validate_target(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn providers_report_found_state_and_bridge_switch() {
    let ps = providers_with(&[fake(ToolKind::Objdump)], &[], &cfg(false, 5)).unwrap();
    assert_eq!(ps[0]["name"], "fake");
    assert_eq!(ps[0]["found"], true);
    assert_eq!(ps[0]["enabled"], false);
    assert!(ps[0]["version"].as_str().is_some_and(|v| !v.is_empty()));
    let missing = Provider {
        name: "nope".into(),
        exe: "/definitely/missing/tool".into(),
        kind: ToolKind::Gdb,
    };
    let ps = providers_with(&[missing], &[], &cfg(true, 5)).unwrap();
    assert_eq!(ps[0]["found"], false);
    assert!(ps[0]["enabled"] == true);
}

#[test]
fn disasm_is_blocked_until_explicitly_enabled() {
    let err = disasm_with(
        &[fake(ToolKind::Objdump)],
        &[],
        &[],
        &cfg(false, 5),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        4,
        64,
    )
    .unwrap_err();
    assert!(err.contains("allow_external_tools"), "{err}");
}

#[test]
fn disasm_passes_fixed_argv_and_returns_output() {
    let out = disasm_with(
        &[fake(ToolKind::Objdump)],
        &[],
        &[],
        &cfg(true, 5),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        4,
        64,
    )
    .unwrap();
    assert!(out.contains("ARG:-d"), "{out}");
    assert!(out.contains("ARG:--start-address=0x1000"), "{out}");
    assert!(out.contains("ARG:--stop-address=0x1040"), "{out}");
    assert!(out.contains("ARG:/tmp/demo.elf"), "{out}");

    let out = disasm_with(
        &[fake(ToolKind::Radare2)],
        &[],
        &[],
        &cfg(true, 5),
        Path::new("/tmp/demo.elf"),
        "sym.main",
        3,
        64,
    )
    .unwrap();
    assert!(out.contains("ARG:pd 3 @ sym.main"), "{out}");

    // 不可用工具位于前面时自动落到下一个可用工具
    let missing = Provider {
        name: "nope".into(),
        exe: "/definitely/missing/tool".into(),
        kind: ToolKind::Radare2,
    };
    let out = disasm_with(
        &[missing, fake(ToolKind::Objdump)],
        &[],
        &[],
        &cfg(true, 5),
        Path::new("/tmp/demo.elf"),
        "0x10",
        1,
        16,
    )
    .unwrap();
    assert!(out.contains("ARG:-d"), "{out}");
}

#[test]
fn disasm_times_out_and_reports_missing_or_failing_tools() {
    let err = disasm_with(
        &[fake(ToolKind::Objdump)],
        &[],
        &env_mode("sleep"),
        &cfg(true, 1),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        4,
        64,
    )
    .unwrap_err();
    assert!(err.contains("超时"), "{err}");
    let err = disasm_with(
        &[],
        &[],
        &[],
        &cfg(true, 5),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        4,
        64,
    )
    .unwrap_err();
    assert!(err.contains("未找到"), "{err}");
    let err = disasm_with(
        &[fake(ToolKind::Objdump)],
        &[],
        &env_mode("fail"),
        &cfg(true, 5),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        4,
        64,
    )
    .unwrap_err();
    assert!(err.contains("boom"), "{err}");
}

#[test]
fn disasm_trims_output_to_line_and_byte_caps() {
    let out = disasm_with(
        &[fake(ToolKind::Objdump)],
        &[],
        &env_mode("flood"),
        &cfg(true, 5),
        Path::new("/tmp/demo.elf"),
        "0x1000",
        5,
        512,
    )
    .unwrap();
    assert!(out.lines().count() <= 5, "{}", out.lines().count());
    assert!(out.len() <= 512, "{}", out.len());
    assert!(
        disasm_with(
            &[fake(ToolKind::Objdump)],
            &[],
            &[],
            &cfg(true, 5),
            Path::new("/tmp/demo.elf"),
            "-x",
            5,
            512,
        )
        .is_err()
    );
}

#[test]
fn default_registry_lists_supported_disassemblers() {
    let reg = registry();
    let names: Vec<&str> = reg.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        ["radare2", "rizin", "llvm-objdump", "objdump", "gdb"]
    );
}
