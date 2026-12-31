use super::*;

#[test]
fn sha256_and_hex_round_trip() {
    let empty = ContentHash::of(b"");
    assert_eq!(
        empty.to_string(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(ContentHash::parse_hex(&empty.to_string()).unwrap(), empty);
    assert_ne!(ContentHash::of(b"a"), empty);
    for bad in ["", "e3b0", "E".repeat(64).as_str(), "g".repeat(64).as_str()] {
        assert_eq!(ContentHash::parse_hex(bad).unwrap_err().code(), "world.hash");
    }
}
