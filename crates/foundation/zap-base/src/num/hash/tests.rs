use super::{Fnv1a64, fnv1a64, fnv1a64_parts};

#[test]
fn reference_vectors() {
    // Published FNV-1a 64 test vectors; these values are a stored-format contract.
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

#[test]
fn incremental_equals_one_shot() {
    let mut h = Fnv1a64::new();
    h.write(b"foo").write(b"bar");
    assert_eq!(h.finish(), fnv1a64(b"foobar"));
    let mut t = Fnv1a64::new();
    t.byte(b'b').i64(-1);
    let mut bytes = vec![b'b'];
    bytes.extend_from_slice(&(-1i64).to_le_bytes());
    assert_eq!(t.finish(), fnv1a64(&bytes));
}

#[test]
fn parts_are_separated() {
    let a = fnv1a64_parts([b"ab".as_slice(), b"c".as_slice()]);
    let b = fnv1a64_parts([b"a".as_slice(), b"bc".as_slice()]);
    assert_ne!(a, b);
    assert_eq!(fnv1a64_parts([b"ab".as_slice()]), fnv1a64(b"ab\xff"));
}

#[test]
fn std_hasher_matches_one_shot() {
    use core::hash::Hasher;
    let mut h = Fnv1a64::new();
    Hasher::write(&mut h, b"foo");
    Hasher::write(&mut h, b"bar");
    assert_eq!(Hasher::finish(&h), fnv1a64(b"foobar"));
}
