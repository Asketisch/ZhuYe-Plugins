mod common;

use std::path::Path;

use common::*;
use serde_json::Value;
use zhuye_bin_recon::container::dotnet;
use zhuye_bin_recon::identify::Kind;
use zhuye_bin_recon::native::{self, elf, macho, pe, wasm};
use zhuye_bin_recon::reader::Reader;

#[test]
fn elf64_fixture_is_parsed_with_hardening() {
    let info = elf::parse(&reader(&build_elf64())).unwrap();
    assert_eq!(info.class, "64-bit");
    assert_eq!(info.endian, "little");
    assert_eq!(info.machine, "x86-64");
    assert!(info.typ.contains("DYN"), "{}", info.typ);
    assert_eq!(info.interpreter.as_deref(), Some("/lib/ld.so"));
    assert_eq!(info.needed, ["libc.so.6", "libm.so.6"]);
    assert_eq!(info.soname.as_deref(), Some("demo.so"));
    assert_eq!(info.runpath.as_deref(), Some("/usr/lib"));
    assert_eq!(info.build_id.as_deref(), Some("1122334455667788"));
    assert_eq!(info.notes, ["GNU build-id: 1122334455667788"]);
    let names: Vec<&str> = info.sections.iter().map(|s| s.name.as_str()).collect();
    assert!(
        names.contains(&".text") && names.contains(&".dynamic"),
        "{names:?}"
    );
    assert!(names.contains(&".note.gnu.build-id"));
    assert!(info.segments.iter().any(|s| s.typ == "INTERP"));
    let h = &info.hardening;
    assert!(h.pie && h.nx && h.canary && !h.stripped);
    assert_eq!(h.relro, "full");
    let imports: Vec<&str> = info.imports.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(imports, ["__stack_chk_fail"]);
    let exports: Vec<&str> = info.exports.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(exports, ["main"]);
    assert!(
        info.language_hints.contains(&"rust".to_string()),
        "{:?}",
        info.language_hints
    );
    assert!(info.warnings.is_empty(), "{:?}", info.warnings);
}

#[test]
fn elf32_big_endian_header_and_truncation() {
    let info = elf::parse(&reader(&build_elf32_be_header())).unwrap();
    assert_eq!(info.class, "32-bit");
    assert_eq!(info.endian, "big");
    assert_eq!(info.machine, "PowerPC");
    assert!(info.sections.is_empty());

    let full = build_elf64();
    assert!(elf::parse(&reader(&full[..full.len() - 100])).is_err());
    for cut in [0usize, 3, 8, 60, 100] {
        assert!(elf::parse(&reader(&full[..cut])).is_err(), "cut={cut}");
    }
    // 逐字节截断都不应 panic
    for cut in 0..full.len() {
        let _ = elf::parse(&reader(&full[..cut]));
    }
}

#[test]
fn pe32plus_fixture_is_parsed_with_imports_exports_and_version() {
    let info = pe::parse(&reader(&build_pe(&PeOpts::default()))).unwrap();
    assert_eq!(info.machine, "x86-64");
    assert!(!info.is_dll);
    assert_eq!(info.subsystem, "console");
    assert_eq!(info.image_base, "0x140000000");
    assert_eq!(info.entry_point_rva, "0x1000");
    assert!(info.linker.starts_with("14."), "{}", info.linker);
    assert!(
        info.toolchain_hints.iter().any(|h| h.contains("MSVC")),
        "{:?}",
        info.toolchain_hints
    );
    let dlls: Vec<&str> = info.imports.iter().map(|i| i.dll.as_str()).collect();
    assert_eq!(dlls, ["KERNEL32.dll", "MSVCRT.dll"]);
    assert_eq!(info.imports[0].functions, ["ExitProcess"]);
    assert_eq!(info.imports[1].functions, ["printf"]);
    assert_eq!(info.exports, ["DemoExport"]);
    assert_eq!(info.export_dll_name.as_deref(), Some("DEMO.DLL"));
    assert!(!info.signed);
    assert_eq!(info.pdb_path.as_deref(), Some("C:\\build\\demo.pdb"));
    assert!(info.pdb_guid.as_deref().is_some_and(|g| g.contains('-')));
    assert_eq!(info.version_info["product_version"], "1.2.3.4");
    assert_eq!(info.version_info["file_version"], "1.2.3.4");
    assert_eq!(info.version_info["company_name"], "Demo Inc");
    assert_eq!(info.version_info["original_filename"], "demo.exe");
    let h = &info.hardening;
    assert!(h.aslr && h.high_entropy_va && h.dep_nx && h.cfg);
    assert!(h.wx_sections.is_empty());
    assert!(!info.packed_suspect);
    assert!(info.dotnet.is_none());
    let rich = info.rich_header.as_ref().expect("rich header");
    assert_eq!(rich[0].build, 0x7661);
    assert_eq!(rich[0].count, 5);
    let secs: Vec<&str> = info.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(secs, [".text", ".rdata", ".pdata", ".rsrc"]);
    assert!(
        info.timestamp
            .as_deref()
            .is_some_and(|t| t.starts_with("2023-09"))
    );
}

#[test]
fn pe_without_debug_or_resources_and_truncated_inputs() {
    let info = pe::parse(&reader(&build_pe(&PeOpts {
        pdb: false,
        version: false,
        clr: None,
    })))
    .unwrap();
    assert!(info.pdb_path.is_none());
    assert!(info.version_info.is_null());
    assert_eq!(info.sections.len(), 3);
    assert!(pe::parse(&reader(&build_dos_only())).is_err());
    let full = build_pe(&PeOpts::default());
    for cut in [1usize, 0x40, 0x90, 0x150, 0x200] {
        assert!(pe::parse(&reader(&full[..cut])).is_err(), "cut={cut:x}");
    }
    for cut in 0..full.len() {
        let _ = pe::parse(&reader(&full[..cut]));
    }
}

#[test]
fn pe_with_clr_header_exposes_dotnet_metadata() {
    let bytes = build_pe(&PeOpts {
        clr: Some(build_dotnet_metadata()),
        ..Default::default()
    });
    let info = pe::parse(&reader(&bytes)).unwrap();
    let dn = info.dotnet.as_ref().expect("dotnet");
    assert_eq!(dn.assembly_name.as_deref(), Some("Demo"));
    assert_eq!(dn.assembly_version.as_deref(), Some("1.2.3.4"));
    assert_eq!(
        dn.target_framework.as_deref(),
        Some(".NETCoreApp,Version=v8.0")
    );
    assert_eq!(dn.runtime_version, "v4.0.30319");
    assert_eq!(dn.module.as_deref(), Some("Demo.dll"));
    assert_eq!(dn.references.len(), 1);
    assert_eq!(dn.references[0].name, "mscorlib");
    assert_eq!(dn.references[0].version, "4.0.0.0");
    assert_eq!(dn.public_key_token.as_deref(), Some("b77a5c561934e089"));
    assert!(!dn.strong_name_signed);
    assert!(dn.entry_point_token.is_none());
    assert_eq!(dn.type_count, 1);
    assert!(info.toolchain_hints.iter().any(|h| h == ".NET"));
}

#[test]
fn macho64_fixture_is_parsed_with_signature_and_entitlements() {
    let report = macho::parse(&reader(&build_macho64(7))).unwrap();
    assert!(!report.fat);
    let m = &report.arches[0];
    assert_eq!(m.arch, "x86_64");
    assert_eq!(m.bits, 64);
    assert_eq!(m.filetype, "execute");
    assert_eq!(
        m.uuid.as_deref(),
        Some("07070707-0707-0707-0707-070707070707")
    );
    let names: Vec<&str> = m.dylibs.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(
        names,
        ["/usr/lib/libSystem.B.dylib", "/usr/lib/libz.1.dylib"]
    );
    assert_eq!(m.dylibs[0].kind, "load");
    assert_eq!(m.dylibs[1].kind, "weak");
    assert_eq!(m.dylibs[0].version.as_deref(), Some("1311.0.0"));
    assert_eq!(m.platform.as_deref(), Some("macOS"));
    assert_eq!(m.min_os.as_deref(), Some("10.15.7"));
    assert_eq!(m.sdk.as_deref(), Some("11.0.0"));
    assert_eq!(m.entry.as_deref(), Some("0x1000"));
    assert_eq!(m.imports, ["_printf"]);
    assert_eq!(m.exports, ["_foo"]);
    assert_eq!(m.local_symbols, 1);
    assert!(!m.stripped);
    assert!(m.code_signature.is_some_and(|s| s > 0));
    let ent = m.entitlements.as_ref().expect("entitlements");
    assert_eq!(ent["com.apple.developer.team-identifier"], "ABCDE12345");
    assert_eq!(ent["com.apple.security.network.client"], true);
    assert_eq!(m.rpaths, ["@executable_path/../Frameworks"]);
    assert!(!m.encrypted);
    assert!(m.flags.iter().any(|f| f == "PIE"));
    assert!(m.segments[0].name == "__TEXT" && m.segments[0].sections == 1);
}

#[test]
fn fat_binary_lists_each_slice_and_be32_header_parses() {
    let report = macho::parse(&reader(&build_fat())).unwrap();
    assert!(report.fat);
    assert_eq!(report.arches.len(), 2);
    assert_eq!(
        report.arches[0].uuid.as_deref(),
        Some("01010101-0101-0101-0101-010101010101")
    );
    assert_eq!(
        report.arches[1].uuid.as_deref(),
        Some("02020202-0202-0202-0202-020202020202")
    );
    let m = &macho::parse(&reader(&build_macho32_be_header()))
        .unwrap()
        .arches[0];
    assert_eq!(
        (m.bits, m.endian.as_str(), m.arch.as_str()),
        (32, "big", "PowerPC")
    );

    let full = build_macho64(1);
    for cut in 0..full.len() {
        let _ = macho::parse(&reader(&full[..cut]));
    }
    assert!(macho::parse(&reader(&full[..40])).is_err());
}

#[test]
fn wasm_fixture_and_real_module_are_parsed() {
    let info = wasm::parse(&reader(&build_wasm())).unwrap();
    assert_eq!(info.version, "1.0.0");
    assert_eq!(info.memory.as_deref(), Some("min=1"));
    let imports: Vec<(&str, &str)> = info
        .imports
        .iter()
        .map(|i| (i.name.as_str(), i.kind))
        .collect();
    assert_eq!(imports, [("memory", "memory"), ("fd_write", "func")]);
    assert_eq!(info.imports[1].module, "wasi_snapshot_preview1");
    assert_eq!(info.exports[0].name, "run");
    assert_eq!(info.exports[0].kind, "func");
    assert_eq!(info.functions, 1);
    assert!(info.custom_sections.contains(&"name".to_string()));
    assert!(
        info.producers.iter().any(|p| p == "language: Rust 1.75.0"),
        "{:?}",
        info.producers
    );

    let full = build_wasm();
    for cut in 0..full.len() {
        let _ = wasm::parse(&reader(&full[..cut]));
    }
    assert!(wasm::parse(&reader(&full[..5])).is_err());

    let real = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/plugin-demo/bin/zhuye-demo-tool.wasm");
    let f = std::fs::File::open(&real).unwrap();
    let real = wasm::parse(&Reader::new(f)).unwrap();
    assert_eq!(real.version, "1.0.0");
    assert!(!real.exports.is_empty() || !real.imports.is_empty());
}

#[test]
fn parse_native_dispatches_by_magic_and_parses_the_running_test_executable() {
    for (bytes, kind) in [
        (build_elf64(), Kind::Elf),
        (build_pe(&PeOpts::default()), Kind::Pe),
        (build_macho64(1), Kind::Macho),
        (build_fat(), Kind::MachoFat),
        (build_wasm(), Kind::Wasm),
    ] {
        let (got, info) = native::parse_native(&reader(&bytes)).unwrap();
        assert_eq!(got, kind);
        assert!(info.is_object());
    }
    assert!(native::parse_native(&reader(b"just text")).is_err());

    let exe = std::env::current_exe().unwrap();
    let f = std::fs::File::open(&exe).unwrap();
    let (kind, info): (Kind, Value) = native::parse_native(&Reader::new(f)).unwrap();
    assert!(
        matches!(kind, Kind::Elf | Kind::Pe | Kind::Macho),
        "{kind:?}"
    );
    assert!(
        info.get("warnings").is_some() || info.get("arches").is_some(),
        "{info}"
    );
}

#[test]
fn dotnet_metadata_tables_are_decoded() {
    let bytes = build_pe(&PeOpts {
        clr: Some(build_dotnet_metadata()),
        ..Default::default()
    });
    let r = reader(&bytes);
    let to_off = |rva: u32| Some((rva - 0x1000 + 0x200) as u64);
    let info = dotnet::parse(&r, 0x1000, &to_off).unwrap();
    assert_eq!(info.runtime_version, "v4.0.30319");
    assert_eq!(info.module.as_deref(), Some("Demo.dll"));
    assert_eq!(info.streams, ["#~", "#Strings", "#GUID", "#Blob"]);
    assert!(dotnet::parse(&r, 0x9000, &to_off).is_err());
    let meta = build_dotnet_metadata();
    for cut in 0..meta.len() {
        let bytes = build_pe(&PeOpts {
            clr: Some(meta[..cut].to_vec()),
            ..Default::default()
        });
        let _ = dotnet::parse(&reader(&bytes), 0x1000, &to_off);
    }
}
