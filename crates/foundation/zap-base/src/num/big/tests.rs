use super::*;

#[test]
fn arithmetic_matches_u128() {
    let a = Big::from_u128(0xffff_ffff_ffff_ffff);
    let b = Big::from_u128(0x1_0000_0001);
    assert_eq!(a.mul(&b), Big::from_u128(0xffff_ffff_ffff_ffff * 0x1_0000_0001));
    assert_eq!(a.add(&b), Big::from_u128(0xffff_ffff_ffff_ffff + 0x1_0000_0001));
    assert_eq!(a.sub(&b), Big::from_u128(0xffff_ffff_ffff_ffff - 0x1_0000_0001));
    assert_eq!(b.shl(33), Big::from_u128(0x1_0000_0001 << 33));
    assert_eq!(Big::pow10(20), Big::from_u128(10u128.pow(20)));
    assert_eq!(Big::from_u128(5).cmp_big(&Big::from_u128(7)), Ordering::Less);
}

#[test]
fn decimal_against_float() {
    assert_eq!(cmp_decimal_with_f64(5, 1, 0.5), Ordering::Equal);
    assert_eq!(cmp_decimal_with_f64(1, 1, 0.1), Ordering::Less);
    assert_eq!(cmp_decimal_with_f64(3, 1, 0.3), Ordering::Greater);
    assert_eq!(cmp_decimal_with_f64(1024, 0, 1024.0), Ordering::Equal);
    assert_eq!(cmp_decimal_with_f64(1, 0, 1e-300), Ordering::Greater);
}

/// Decimal digits (most significant first) of a Big, by repeated long division of the limbs by 10: an
/// algorithm independent of `mul`, `shl` and `pow10`, so it can check them beyond 128 bits.
fn big_to_decimal(b: &Big) -> String {
    let mut limbs = b.limbs.clone();
    let mut digits = Vec::new();
    while limbs.iter().any(|l| *l != 0) {
        let mut rem: u64 = 0;
        for limb in limbs.iter_mut().rev() {
            let cur = (rem << 32) | u64::from(*limb);
            *limb = (cur / 10) as u32;
            rem = cur % 10;
        }
        digits.push(b'0' + rem as u8);
    }
    if digits.is_empty() {
        return "0".to_owned();
    }
    digits.reverse();
    String::from_utf8(digits).unwrap_or_default()
}

/// Schoolbook multiplication of decimal strings.
fn dec_mul(a: &str, b: &str) -> String {
    let (a, b): (Vec<u32>, Vec<u32>) = (
        a.bytes().rev().map(|c| u32::from(c - b'0')).collect(),
        b.bytes().rev().map(|c| u32::from(c - b'0')).collect(),
    );
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            out[i + j] += x * y;
        }
    }
    let mut carry = 0;
    for d in out.iter_mut() {
        let t = *d + carry;
        *d = t % 10;
        carry = t / 10;
    }
    while out.len() > 1 && out.last() == Some(&0) {
        out.pop();
    }
    out.iter().rev().map(|d| char::from(b'0' + *d as u8)).collect()
}

proptest::proptest! {
    #[test]
    fn mul_matches_schoolbook(a: u128, b: u128, c: u128) {
        let ab = Big::from_u128(a).mul(&Big::from_u128(b));
        let expected = dec_mul(&a.to_string(), &b.to_string());
        proptest::prop_assert_eq!(big_to_decimal(&ab), expected.clone());
        let abc = ab.mul(&Big::from_u128(c));
        proptest::prop_assert_eq!(big_to_decimal(&abc), dec_mul(&expected, &c.to_string()));
    }

    #[test]
    fn shl_and_pow10_match_schoolbook(a: u128, bits in 0u32..200, k in 0u32..60) {
        let mut two_pow = "1".to_owned();
        for _ in 0..bits {
            two_pow = dec_mul(&two_pow, "2");
        }
        proptest::prop_assert_eq!(
            big_to_decimal(&Big::from_u128(a).shl(bits)),
            dec_mul(&a.to_string(), &two_pow)
        );
        proptest::prop_assert_eq!(big_to_decimal(&Big::pow10(k)), format!("1{}", "0".repeat(k as usize)));
    }
}
