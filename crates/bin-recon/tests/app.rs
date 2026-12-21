mod common;

use std::path::Path;

use common::*;
use regex::Regex;
use serde_json::json;
use zhuye_bin_recon::app;
use zhuye_bin_recon::config::ReconConfig;
use zhuye_bin_recon::har;
use zhuye_bin_recon::identify::Kind;
use zhuye_bin_recon::ledger::{Ledger, NoteInput};
use zhuye_bin_recon::strings::{self, Enc};

fn apk_fixture() -> Vec<u8> {
    build_zip(&[
        zip_spec("AndroidManifest.xml", &build_axml(true)),
        zip_spec(
            "classes.dex",
            &[b"dex\n035\0".as_slice(), &[0u8; 40]].concat(),
        ),
        ZipSpec {
            name: "lib/arm64-v8a/libdemo.so".into(),
            data: build_elf64(),
            deflate: true,
            ..zip_spec("", b"")
        },
        zip_spec("META-INF/CERT.RSA", &[0u8; 16]),
        zip_spec("res/layout/main.xml", &build_axml(false)),
        ZipSpec {
            name: "../evil.txt".into(),
            ..zip_spec("", b"x")
        },
    ])
}

fn ipa_fixture() -> Vec<u8> {
    build_zip(&[
        zip_spec("Payload/Demo.app/Info.plist", &build_bplist()),
        ZipSpec {
            name: "Payload/Demo.app/Demo".into(),
            data: build_macho64(3),
            ..zip_spec("", b"")
        },
        zip_spec("Payload/Demo.app/_CodeSignature/CodeResources", b"<plist/>"),
    ])
}

fn jar_fixture() -> Vec<u8> {
    build_zip(&[
        zip_spec(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nImplementation-Title: demo\r\nImplementation-Version: 9.9\r\n\r\n",
        ),
        ZipSpec {
            name: "demo/Main.class".into(),
            data: vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 0x34, 0, 0, 0, 0],
            ..zip_spec("", b"")
        },
    ])
}

fn electron_fixture() -> Vec<u8> {
    build_zip(&[
        ZipSpec {
            name: "resources/app.asar".into(),
            data: build_asar().0,
            ..zip_spec("", b"")
        },
        zip_spec("demo.exe", &[0u8; 64]),
    ])
}

#[test]
fn zip_family_is_refined_and_container_report_flags_risks() {
    let cfg = ReconConfig::default();
    assert_eq!(
        app::refine_zip_family(&reader(&apk_fixture()), &cfg).unwrap(),
        Some(Kind::Apk)
    );
    assert_eq!(
        app::refine_zip_family(&reader(&ipa_fixture()), &cfg).unwrap(),
        Some(Kind::Ipa)
    );
    assert_eq!(
        app::refine_zip_family(&reader(&jar_fixture()), &cfg).unwrap(),
        Some(Kind::Jar)
    );
    assert_eq!(
        app::refine_zip_family(&reader(&build_zip(&[zip_spec("a.txt", b"a")])), &cfg).unwrap(),
        None
    );

    let report =
        app::container_report(&reader(&apk_fixture()), Kind::Apk, &cfg, None, 0, 2).unwrap();
    assert_eq!(report["kind"], "apk");
    assert_eq!(report["entry_count"], 6);
    assert_eq!(report["native_abis"], json!(["arm64-v8a"]));
    let risks = report["risks"].as_array().unwrap();
    assert!(
        risks.iter().any(|r| r["name"] == "../evil.txt"),
        "{risks:?}"
    );
    let notable: Vec<&str> = report["notable"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(notable.contains(&"AndroidManifest.xml") && notable.contains(&"classes.dex"));
    assert_eq!(
        (report["returned"].as_u64(), report["next_offset"].as_u64()),
        (Some(2), Some(2))
    );
    let filtered = app::container_report(
        &reader(&apk_fixture()),
        Kind::Apk,
        &cfg,
        Some("LIB/"),
        0,
        50,
    )
    .unwrap();
    assert_eq!(filtered["total"], 1);

    let electron =
        app::container_report(&reader(&electron_fixture()), Kind::Zip, &cfg, None, 0, 50).unwrap();
    assert!(
        electron["frameworks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "Electron")
    );
    let jar = app::container_report(&reader(&jar_fixture()), Kind::Jar, &cfg, None, 0, 50).unwrap();
    assert!(
        jar["frameworks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "Java (JVM)")
    );
    assert!(jar["entry_count"] == 2);

    let (asar_bytes, _) = build_asar();
    let asar_report =
        app::container_report(&reader(&asar_bytes), Kind::Asar, &cfg, None, 0, 50).unwrap();
    assert_eq!(asar_report["kind"], "electron-asar");
    assert_eq!(asar_report["entry_count"], 3);
}

#[test]
fn manifest_report_decodes_android_apple_dotnet_and_java() {
    let cfg = ReconConfig::default();
    let apk = app::manifest_report(
        &reader(&apk_fixture()),
        Path::new("app.apk"),
        Kind::Apk,
        &cfg,
    )
    .unwrap();
    assert_eq!(apk["kind"], "android");
    assert_eq!(apk["manifest"]["package"], "com.example.app");
    assert_eq!(apk["manifest"]["version_code"], 123);
    assert_eq!(apk["manifest"]["target_sdk"], "34");
    assert_eq!(apk["manifest"]["permissions"].as_array().unwrap().len(), 2);
    let comps = apk["manifest"]["components"].as_array().unwrap();
    assert_eq!(comps[0]["kind"], "activity");
    assert_eq!(comps[0]["exported"], false);
    assert_eq!(comps[0]["intent_filters"][0]["data"][0]["scheme"], "myapp");
    assert_eq!(apk["manifest"]["application"]["debuggable"], true);

    let ipa = app::manifest_report(
        &reader(&ipa_fixture()),
        Path::new("app.ipa"),
        Kind::Ipa,
        &cfg,
    )
    .unwrap();
    assert_eq!(ipa["kind"], "apple");
    assert_eq!(ipa["manifest"]["bundle_id"], "com.example.app");
    assert_eq!(ipa["manifest"]["short_version"], "1.2.3");
    assert_eq!(ipa["manifest"]["url_schemes"], json!(["myapp"]));

    let dn = app::manifest_report(
        &reader(&build_pe(&PeOpts {
            clr: Some(build_dotnet_metadata()),
            ..Default::default()
        })),
        Path::new("Demo.dll"),
        Kind::Pe,
        &cfg,
    )
    .unwrap();
    assert_eq!(dn["kind"], "dotnet");
    assert_eq!(dn["manifest"]["assembly_name"], "Demo");
    assert_eq!(
        dn["manifest"]["target_framework"],
        ".NETCoreApp,Version=v8.0"
    );

    let pe = app::manifest_report(
        &reader(&build_pe(&PeOpts::default())),
        Path::new("demo.exe"),
        Kind::Pe,
        &cfg,
    )
    .unwrap();
    assert_eq!(pe["kind"], "pe");
    assert_eq!(pe["manifest"]["product_version"], "1.2.3.4");
    assert_eq!(pe["manifest"]["company_name"], "Demo Inc");

    let jar = app::manifest_report(
        &reader(&jar_fixture()),
        Path::new("demo.jar"),
        Kind::Jar,
        &cfg,
    )
    .unwrap();
    assert_eq!(jar["kind"], "java");
    assert_eq!(jar["manifest"]["implementation_title"], "demo");
    assert_eq!(jar["manifest"]["implementation_version"], "9.9");

    let macho = app::manifest_report(
        &reader(&build_macho64(5)),
        Path::new("Demo.app/Contents/MacOS/Demo"),
        Kind::Macho,
        &cfg,
    )
    .unwrap();
    assert_eq!(macho["kind"], "macho");
    assert_eq!(
        macho["manifest"]["entitlements"]["com.apple.developer.team-identifier"],
        "ABCDE12345"
    );

    assert!(
        app::manifest_report(&reader(&build_elf64()), Path::new("a.elf"), Kind::Elf, &cfg).is_err()
    );
}

#[test]
fn directories_are_classified_listed_and_summarized() {
    let cfg = ReconConfig::default();
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(app::classify_dir(dir.path()).unwrap().kind, Kind::Dir);

    std::fs::create_dir_all(dir.path().join("resources")).unwrap();
    std::fs::write(dir.path().join("resources/app.asar"), build_asar().0).unwrap();
    assert_eq!(
        app::classify_dir(dir.path()).unwrap().kind,
        Kind::ElectronDir
    );
    let js = app::js_app_report(dir.path(), &cfg).unwrap();
    assert_eq!(js["package"]["name"], "demo-app");

    let app_dir = dir.path().join("Demo.app");
    std::fs::create_dir_all(app_dir.join("Contents/MacOS")).unwrap();
    std::fs::write(app_dir.join("Contents/Info.plist"), build_bplist()).unwrap();
    std::fs::write(app_dir.join("Contents/MacOS/Demo"), build_macho64(9)).unwrap();
    assert_eq!(app::classify_dir(&app_dir).unwrap().kind, Kind::AppBundle);
    let report = app::dir_report(&app_dir, &cfg, None, 0, 50).unwrap();
    assert_eq!(report["kind"], "app-bundle");
    assert_eq!(report["entry_count"], 2);
    let m = app::manifest_report_dir(&app_dir, &cfg).unwrap();
    assert_eq!(m["kind"], "apple");
    assert_eq!(m["manifest"]["bundle_id"], "com.example.app");

    let android = dir.path().join("decoded");
    std::fs::create_dir_all(&android).unwrap();
    std::fs::write(android.join("AndroidManifest.xml"), build_axml(true)).unwrap();
    std::fs::write(android.join("classes.dex"), b"dex\n035\0").unwrap();
    assert_eq!(app::classify_dir(&android).unwrap().kind, Kind::AndroidDir);
    let m = app::manifest_report_dir(&android, &cfg).unwrap();
    assert_eq!(m["kind"], "android");
    assert_eq!(m["manifest"]["package"], "com.example.app");

    let net = dir.path().join("netapp");
    std::fs::create_dir_all(&net).unwrap();
    std::fs::write(net.join("Demo.deps.json"), b"{}").unwrap();
    std::fs::write(net.join("Demo.dll"), build_pe(&PeOpts::default())).unwrap();
    assert_eq!(app::classify_dir(&net).unwrap().kind, Kind::DotnetApp);
    assert!(app::dir_report(&net, &cfg, None, 0, 1).unwrap()["next_offset"].is_number());
    assert!(app::classify_dir(&dir.path().join("missing")).is_err());
}

#[test]
fn js_app_report_reads_asar_or_directory() {
    let cfg = ReconConfig::default();
    let dir = tempfile::tempdir().unwrap();
    let (asar_bytes, _) = build_asar();
    let asar_path = dir.path().join("app.asar");
    std::fs::write(&asar_path, &asar_bytes).unwrap();
    let report = app::js_app_report(&asar_path, &cfg).unwrap();
    assert_eq!(report["kind"], "electron-asar");
    assert_eq!(report["package"]["name"], "demo-app");
    assert_eq!(report["package"]["version"], "1.2.3");
    assert_eq!(report["package"]["main"], "main.js");
    let eps: Vec<&str> = report["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["endpoint"].as_str().unwrap())
        .collect();
    assert!(
        eps.contains(&"/api/v1/users") && eps.contains(&"https://api.example.com/v2/items"),
        "{eps:?}"
    );
    let maps = report["source_maps"].as_array().unwrap();
    assert_eq!(maps[0]["bundle"], "main.js");
    assert_eq!(maps[0]["source_map"], "main.js.map");
    assert_eq!(maps[0]["shipped"], false);
    let secrets = report["secrets"].to_string();
    assert_eq!(report["secrets"].as_array().unwrap().len(), 1);
    assert!(secrets.contains("AKI"), "{secrets}");
    assert!(!secrets.contains("AKIAIOSFODNN7EXAMPLE"), "{secrets}");

    let app_dir = dir.path().join("app");
    std::fs::create_dir_all(app_dir.join("dist")).unwrap();
    std::fs::write(
        app_dir.join("package.json"),
        br#"{"name":"web","version":"0.1.0"}"#,
    )
    .unwrap();
    std::fs::write(
        app_dir.join("dist/bundle.js"),
        b"fetch('/api/items');//# sourceMappingURL=bundle.js.map",
    )
    .unwrap();
    std::fs::write(app_dir.join("dist/bundle.js.map"), b"{}").unwrap();
    let report = app::js_app_report(&app_dir, &cfg).unwrap();
    assert_eq!(report["kind"], "js-app-dir");
    assert_eq!(report["package"]["name"], "web");
    assert_eq!(report["source_maps"][0]["shipped"], true);
    assert!(app::js_app_report(&dir.path().join("nope"), &cfg).is_err());
}

#[test]
fn extracts_ascii_utf16_and_utf8_strings_with_offsets_and_kinds() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"\0\0\0\0https://example.com/a\0");
    let utf16_off = buf.len();
    for u in "C:\\Windows\\System32\0".encode_utf16() {
        buf.extend_from_slice(&u16le(u));
    }
    let utf8_off = buf.len();
    buf.extend_from_slice("错误: 找不到文件\n".as_bytes());
    let scan = strings::extract(
        &reader(&buf),
        &[Enc::Utf8, Enc::Utf16],
        6,
        None,
        0,
        100,
        u64::MAX,
    )
    .unwrap();
    assert!(scan.complete);
    let hits: Vec<(&str, &str, &str)> = scan
        .hits
        .iter()
        .map(|h| (h.kind, h.text.as_str(), h.enc))
        .collect();
    assert!(
        hits.contains(&("url", "https://example.com/a", "ascii")),
        "{hits:?}"
    );
    assert!(
        hits.contains(&("path", "C:\\Windows\\System32", "utf16")),
        "{hits:?}"
    );
    assert!(
        hits.contains(&("plain", "错误: 找不到文件", "utf8")),
        "{hits:?}"
    );
    assert_eq!(scan.hits[0].offset, 4);
    assert_eq!(
        scan.hits.iter().find(|h| h.enc == "utf16").unwrap().offset,
        utf16_off as u64
    );
    assert_eq!(
        scan.hits.iter().find(|h| h.enc == "utf8").unwrap().offset,
        utf8_off as u64
    );
}

#[test]
fn classify_recognizes_common_kinds() {
    assert_eq!(strings::classify("https://a.b/c"), "url");
    assert_eq!(strings::classify("AKIAIOSFODNN7EXAMPLE"), "key");
    assert_eq!(strings::classify("-----BEGIN PRIVATE KEY-----"), "key");
    assert_eq!(strings::classify("user@example.com"), "email");
    assert_eq!(strings::classify("192.168.1.1"), "ip");
    assert_eq!(strings::classify("HKLM\\Software\\Microsoft"), "registry");
    assert_eq!(strings::classify("/usr/local/lib"), "path");
    assert_eq!(strings::classify("cdn.example.net"), "domain");
    assert_eq!(strings::classify("hello world"), "plain");
}

#[test]
fn grep_and_paging_are_applied() {
    let buf: Vec<u8> = (0..50)
        .map(|i| format!("item_{:03}_zz\n", i))
        .collect::<String>()
        .into_bytes();
    let re = Regex::new(r"^item_00[0-4]").unwrap();
    let scan =
        strings::extract(&reader(&buf), &[Enc::Ascii], 6, Some(&re), 2, 2, u64::MAX).unwrap();
    assert_eq!(scan.matched, 5);
    let texts: Vec<&str> = scan.hits.iter().map(|h| h.text.as_str()).collect();
    assert_eq!(texts, ["item_002_zz", "item_003_zz"]);
    let scan = strings::extract(&reader(&buf), &[Enc::Ascii], 6, None, 0, 5, 100).unwrap();
    assert!(!scan.complete);
    assert!(scan.scanned <= 100);
}

#[test]
fn har_yields_api_surface() {
    let v = har::parse_har(har_json().as_bytes(), 1000).unwrap();
    assert_eq!(v["entries"], 3);
    let hosts = v["hosts"].as_array().unwrap();
    assert_eq!(hosts[0]["host"], "api.example.com");
    assert_eq!(hosts[0]["count"], 2);
    let eps: Vec<&str> = v["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["endpoint"].as_str().unwrap())
        .collect();
    assert!(
        eps.contains(&"GET /v1/users/{id}") && eps.contains(&"POST /v1/users"),
        "{eps:?}"
    );
    assert_eq!(v["auth"]["schemes"], json!(["Bearer"]));
    assert_eq!(v["third_party_hosts"].as_array().unwrap().len(), 1);
    assert!(har::parse_har(b"{\"log\":{\"entries\":[]}}", 10).is_ok());
    assert!(har::parse_har(b"not json", 10).is_err());
}

#[test]
fn ledger_appends_filters_and_updates() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = Ledger::new(dir.path().join("nested/ledger.jsonl"));
    let rec = ledger
        .add(
            NoteInput {
                artifact: "a.bin".into(),
                sha256: Some("ab".into()),
                kind: "unknown".into(),
                title: "入口地址未知".into(),
                text: "需确认 0x401000".into(),
                tags: vec!["pe".into()],
            },
            None,
            None,
        )
        .unwrap();
    let id = rec["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("n-"));
    assert_eq!(rec["status"], "open");
    ledger
        .add(
            NoteInput {
                artifact: "b.bin".into(),
                sha256: None,
                kind: "finding".into(),
                title: "硬编码密钥".into(),
                text: String::new(),
                tags: Vec::new(),
            },
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        ledger
            .list(Some("a.bin"), None, None, 10)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        ledger
            .list(None, Some("finding"), None, 10)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        ledger
            .list(None, None, Some("resolved"), 10)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let updated = ledger
        .add(
            NoteInput {
                artifact: "a.bin".into(),
                sha256: None,
                kind: "unknown".into(),
                title: "入口地址未知".into(),
                text: "已确认为 main".into(),
                tags: Vec::new(),
            },
            Some(id.clone()),
            Some("resolved".into()),
        )
        .unwrap();
    assert_eq!(updated["id"], id.as_str());
    assert_eq!(updated["text"], "已确认为 main");
    assert_eq!(
        ledger
            .list(None, None, Some("resolved"), 10)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        ledger
            .add(
                NoteInput {
                    artifact: "a.bin".into(),
                    sha256: None,
                    kind: "unknown".into(),
                    title: "x".into(),
                    text: String::new(),
                    tags: Vec::new(),
                },
                Some("n-missing".into()),
                None,
            )
            .is_err()
    );
    let lines = std::fs::read_to_string(dir.path().join("nested/ledger.jsonl")).unwrap();
    assert_eq!(lines.lines().count(), 3);
    assert!(lines.contains("\"kind\":\"finding\""));
}
