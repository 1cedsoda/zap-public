use std::fmt::Debug;

use proptest::prelude::*;

use super::*;
use crate::num::{Bound, Interval, Limits, Nm, Point2, Rational};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn round_trip<T: Encode + Decode + PartialEq + Debug>(value: &T) {
    let bytes = value.encode().to_bytes();
    let item = Cbor::from_bytes(&bytes).unwrap();
    assert_eq!(T::decode(&item).unwrap(), *value);
    assert_eq!(item.to_bytes(), bytes);
}

/// Appendix A of RFC 8949, as far as the ABI has the values.
#[test]
fn rfc_examples() {
    let int = |n: i128| Cbor::Int(Int::from(n));
    let cases = [
        (int(0), "00"),
        (int(23), "17"),
        (int(24), "1818"),
        (int(1000), "1903e8"),
        (int(1_000_000), "1a000f4240"),
        (int(1_000_000_000_000), "1b000000e8d4a51000"),
        (int(18_446_744_073_709_551_615), "1bffffffffffffffff"),
        (int(18_446_744_073_709_551_616), "c249010000000000000000"),
        (int(-18_446_744_073_709_551_616), "3bffffffffffffffff"),
        (int(-18_446_744_073_709_551_617), "c349010000000000000000"),
        (int(-1), "20"),
        (int(-1000), "3903e7"),
        (Cbor::Float(0.0), "f90000"),
        (Cbor::Float(-0.0), "f98000"),
        (Cbor::Float(1.0), "f93c00"),
        (Cbor::Float(1.1), "fb3ff199999999999a"),
        (Cbor::Float(1.5), "f93e00"),
        (Cbor::Float(65504.0), "f97bff"),
        (Cbor::Float(100_000.0), "fa47c35000"),
        (Cbor::Float(f64::from(f32::MAX)), "fa7f7fffff"),
        (Cbor::Float(1.0e300), "fb7e37e43c8800759c"),
        (Cbor::Float(5.960_464_477_539_063e-8), "f90001"),
        (Cbor::Float(0.000_061_035_156_25), "f90400"),
        (Cbor::Float(-4.0), "f9c400"),
        (Cbor::Float(f64::INFINITY), "f97c00"),
        (Cbor::Float(f64::NAN), "f97e00"),
        (Cbor::Float(f64::NEG_INFINITY), "f9fc00"),
        (Cbor::Bool(false), "f4"),
        (Cbor::Bool(true), "f5"),
        (Cbor::Null, "f6"),
        (Cbor::text(""), "60"),
        (Cbor::text("ü"), "62c3bc"),
        (Cbor::Array(vec![]), "80"),
        (
            Cbor::Array(vec![int(1), Cbor::Array(vec![int(2), int(3)])]),
            "8201820203",
        ),
        (Cbor::Map(vec![(int(3), int(4)), (int(1), int(2))]), "a201020304"),
        (
            Cbor::map([("b", Cbor::Array(vec![int(2)])), ("a", int(1))]),
            "a2616101616281 02",
        ),
    ];
    for (item, text) in cases {
        let text = text.replace(' ', "");
        assert_eq!(hex(&item.to_bytes()), text);
        assert_eq!(Cbor::from_bytes(&unhex(&text)).unwrap(), item, "{text}");
    }
}

#[test]
fn shorter_keys_come_first() {
    let item = Cbor::map([("aa", Cbor::Null), ("b", Cbor::Null)]);
    assert_eq!(hex(&item.to_bytes()), "a26162f6626161f6");
}

#[test]
fn malformed_bytes_are_errors() {
    for (text, reason) in [
        ("", "the bytes end within a value"),
        ("18", "the bytes end within a value"),
        ("1817", "a number is not in its shortest form"),
        ("190018", "a number is not in its shortest form"),
        ("1a00000001", "a number is not in its shortest form"),
        ("0000", "more bytes follow the value"),
        ("5f", "a value of indefinite length"),
        ("9fff", "a value of indefinite length"),
        ("1c", "a reserved head"),
        ("4101", "a byte string"),
        ("61ff", "a text is not UTF-8"),
        ("62c3", "the bytes end within a value"),
        // An array that claims 2^64 - 1 elements.
        ("9bffffffffffffffff", "the bytes end within a value"),
        ("7bffffffffffffffff", "the bytes end within a value"),
        ("a2616200616100", "the keys are not sorted"),
        ("a2616100616100", "a key occurs twice"),
        ("f7", "an unknown simple value"),
        ("ff", "an unknown simple value"),
        ("fa3f800000", "a float is not in its shortest form"),
        ("fb3ff0000000000000", "a float is not in its shortest form"),
        ("f97e01", "a float is not in its shortest form"),
        ("c100", "an unknown tag"),
        ("c24101", "a number is not in its shortest form"),
        ("c200", "a big number is not a byte string"),
        ("d81e01", "an exact number is not a pair"),
        ("d81e826161 01", "an exact number of something else"),
    ] {
        let error = Cbor::from_bytes(&unhex(&text.replace(' ', ""))).unwrap_err();
        assert!(
            matches!(error.kind(), AbiErrorKind::Malformed { reason: r, .. } if *r == reason),
            "{text}: {}",
            error.message()
        );
    }
}

#[test]
fn nesting_is_limited() {
    let nested = |n: usize| [vec![0x81; n], vec![0x00]].concat();
    assert!(Cbor::from_bytes(&nested(MAX_DEPTH)).is_ok());
    assert!(Cbor::from_bytes(&nested(MAX_DEPTH + 1)).is_err());
    assert!(Cbor::from_bytes(&nested(1_000_000)).is_err());
}

fn mm(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

/// The encodings that spec section 6.7 spells out.
#[test]
fn encodings_of_the_spec() {
    let third = Bound::Exact(Rational::new(1, 3).unwrap());
    assert_eq!(hex(&third.encode().to_bytes()), "d81e820103");
    assert_eq!(hex(&Bound::from(5i64).encode().to_bytes()), "d81e820501");
    let root = Bound::approx(Interval::new(1.0, 1.5));
    assert_eq!(hex(&root.encode().to_bytes()), "82f93c00f93e00");
    let at_least = Quantity::new([Limits::at_least(1)], None);
    assert_eq!(hex(&at_least.encode().to_bytes()), "8182d81e820101f6");
    let text = |s: &str| hex(&Cbor::text(s).to_bytes());
    assert_eq!(
        hex(&Quantity::point(1).encode().to_bytes()),
        format!(
            "a2{}8182d81e820101d81e820101{}d81e820101",
            text("set"),
            text("nominal")
        )
    );
    assert_eq!(
        Segment::Arc {
            end: mm(1, 0),
            center: mm(0, 0),
            ccw: true
        }
        .encode(),
        Cbor::Array(vec![
            Cbor::text("a"),
            mm(1, 0).encode(),
            mm(0, 0).encode(),
            Cbor::Bool(true)
        ])
    );
}

#[test]
fn plain_values_round_trip() {
    let square = Curve::polyline(&[mm(0, 0), mm(1, 0), mm(1, 1), mm(0, 1)], true).unwrap();
    let region = Region(vec![square]);
    round_trip(&region);
    round_trip(&Solid::All(vec![
        Solid::Cuboid((Nm(0), Nm(0), Nm(0)), (Nm(1), Nm(2), Nm(3))),
        Solid::Extrude(region.clone(), Nm(0), Nm(35_000)),
        Solid::Prism(Along::Y, region.clone(), Nm(-200), Nm(200)),
    ]));
    round_trip(&Quantity::new([Limits::new(1, 2), Limits::at_least(5)], None));
    round_trip(&Quantity::new([], None));
    round_trip(&vec![("a".to_owned(), Some(1i64)), ("b".to_owned(), None)]);
    round_trip(&Variant {
        name: "inner".to_owned(),
        data: VariantData::Positional(vec![1i64.encode()]),
    });
    round_trip(&Variant {
        name: "Enig".to_owned(),
        data: VariantData::None,
    });
    round_trip(
        &Fragment::default()
            .out("f_est", &Quantity::point(2_450_000_000))
            .fact(
                Fact::new("Copper")
                    .named("radiator")
                    .field("net", "feed")
                    .field("shape", &region),
            ),
    );
}

#[test]
fn values_of_another_form_are_errors() {
    let int = |n: i64| n.encode();
    let float = Cbor::Float;
    // Not in lowest terms, no denominator, a single float as an interval, an empty interval, no number.
    for item in [
        Cbor::Rational(2i64.into(), 4i64.into()),
        Cbor::Rational(1i64.into(), 0i64.into()),
        Cbor::Rational(1i64.into(), Int::from(-3i64)),
        Cbor::Array(vec![float(1.0), float(1.0)]),
        Cbor::Array(vec![float(2.0), float(1.0)]),
        Cbor::Array(vec![float(f64::NAN), float(1.0)]),
        Cbor::Array(vec![float(f64::INFINITY), float(f64::NEG_INFINITY)]),
        int(1),
    ] {
        assert!(Bound::decode(&item).is_err(), "{item:?}");
    }
    let (one, two) = (Bound::from(1i64), Bound::from(2i64));
    assert!(Quantity::decode(&vec![(two, two), (one, one)].encode()).is_err());
    assert!(Quantity::decode(&vec![(two, one)].encode()).is_err());
    assert!(u32::decode(&int(-1)).is_err());

    let open = Curve::polyline(&[mm(0, 0), mm(1, 0)], false).unwrap();
    let error = Region::decode(&vec![open.clone()].encode()).unwrap_err();
    assert_eq!(error.message(), "0: expected a closed outline, found an array");
    let gap = Curve { closed: true, ..open };
    assert!(Curve::decode(&gap.encode()).is_err());

    let error = Fragment::decode(&Cbor::map([("outs", Cbor::Null)])).unwrap_err();
    assert_eq!(error.message(), "facts: expected a value, found none");
    let error = Fragment::decode(&Cbor::map([
        ("outs", Cbor::map::<&str>([])),
        ("facts", vec![Cbor::Null].encode()),
    ]))
    .unwrap_err();
    assert_eq!(error.message(), "facts.0: expected a map by name, found nothing");
}

fn item() -> impl Strategy<Value = Cbor> {
    let leaf = prop_oneof![
        Just(Cbor::Null),
        any::<bool>().prop_map(Cbor::Bool),
        any::<i128>().prop_map(|n| Cbor::Int(n.into())),
        any::<f64>().prop_map(Cbor::Float),
        any::<f32>().prop_map(|x| Cbor::Float(x.into())),
        ".{0,8}".prop_map(Cbor::Text),
        (any::<i128>(), any::<i128>()).prop_map(|(a, b)| Cbor::Rational(a.into(), b.into())),
    ];
    leaf.prop_recursive(4, 64, 8, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..8).prop_map(Cbor::Array),
            prop::collection::vec((inner.clone(), inner), 0..8).prop_map(Cbor::Map),
        ]
    })
}

proptest! {
    #[test]
    fn every_item_round_trips(item in item()) {
        let bytes = item.to_bytes();
        prop_assert_eq!(Cbor::from_bytes(&bytes).unwrap().to_bytes(), bytes);
    }

    /// What is accepted is the one encoding of its value; nothing panics.
    #[test]
    fn any_bytes_are_read_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        if let Ok(item) = Cbor::from_bytes(&bytes) {
            prop_assert_eq!(item.to_bytes(), bytes);
        }
    }

    #[test]
    fn whole_numbers_keep_their_value(n in any::<i128>()) {
        prop_assert_eq!(Int::from(n).to_i128(), Some(n));
    }

    #[test]
    fn half_floats_are_exact(half in any::<u16>()) {
        let mut bytes = vec![0xf9];
        bytes.extend(half.to_be_bytes());
        // Every half but the NaNs with a payload is its own shortest form.
        let nan = half & 0x7c00 == 0x7c00 && half & 0x03ff != 0 && half != 0x7e00;
        prop_assert_eq!(Cbor::from_bytes(&bytes).is_ok(), !nan);
    }

    #[test]
    fn numbers_round_trip(num in any::<i64>(), den in 1i64.., lo in any::<f64>(), hi in any::<f64>()) {
        let exact = Bound::Exact(Rational::new(num.into(), den.into()).unwrap());
        prop_assert_eq!(Bound::decode(&exact.encode()).unwrap(), exact);
        let interval = Interval::new(lo.min(hi), lo.max(hi));
        if !interval.is_empty() {
            let bound = Bound::approx(interval);
            prop_assert_eq!(Bound::decode(&bound.encode()).unwrap(), bound);
        }
    }
}
