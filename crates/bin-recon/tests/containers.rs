mod common;

use common::*;
use serde_json::json;
use zhuye_bin_recon::container::{asar, axml, dotnet, extract, plist, zip_dir};
use zhuye_bin_recon::identify::Kind;

#[test]
fn zip_directory_lists_entries_without_decompressing() {
    let big: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let zip = build_zip(&[
        ZipSpec {
            name: "dir/".into(),
            data: Vec::new(),
            is_dir: true,
            ..zip_spec("", b"")
        },
        zip_spec("a.txt", b"hello"),
        ZipSpec {
            name: "big.bin".into(),
            data: big.clone(),
            deflate: true,
            ..zip_spec("", b"")
        },
        ZipSpec {
            name: "../evil.txt".into(),
            ..zip_spec("", b"x")
        },
        ZipSpec {
            name: "enc.txt".into(),
            data: b"secret".to_vec(),
            encrypted: true,
            ..zip_spec("", b"")
        },
        ZipSpec {
            name: "sym".into(),
            data: b"target".to_vec(),
            mode: 0o120777,
            ..zip_spec("", b"")
        },
    ]);
    let dir = zip_dir::read_dir(&reader(&zip), 1000).unwrap();
    let names: Vec<&str> = dir.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["dir/", "a.txt", "big.bin", "../evil.txt", "enc.txt", "sym"]
    );
    assert!(!dir.zip64);
    let a = &dir.entries[1];
    assert_eq!(a.method, "store");
    assert_eq!(a.uncomp_size, 5);
    assert_eq!(a.mtime.as_deref(), Some("1980-01-01 00:00:00"));
    assert_eq!(a.crc32, "3610a686");
    assert!(dir.entries[0].is_dir);
    assert_eq!(dir.entries[2].method, "deflate");
    assert_eq!(
        zip_dir::read_entry(&reader(&zip), &dir.entries[2], 1 << 20).unwrap(),
        big
    );
    assert!(
        zip_dir::read_entry(&reader(&zip), &dir.entries[2], 1024)
            .unwrap_err()
            .contains("上限")
    );
    assert!(zip_dir::read_entry(&reader(&zip), &dir.entries[4], 1024).is_err());

    let risks = zip_dir::entry_risks(&dir.entries);
    let flagged: Vec<&str> = risks.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(flagged, ["../evil.txt", "enc.txt", "sym"]);
    assert!(zip_dir::read_dir(&reader(&zip[..zip.len() - 10]), 1000).is_err());
    assert!(zip_dir::read_dir(&reader(&zip), 3).is_err());
}

#[test]
fn asar_header_is_flattened_and_entries_are_readable() {
    let (bytes, header_size) = build_asar();
    let a = asar::parse(&reader(&bytes), 1000).unwrap();
    assert_eq!(a.data_base, 8 + header_size as u64);
    let paths: Vec<&str> = a.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ["main.js", "node_modules/dep", "package.json"]);
    let main = a.entries.iter().find(|e| e.path == "main.js").unwrap();
    assert!(main.executable);
    let content = asar::read_entry(&reader(&bytes), &a, main, 1 << 20).unwrap();
    assert!(
        String::from_utf8(content)
            .unwrap()
            .contains("/api/v1/users")
    );
    assert!(asar::read_entry(&reader(&bytes), &a, main, 8).is_err());
    assert!(asar::parse(&reader(b"not an asar at all"), 10).is_err());
    assert!(asar::parse(&reader(&bytes), 2).is_err());
}

#[test]
fn binary_android_manifest_decodes_in_both_pool_encodings() {
    for utf8 in [true, false] {
        let events = axml::parse_binary_xml(&build_axml(utf8)).unwrap();
        assert_eq!(
            events[0],
            axml::XmlEvent::Start {
                name: "manifest".to_string(),
                attrs: vec![
                    axml::XmlAttr {
                        name: "package".to_string(),
                        value: "com.example.app".to_string()
                    },
                    axml::XmlAttr {
                        name: "versionCode".to_string(),
                        value: "123".to_string()
                    },
                    axml::XmlAttr {
                        name: "versionName".to_string(),
                        value: "1.2.3".to_string()
                    }
                ]
            },
            "utf8={utf8}"
        );
        assert_eq!(events[events.len() - 1], axml::XmlEvent::End);
        let m = axml::android_manifest(&events);
        assert_eq!(m["package"], "com.example.app", "utf8={utf8}");
        assert_eq!(m["version_code"], 123);
        assert_eq!(m["version_name"], "1.2.3");
        assert_eq!(m["min_sdk"], "21");
        assert_eq!(m["target_sdk"], "34");
        assert_eq!(
            m["permissions"],
            json!(["android.permission.INTERNET", "android.permission.CAMERA"])
        );
        assert_eq!(m["application"]["debuggable"], true);
        let c = &m["components"][0];
        assert_eq!(c["kind"], "activity");
        assert_eq!(c["name"], "com.example.MainActivity");
        assert_eq!(c["exported"], false);
        assert_eq!(
            c["intent_filters"][0]["actions"],
            json!(["android.intent.action.VIEW"])
        );
        assert_eq!(c["intent_filters"][0]["data"][0]["scheme"], "myapp");
        assert_eq!(c["intent_filters"][0]["data"][0]["host"], "open");
    }
    let full = build_axml(true);
    for cut in 0..full.len() {
        let _ = axml::parse_binary_xml(&full[..cut]);
    }
    assert!(axml::parse_binary_xml(b"nope").is_err());

    // 文本 XML 回退：与二进制清单产出同一结构
    let text = br#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="com.example.app"><uses-permission android:name='android.permission.INTERNET'/></manifest>"#;
    let m = axml::android_manifest(&axml::parse_text_xml(text).unwrap());
    assert_eq!(m["package"], "com.example.app");
    assert_eq!(m["permissions"], json!(["android.permission.INTERNET"]));
}

#[test]
fn binary_and_xml_plists_parse() {
    let v = plist::parse_plist(&build_bplist()).unwrap();
    assert_eq!(v["CFBundleIdentifier"], "com.example.app");
    assert_eq!(
        v["CFBundleURLTypes"][0]["CFBundleURLSchemes"],
        json!(["myapp"])
    );
    assert_eq!(v["CFBundleNumericVersion"], 123);
    assert_eq!(v["NSCameraUsageDescription"], "需要相机");
    let info = plist::apple_info(&v);
    assert_eq!(info["bundle_id"], "com.example.app");
    assert_eq!(info["short_version"], "1.2.3");
    assert_eq!(info["url_schemes"], json!(["myapp"]));
    assert_eq!(
        info["usage_descriptions"]["NSCameraUsageDescription"],
        "需要相机"
    );
    assert!(info["executable"].is_null());

    let xml = br#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.x</string><key>CFBundleExecutable</key><string>Run</string><key>UIBackgroundModes</key><array><string>audio</string></array><key>ITSAppUsesNonExemptEncryption</key><false/><key>MinimumOSVersion</key><string>12.0</string></dict></plist>"#;
    let v = plist::parse_plist(xml).unwrap();
    assert_eq!(v["CFBundleIdentifier"], "com.x");
    assert_eq!(v["UIBackgroundModes"], json!(["audio"]));
    assert_eq!(v["ITSAppUsesNonExemptEncryption"], false);
    let info = plist::apple_info(&v);
    assert_eq!(info["executable"], "Run");
    assert_eq!(info["min_os"], "12.0");
    assert!(
        plist::parse_plist(b"<plist><dict><key>a</key><string>b</string></dict></plist>").is_ok()
    );
    assert!(plist::parse_plist(b"bplist00garbage").is_err());
}

#[test]
fn extract_rejects_traversal_and_writes_safe_entries() {
    let zip = build_zip(&[
        zip_spec("a/b.txt", b"hello"),
        ZipSpec {
            name: "../evil.txt".into(),
            ..zip_spec("", b"x")
        },
        ZipSpec {
            name: "enc.txt".into(),
            data: b"secret".to_vec(),
            encrypted: true,
            ..zip_spec("", b"")
        },
        ZipSpec {
            name: "sym".into(),
            data: b"target".to_vec(),
            mode: 0o120777,
            ..zip_spec("", b"")
        },
        zip_spec("big.txt", &[b'x'; 4096]),
    ]);
    let dest = tempfile::tempdir().unwrap();
    let limits = extract::ExtractLimits {
        max_entry_bytes: 1024,
        max_total_bytes: 4096,
        max_files: 10,
    };
    let report = extract::extract(
        &reader(&zip),
        Kind::Zip,
        &["*.txt".to_string(), "sym".to_string()],
        dest.path(),
        &limits,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(dest.path().join("a/b.txt")).unwrap(),
        b"hello"
    );
    assert!(!dest.path().join("..").join("evil.txt").exists());
    let written: Vec<&str> = report["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["name"].as_str().unwrap())
        .collect();
    assert_eq!(written, ["a/b.txt"]);
    let rejected: Vec<&str> = report["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(rejected, ["../evil.txt", "enc.txt", "sym", "big.txt"]);
    let reasons: Vec<&str> = report["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["reason"].as_str().unwrap())
        .collect();
    assert!(reasons[0].contains("路径穿越"), "{reasons:?}");
    assert!(reasons[1].contains("加密"), "{reasons:?}");
    assert!(reasons[2].contains("符号链接"), "{reasons:?}");
    assert!(reasons[3].contains("上限"), "{reasons:?}");

    let (bytes, _) = build_asar();
    let dest2 = tempfile::tempdir().unwrap();
    let report = extract::extract(
        &reader(&bytes),
        Kind::Asar,
        &["main.js".to_string()],
        dest2.path(),
        &limits,
    )
    .unwrap();
    assert_eq!(report["written"].as_array().unwrap().len(), 1);
    assert!(
        std::fs::read_to_string(dest2.path().join("main.js"))
            .unwrap()
            .contains("sourceMappingURL")
    );
    let err =
        extract::extract(&reader(&bytes), Kind::Asar, &[], dest2.path(), &limits).unwrap_err();
    assert!(err.contains("patterns"), "{err}");
}

#[test]
fn dotnet_metadata_tables_are_decoded() {
    let meta = build_dotnet_metadata();
    let bytes = build_pe(&PeOpts {
        clr: Some(meta.clone()),
        ..Default::default()
    });
    let r = reader(&bytes);
    let to_off = |rva: u32| Some((rva - 0x1000 + 0x200) as u64);
    let info = dotnet::parse(&r, 0x1000, &to_off).unwrap();
    assert_eq!(info.runtime_version, "v4.0.30319");
    assert_eq!(info.module.as_deref(), Some("Demo.dll"));
    assert_eq!(info.assembly_name.as_deref(), Some("Demo"));
    assert_eq!(info.assembly_version.as_deref(), Some("1.2.3.4"));
    assert!(info.culture.is_none());
    assert_eq!(
        info.target_framework.as_deref(),
        Some(".NETCoreApp,Version=v8.0")
    );
    assert_eq!(info.references.len(), 1);
    assert_eq!(info.references[0].name, "mscorlib");
    assert_eq!(info.references[0].version, "4.0.0.0");
    assert_eq!(info.public_key_token.as_deref(), Some("b77a5c561934e089"));
    assert!(!info.strong_name_signed);
    assert!(info.entry_point_token.is_none());
    assert_eq!(info.type_count, 1);
    assert_eq!(info.streams, ["#~", "#Strings", "#GUID", "#Blob"]);
    assert!(dotnet::parse(&r, 0x9000, &to_off).is_err());
    for cut in 0..meta.len() {
        let bytes = build_pe(&PeOpts {
            clr: Some(meta[..cut].to_vec()),
            ..Default::default()
        });
        let _ = dotnet::parse(&reader(&bytes), 0x1000, &to_off);
    }
}
