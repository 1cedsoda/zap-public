//! Parse the value strings distributors and datasheets write: `600mA`, `250mV@(600mA)`, `10kΩ`, `±1%`,
//! `-40℃~+85℃@(Ta)`, `1/16W`, `100nF`, `4.7uH`. Returns `None` for anything not clearly a quantity; the
//! text is kept as a text claim then, never guessed.

use regex::Regex;
use std::sync::OnceLock;
use zs_model::{Condition, Unit, Value};

fn unit_of(s: &str) -> Option<Unit> {
    Some(match s {
        "V" => Unit::Volt,
        "A" => Unit::Ampere,
        "Ω" | "ohm" | "Ohm" | "OHM" | "R" => Unit::Ohm,
        "F" => Unit::Farad,
        "H" => Unit::Henry,
        "Hz" | "HZ" => Unit::Hertz,
        "W" => Unit::Watt,
        "℃" | "°C" | "C" => Unit::Celsius,
        "dB" => Unit::Decibel,
        "%" => Unit::Percent,
        "s" => Unit::Second,
        "m" => Unit::Metre,
        "Vrms" => Unit::Volt,
        _ => return None,
    })
}

fn prefix(p: &str) -> Option<f64> {
    Some(match p {
        "" => 1.0,
        "p" => 1e-12,
        "n" => 1e-9,
        "u" | "µ" | "μ" => 1e-6,
        "m" => 1e-3,
        "k" | "K" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        _ => return None,
    })
}

fn quantity_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([+-±]?\d+(?:\.\d+)?(?:/\d+)?)\s*(p|n|u|µ|μ|m|k|K|M|G)?(Vrms|V|A|Ω|ohm|Ohm|F|H|Hz|W|℃|°C|dB|%|s)$")
            .expect("regex")
    })
}

/// One quantity like `600mA`.
pub fn quantity(text: &str) -> Option<(f64, Unit)> {
    let t = text.trim();
    let c = quantity_re().captures(t)?;
    let num = c[1].trim_start_matches('±').trim_start_matches('+');
    let n: f64 = match num.split_once('/') {
        Some((a, b)) => a.parse::<f64>().ok()? / b.parse::<f64>().ok()?,
        None => num.parse().ok()?,
    };
    let p = prefix(c.get(2).map_or("", |m| m.as_str()))?;
    let u = unit_of(&c[3])?;
    // `m` before `s` or alone is ambiguous with metre; quantities here never use metres.
    Some((n * p, u))
}

/// A value with its conditions: `250mV@(600mA)` is 0.25 V under `current = 0.6 A`.
pub fn parse(text: &str) -> Option<(Value, Vec<Condition>)> {
    let t = text.trim();
    let (main, cond) = match t.split_once('@') {
        Some((a, b)) => (
            a.trim(),
            Some(b.trim().trim_start_matches('(').trim_end_matches(')')),
        ),
        None => (t, None),
    };
    let mut conditions = Vec::new();
    if let Some(c) = cond {
        match quantity(c) {
            Some((v, u)) => conditions.push(Condition {
                name: condition_name(u).into(),
                value: Value::qty(v, u),
            }),
            None => conditions.push(Condition {
                name: "at".into(),
                value: Value::text(c),
            }),
        }
    }
    if let Some((a, b)) = main.split_once('~') {
        let (lo, ul) = quantity(a)?;
        let (hi, uh) = quantity(b)?;
        if ul != uh {
            return None;
        }
        return Some((
            Value::Range {
                min: Some(lo),
                max: Some(hi),
                unit: ul,
            },
            conditions,
        ));
    }
    if let Some(rest) = main.strip_prefix('±') {
        let (v, u) = quantity(rest)?;
        return Some((
            Value::Range {
                min: Some(-v),
                max: Some(v),
                unit: u,
            },
            conditions,
        ));
    }
    let (v, u) = quantity(main)?;
    Some((Value::qty(v, u), conditions))
}

fn condition_name(u: Unit) -> &'static str {
    match u {
        Unit::Ampere => "current",
        Unit::Volt => "voltage",
        Unit::Hertz => "frequency",
        Unit::Celsius => "temperature",
        _ => "at",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributor_strings() {
        assert_eq!(quantity("600mA"), Some((0.6, Unit::Ampere)));
        assert_eq!(quantity("10kΩ"), Some((10_000.0, Unit::Ohm)));
        let (v, _) = quantity("1/16W").unwrap();
        assert!((v - 0.0625).abs() < 1e-12);
        let (v, c) = parse("250mV@(600mA)").unwrap();
        assert_eq!(v, Value::qty(0.25, Unit::Volt));
        assert_eq!(c[0].name, "current");
        let (v, c) = parse("-40℃~+85℃@(Ta)").unwrap();
        assert_eq!(
            v,
            Value::Range {
                min: Some(-40.0),
                max: Some(85.0),
                unit: Unit::Celsius
            }
        );
        assert_eq!(c[0].value, Value::text("Ta"));
        assert_eq!(
            parse("±1%").unwrap().0,
            Value::Range {
                min: Some(-1.0),
                max: Some(1.0),
                unit: Unit::Percent
            }
        );
        assert!(parse("Fixed").is_none());
        let (v, _) = parse("100nF").unwrap();
        assert!((v.as_f64().unwrap() - 1e-7).abs() < 1e-18);
    }
}
