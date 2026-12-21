mod common;

use common::*;
use zhuye_bin_recon::identify::*;

#[test]
fn sniff_recognizes_common_magics() {
    let cases: Vec<(Vec<u8>, Kind)> = vec![
        (build_elf64(), Kind::Elf),
        (build_pe(&PeOpts::default()), Kind::Pe),
        (build_macho64(1), Kind::Macho),
        (build_fat(), Kind::MachoFat),
        (build_wasm(), Kind::Wasm),
        (build_zip(&[zip_spec("a.txt", b"hi")]), Kind::Zip),
        (build_asar().0, Kind::Asar),
        (b"\x1f\x8b\x08\x00rest".to_vec(), Kind::Gzip),
        (b"BZh9\x31\x41\x59\x26".to_vec(), Kind::Bzip2),
        (b"\xfd7zXZ\x00rest".to_vec(), Kind::Xz),
        (b"SQLite format 3\0".to_vec(), Kind::Sqlite),
        (b"%PDF-1.7".to_vec(), Kind::Pdf),
        (b"dex\n035\0rest".to_vec(), Kind::Dex),
        (build_dos_only(), Kind::DosMz),
        (b"bplist00by".to_vec(), Kind::Bplist),
        (b"\x89PNG\r\n\x1a\n".to_vec(), Kind::Png),
        (
            vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1],
            Kind::Ole,
        ),
        (b"#!/bin/sh\necho hi\n".to_vec(), Kind::Text),
        (
            b":10010000214601360121470136007EFE0922\n".to_vec(),
            Kind::IntelHex,
        ),
        (vec![0u8, 1, 2, 3, 4, 5, 6, 7], Kind::Unknown),
    ];
    for (bytes, want) in cases {
        assert_eq!(
            sniff(&bytes),
            want,
            "head={:02x?}",
            &bytes[..bytes.len().min(8)]
        );
    }
}

#[test]
fn sniff_separates_java_class_from_fat_macho() {
    let mut class = vec![
        0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x34, 0, 0, 0, 0x2E,
    ];
    assert_eq!(sniff(&class), Kind::JavaClass);
    class[7] = 2;
    assert_eq!(sniff(&class), Kind::MachoFat);
}

#[test]
fn classify_uses_extension_when_magic_is_ambiguous() {
    let text = classify(b"{}{}", "package.json");
    assert_eq!(text.kind, Kind::Text);
    let unknown = classify(&[0x10, 0x20, 0x30], "blob.dat");
    assert_eq!(unknown.kind, Kind::Unknown);
    assert!(unknown.confidence == "magic");
    assert!(!unknown.label.is_empty());
    assert_eq!(kind_label(Kind::Pe), "PE 可执行文件（Windows）");
}

#[test]
fn sha256_and_entropy_report() {
    assert_eq!(
        sha256_hex(&reader(b"abc")).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(&reader(b"")).unwrap(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    let zeros = vec![0u8; 64 * 1024];
    let e = entropy_report(&reader(&zeros), 4096).unwrap();
    assert_eq!((e.overall, e.blocks, e.high_blocks), (0.0, 16, 0));
    assert!(e.high_regions.is_empty());

    let mut mixed = vec![0u8; 32 * 1024];
    let mut x: u32 = 12345;
    for _ in 0..(32 * 1024) {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        mixed.push((x >> 24) as u8);
    }
    let e = entropy_report(&reader(&mixed), 4096).unwrap();
    assert_eq!((e.blocks, e.high_blocks), (16, 8));
    assert_eq!(e.high_regions.len(), 1);
    assert_eq!(
        (e.high_regions[0].offset, e.high_regions[0].len),
        (32 * 1024, 32 * 1024)
    );
    assert!(e.overall > 0.5 && e.overall < 7.5, "{}", e.overall);
}

#[test]
fn scan_embedded_reports_inner_signatures_only() {
    let mut buf = vec![0u8; 10];
    buf.extend_from_slice(b"\x1f\x8b\x08\x00payload");
    buf.extend_from_slice(b"\0asm\x01\0\0\0");
    let hits = scan_embedded(&reader(&buf), 50).unwrap();
    let found: Vec<(u64, Kind)> = hits.iter().map(|h| (h.offset, h.kind)).collect();
    assert_eq!(found, vec![(10, Kind::Gzip), (21, Kind::Wasm)]);
    let top: &[u8] = b"\x1f\x8b\x08\x00payload";
    assert!(scan_embedded(&reader(top), 50).unwrap().is_empty());
    let many: Vec<u8> = (0..40)
        .flat_map(|_| b"\0asm\x01\0\0\0".iter().copied())
        .collect();
    assert_eq!(scan_embedded(&reader(&many), 5).unwrap().len(), 5);
}

#[test]
fn scan_embedded_finds_each_signature_exactly_once_across_the_chunk_boundary() {
    // 扫描按 1 MiB 分块、块间保留一小段重叠：跨块、落在重叠区里、紧贴块尾的签名都只能报一次
    const CHUNK: usize = 1 << 20;
    let png = b"\x89PNG\r\n\x1a\n";
    let gzip = b"\x1f\x8b\x08\x00";
    let mut buf = vec![b'.'; 2 * CHUNK];
    buf[CHUNK - 20..CHUNK - 12].copy_from_slice(png);
    buf[CHUNK - 1..CHUNK + 3].copy_from_slice(gzip);
    buf[CHUNK + 10..CHUNK + 18].copy_from_slice(png);
    let hits = scan_embedded(&reader(&buf), 50).unwrap();
    let found: Vec<(u64, Kind)> = hits.iter().map(|h| (h.offset, h.kind)).collect();
    assert_eq!(
        found,
        vec![
            ((CHUNK - 20) as u64, Kind::Png),
            ((CHUNK - 1) as u64, Kind::Gzip),
            ((CHUNK + 10) as u64, Kind::Png),
        ]
    );
}
