mod common;

use common::*;
use serde_json::{Value, json};
use zhuye_bin_recon::config::ReconConfig;
use zhuye_bin_recon::identify::sha256_hex;
use zhuye_bin_recon::{dispatch_tool, summarize, tools_json};

fn text(v: &Value) -> String {
    v["content"][0]["text"].as_str().unwrap().to_string()
}

fn parse(v: &Value) -> Value {
    serde_json::from_str(&text(v)).unwrap()
}

#[test]
fn tool_catalog_has_twelve_unique_prefixed_tools() {
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 12);
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 12);
    assert!(names.iter().all(|n| n.starts_with("recon_")));
    assert!(tools.iter().all(|t| t["inputSchema"].is_object()));
    // 只有解出与笔记是写工具，其余全部只读
    let mutating: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == false)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(mutating, ["recon_extract", "recon_note_add"]);
}

#[test]
fn identify_and_native_dispatch_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("demo.elf");
    std::fs::write(&p, build_elf64()).unwrap();
    let cfg = ReconConfig::default();
    let v = dispatch_tool("recon_identify", &json!({"path": p}), &cfg);
    assert_eq!(v["isError"], false, "{v}");
    let t = parse(&v);
    assert_eq!(t["kind"], "elf");
    assert_eq!(t["sha256"], sha256_hex(&reader(&build_elf64())).unwrap());
    assert_eq!(t["embedded"].as_array().unwrap().len(), 0);
    assert!(t["entropy"]["overall"].as_f64().unwrap() > 0.0);

    let t = parse(&dispatch_tool("recon_native", &json!({"path": p}), &cfg));
    assert_eq!(t["kind"], "elf");
    assert_eq!(t["info"]["machine"], "x86-64");
    assert_eq!(t["info"]["hardening"]["pie"], true);
    let t = parse(&dispatch_tool(
        "recon_native",
        &json!({"path": p, "detail": "imports"}),
        &cfg,
    ));
    assert_eq!(t["total"], 1);
    assert_eq!(t["items"][0]["name"], "__stack_chk_fail");
    let t = parse(&dispatch_tool(
        "recon_native",
        &json!({"path": p, "detail": "exports", "filter": "nomatch"}),
        &cfg,
    ));
    assert_eq!(t["total"], 0);
    let v = dispatch_tool("recon_native", &json!({"path": p, "detail": "bogus"}), &cfg);
    assert_eq!(v["isError"], true);
    assert!(text(&v).contains("bogus"));

    // 通用二进制：按切片序号取列表
    let fat = dir.path().join("fat.bin");
    std::fs::write(&fat, build_fat()).unwrap();
    let t = parse(&dispatch_tool(
        "recon_native",
        &json!({"path": fat, "detail": "dylibs", "arch": 1}),
        &cfg,
    ));
    assert_eq!(t["total"], 2);
    let v = dispatch_tool(
        "recon_native",
        &json!({"path": fat, "detail": "dylibs", "arch": 9}),
        &cfg,
    );
    assert_eq!(v["isError"], true);
}

#[test]
fn identify_skips_heavy_scans_over_cap_and_handles_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.bin");
    std::fs::write(&p, vec![7u8; 1_500_000]).unwrap();
    let cfg = ReconConfig {
        max_file_mb: 1,
        ..Default::default()
    };
    let t = parse(&dispatch_tool("recon_identify", &json!({"path": p}), &cfg));
    assert!(t["sha256"].is_null());
    assert!(
        t["skipped"]
            .as_str()
            .is_some_and(|s| s.contains("max_file_mb"))
    );

    let t = parse(&dispatch_tool(
        "recon_identify",
        &json!({"path": dir.path()}),
        &cfg,
    ));
    assert_eq!(
        (t["is_dir"].as_bool(), t["kind"].as_str()),
        (Some(true), Some("dir"))
    );

    let apk = dir.path().join("app.apk");
    std::fs::write(
        &apk,
        build_zip(&[
            zip_spec("AndroidManifest.xml", &build_axml(true)),
            zip_spec("classes.dex", b"dex\n035\0"),
        ]),
    )
    .unwrap();
    let t = parse(&dispatch_tool(
        "recon_identify",
        &json!({"path": apk}),
        &cfg,
    ));
    assert_eq!(t["kind"], "apk");
}

#[test]
fn container_paging_and_summary_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let specs: Vec<ZipSpec> = (0..25)
        .map(|i| zip_spec(&format!("f{i:02}.txt"), b"x"))
        .collect();
    let p = dir.path().join("many.zip");
    std::fs::write(&p, build_zip(&specs)).unwrap();
    let cfg = ReconConfig::default();
    let t = parse(&dispatch_tool(
        "recon_container",
        &json!({"path": p, "limit": 10}),
        &cfg,
    ));
    assert_eq!(
        (
            t["total"].as_u64(),
            t["returned"].as_u64(),
            t["next_offset"].as_u64()
        ),
        (Some(25), Some(10), Some(10))
    );
    let t = parse(&dispatch_tool(
        "recon_container",
        &json!({"path": p, "offset": 20, "limit": 10}),
        &cfg,
    ));
    assert_eq!(t["returned"], 5);
    assert!(t["next_offset"].is_null());
    let v = dispatch_tool("recon_container", &json!({"path": dir.path()}), &cfg);
    assert_eq!(v["isError"], false, "{v}");

    let s = summarize(&json!({ "a": (0..40).collect::<Vec<u8>>(), "b": [1, 2], "n": 5 }));
    assert_eq!(s["a"].as_array().unwrap().len(), 30);
    assert_eq!(s["a_total"], 40);
    assert_eq!(s["b"].as_array().unwrap().len(), 2);
    assert!(s.get("b_total").is_none());
}

#[test]
fn extract_strings_har_manifest_and_errors_through_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ReconConfig::default();
    let zip = dir.path().join("a.zip");
    std::fs::write(
        &zip,
        build_zip(&[zip_spec("a/b.txt", b"hello"), zip_spec("c.txt", b"bye")]),
    )
    .unwrap();
    // 输出目录被限制在当前工作区内
    let v = dispatch_tool(
        "recon_extract",
        &json!({"path": zip, "entries": ["*.txt"], "dest": dir.path().join("out")}),
        &cfg,
    );
    assert_eq!(v["isError"], true, "{v}");
    assert!(text(&v).contains("工作区"), "{}", text(&v));
    // 配置里的默认目录指向工作区外时同样拒绝，不会悄悄写出工作区
    let outside = ReconConfig {
        extract_dir: dir.path().join("leak").to_string_lossy().into_owned(),
        ..ReconConfig::default()
    };
    let v = dispatch_tool(
        "recon_extract",
        &json!({"path": zip, "entries": ["*.txt"]}),
        &outside,
    );
    assert_eq!(v["isError"], true, "{v}");
    assert!(text(&v).contains("extract_dir"), "{}", text(&v));
    assert!(!dir.path().join("leak").exists());
    let v = dispatch_tool("recon_extract", &json!({"path": zip, "entries": []}), &cfg);
    assert_eq!(v["isError"], true);
    assert!(
        dispatch_tool(
            "recon_container",
            &json!({"path": dir.path().join("nope.zip")}),
            &cfg
        )["isError"]
            == true
    );

    let bin = dir.path().join("s.bin");
    std::fs::write(&bin, b"\0\0https://example.com/x\0").unwrap();
    let t = parse(&dispatch_tool(
        "recon_strings",
        &json!({"path": bin, "grep": "example"}),
        &cfg,
    ));
    assert_eq!(t["hits"][0]["kind"], "url");
    assert_eq!(t["next_offset"], Value::Null);
    let v = dispatch_tool("recon_strings", &json!({"path": bin, "grep": "("}), &cfg);
    assert_eq!(v["isError"], true);

    let har = dir.path().join("x.har");
    std::fs::write(&har, har_json()).unwrap();
    let t = parse(&dispatch_tool("recon_har", &json!({"path": har}), &cfg));
    assert_eq!(t["entries"], 3);

    let apk = dir.path().join("app.apk");
    std::fs::write(
        &apk,
        build_zip(&[
            zip_spec("AndroidManifest.xml", &build_axml(false)),
            zip_spec("classes.dex", b"dex\n035\0"),
        ]),
    )
    .unwrap();
    let t = parse(&dispatch_tool(
        "recon_manifest",
        &json!({"path": apk}),
        &cfg,
    ));
    assert_eq!(t["kind"], "android");
    assert_eq!(t["manifest"]["package"], "com.example.app");

    let (asar_bytes, _) = build_asar();
    let asar = dir.path().join("app.asar");
    std::fs::write(&asar, asar_bytes).unwrap();
    let t = parse(&dispatch_tool("recon_js_app", &json!({"path": asar}), &cfg));
    assert_eq!(t["package"]["name"], "demo-app");
}

#[test]
fn bridge_switch_and_bad_inputs_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ReconConfig::default();
    let bin = dir.path().join("s.bin");
    std::fs::write(&bin, b"abc").unwrap();
    let t = parse(&dispatch_tool("recon_providers", &json!({}), &cfg));
    assert!(t.as_array().unwrap().len() >= 4);
    let v = dispatch_tool(
        "recon_disasm",
        &json!({"path": bin, "target": "0x1000"}),
        &cfg,
    );
    assert_eq!(v["isError"], true);
    assert!(text(&v).contains("allow_external_tools"));
    let v = dispatch_tool(
        "recon_disasm",
        &json!({"path": bin, "target": "-x"}),
        &ReconConfig {
            allow_external_tools: true,
            ..cfg.clone()
        },
    );
    assert_eq!(v["isError"], true);
}

#[test]
fn missing_args_and_unknown_tools_return_errors() {
    let cfg = ReconConfig::default();
    assert_eq!(
        dispatch_tool("recon_identify", &json!({}), &cfg)["isError"],
        true
    );
    assert!(text(&dispatch_tool("recon_nothing", &json!({}), &cfg)).contains("未知工具"));
    let v = dispatch_tool(
        "recon_identify",
        &json!({"path": "/definitely/missing/file"}),
        &cfg,
    );
    assert_eq!(v["isError"], true);
    assert!(text(&v).contains("无法"), "{}", text(&v));
    let v = dispatch_tool(
        "recon_note_add",
        &json!({"artifact": "a", "title": "t", "kind": "bogus"}),
        &cfg,
    );
    assert_eq!(v["isError"], true);
    assert!(text(&v).contains("kind"));
}
