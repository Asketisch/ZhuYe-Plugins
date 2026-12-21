mod common;

use common::*;
use zhuye_bin_recon::reader::{Bytes, Reader, for_each_chunk};

#[test]
fn bytes_helpers_are_bounds_checked_and_endian_aware() {
    let b = [0x12u8, 0x34, 0xAB, 0xCD, 0xEF, 0x01, 0x02, 0x03, 0x04];
    assert_eq!(Bytes::le(&b).u16(0).unwrap(), 0x3412);
    assert_eq!(Bytes::be(&b).u16(0).unwrap(), 0x1234);
    assert_eq!(Bytes::le(&b).u32(1).unwrap(), 0xEFCD_AB34);
    assert_eq!(Bytes::be(&b).u64(0).unwrap(), 0x1234_ABCD_EF01_0203);
    assert_eq!(Bytes::le(&b).i32(0).unwrap(), 0xCDAB_3412u32 as i32);
    assert_eq!(Bytes::be(&b).len(), 9);
    assert!(!Bytes::be(&b).is_empty());
    assert!(Bytes::le(&b).u32(2).is_ok());
    assert!(Bytes::le(&b).u32(usize::MAX).unwrap_err().contains("溢出"));
    assert!(Bytes::le(&b).u32(6).unwrap_err().contains("越界"));
    assert_eq!(Bytes::le(b"abc\0def\0").cstr_at(4).unwrap(), "def");
    assert_eq!(Bytes::le(b"abc\0def\0").cstr_at(8).unwrap(), "");
    assert!(Bytes::le(b"abc\0def\0").cstr_at(9).is_err());
}

#[test]
fn reader_rejects_out_of_range_and_matches_file_reads() {
    let data = b"hello world".to_vec();
    let r = reader(&data);
    assert_eq!(r.size(), 11);
    assert_eq!(r.read_exact(0, 5).unwrap(), b"hello");
    assert_eq!(r.read_up_to(6, 100).unwrap(), b"world");
    assert_eq!(r.read_up_to(11, 4).unwrap(), b"");
    assert!(r.read_exact(6, 6).unwrap_err().contains("越界"));
    assert!(r.read_exact(u64::MAX, 1).unwrap_err().contains("越界"));

    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.bin");
    std::fs::write(&p, &data).unwrap();
    let f = std::fs::File::open(&p).unwrap();
    let fr = Reader::new(f);
    assert_eq!(fr.size(), 11);
    assert_eq!(fr.read_exact(6, 5).unwrap(), b"world");
    assert!(fr.read_exact(0, 12).is_err());

    let mut total = 0usize;
    let mut calls = 0usize;
    for_each_chunk(&reader(&data), 4, |_, c| {
        total += c.len();
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!((total, calls), (11, 3));
}
