use super::{fnv1a64, hash_ref};

#[test]
fn known_vectors() {
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

#[test]
fn reference_form() {
    assert_eq!(hash_ref(""), "hash:cbf29ce484222325");
}
