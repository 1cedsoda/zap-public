use std::time::Duration;

use crate::suite::report::{Stats, ms, string};

fn us(v: u64) -> Duration {
    Duration::from_micros(v)
}

#[test]
fn stats_of_odd_and_even_counts() {
    assert_eq!(
        Stats::of(&[us(3), us(1), us(2)]),
        Some(Stats {
            median: us(2),
            min: us(1),
            max: us(3)
        })
    );
    assert_eq!(
        Stats::of(&[us(4), us(1), us(2), us(10)]).map(|s| s.median),
        Some(us(3))
    );
    assert_eq!(Stats::of(&[]), None);
}

#[test]
fn milliseconds_keep_microseconds() {
    assert_eq!(ms(us(1_234_567)), "1234.567");
    assert_eq!(ms(us(5)), "0.005");
}

#[test]
fn json_strings_are_escaped() {
    assert_eq!(string("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
}
