use super::*;

#[test]
fn crc_matches_the_standard_check_value() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn archive_layout_is_fixed() {
    let a = zip([("a.txt", b"hello".as_slice()), ("b/c.txt", b"".as_slice())]).unwrap();
    let b = zip([("a.txt", b"hello".as_slice()), ("b/c.txt", b"".as_slice())]).unwrap();
    assert_eq!(a, b);
    assert_eq!(&a[..4], b"PK\x03\x04");
    // Two local headers (30 + name + data), two central entries (46 + name), the end record (22).
    assert_eq!(a.len(), (30 + 5 + 5) + (30 + 7) + (46 + 5) + (46 + 7) + 22);
    let end = &a[a.len() - 22..];
    assert_eq!(&end[..4], b"PK\x05\x06");
    assert_eq!(u16::from_le_bytes([end[10], end[11]]), 2);
}
