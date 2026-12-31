//! Numbers and units as datasheets write them: a unit column (`mA`, `°C`), a value with its unit
//! (`6.5V`), ranges (`-65 to +150`). Same style as `zs-connect`'s distributor parser, which this crate
//! must not depend on. Anything not clearly a quantity yields `None`, never a guess.

use regex::Regex;
use std::sync::OnceLock;
use zs_model::{Condition, Unit, Value};

fn base_unit(s: &str) -> Option<Unit> {
    Some(match s {
        "V" | "Vrms" | "VRMS" | "Vdc" | "VDC" | "Vpp" | "VPP" => Unit::Volt,
        "A" => Unit::Ampere,
        "Ω" | "ohm" | "Ohm" | "OHM" | "ohms" => Unit::Ohm,
        "F" => Unit::Farad,
        "H" => Unit::Henry,
        "Hz" | "HZ" => Unit::Hertz,
        "W" => Unit::Watt,
        "°C" | "℃" | "ºC" | "oC" | "degC" => Unit::Celsius,
        "dB" => Unit::Decibel,
        "%" => Unit::Percent,
        "s" => Unit::Second,
        "m" => Unit::Metre,
        _ => return None,
    })
}

fn prefix(c: char) -> Option<f64> {
    Some(match c {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'µ' | 'μ' => 1e-6,
        'm' => 1e-3,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => return None,
    })
}

/// A unit as written (`mA`, `°C`, `kΩ`, `mm`) as the factor to the base unit and the unit.
pub fn unit_text(s: &str) -> Option<(f64, Unit)> {
    let t: String = s
        .trim()
        .trim_matches(|c| matches!(c, '(' | ')' | '[' | ']'))
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if t.is_empty() {
        return None;
    }
    if let Some(u) = base_unit(&t) {
        return Some((1.0, u));
    }
    let mut chars = t.chars();
    let scale = prefix(chars.next()?)?;
    let u = base_unit(chars.as_str())?;
    Some((scale, u))
}

/// A plain number with `+`, ASCII or Unicode minus.
pub fn number(s: &str) -> Option<f64> {
    let t = s.trim().replace(['−', '–'], "-");
    t.trim_start_matches('+').parse().ok()
}

/// A number found in a text, with the unit written right after it when there is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Num {
    pub value: f64,
    pub unit: Option<(f64, Unit)>,
}

/// All numbers in a text cell, in order. Digits inside words (`VIN2`, `AP2112`) are not numbers; a sign
/// right after a digit is a separator (`2.5-6.0`).
pub fn numbers(text: &str) -> Vec<Num> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"([+\-−–]?)(\d+(?:\.\d+)?)(?:\s?([µμa-zA-Z°℃ºΩ%]+))?").expect("valid regex")
    });
    // `- 55 to + 150`: a sign set apart from its digits, unless a number before makes it a dash.
    static SPACED: OnceLock<Regex> = OnceLock::new();
    let spaced =
        SPACED.get_or_init(|| Regex::new(r"(^|[^\d.\s])(\s*)([+\-−–])\s+(\d)").expect("valid regex"));
    // `- 0.3 V – 6.0 V`: after a value with its unit it is one too.
    static VALUE: OnceLock<Regex> = OnceLock::new();
    let value = VALUE.get_or_init(|| Regex::new(r"\d\s?[µμa-zA-Z°℃ºΩ%]{1,3}\s*$").expect("valid regex"));
    let joined = spaced.replace_all(text, |c: &regex::Captures| {
        let end = c.get(3).map_or(0, |m| m.start());
        let sign = if value.is_match(&text[..end]) { "~ " } else { &c[3] };
        format!("{}{}{sign}{}", &c[1], &c[2], &c[4])
    });
    let text: &str = &joined;
    let mut out = Vec::new();
    for c in re.captures_iter(text) {
        let (Some(all), Some(digits)) = (c.get(0), c.get(2)) else {
            continue;
        };
        let before = text[..all.start()].chars().next_back();
        let sign = c.get(1).map_or("", |m| m.as_str());
        let separator = !sign.is_empty() && before.is_some_and(|b| b.is_ascii_digit());
        // `VSS+9.0`, `GND-0.3`: an offset from ground is the voltage itself.
        let grounded = !sign.is_empty() && {
            let head = text[..all.start()].to_uppercase();
            head.ends_with("VSS") || head.ends_with("GND")
        };
        if !separator && !grounded && before.is_some_and(|b| b.is_alphanumeric() || b == '.') {
            continue;
        }
        let negative = matches!(sign, "-" | "−" | "–") && !separator;
        let Ok(v) = digits.as_str().parse::<f64>() else {
            continue;
        };
        out.push(Num {
            value: if negative { -v } else { v },
            unit: c.get(3).and_then(|m| unit_text(m.as_str())),
        });
    }
    out
}

/// One quantity like `600mA` or `6.5 V`.
pub fn quantity(text: &str) -> Option<(f64, Unit)> {
    let t = text.trim();
    let split = t.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | '−' | '–')))?;
    let n = number(&t[..split])?;
    let (scale, u) = unit_text(&t[split..])?;
    Some((n * scale, u))
}

/// A value with its conditions: `250mV@(600mA)`, `-40℃~+85℃`, `-40°C to +85°C`, `±1%`.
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
    let range = main.split_once('~').or_else(|| main.split_once(" to "));
    if let Some((a, b)) = range {
        let (hi, uh) = quantity(b)?;
        let (lo, ul) = quantity(a).or_else(|| number(a).map(|n| (n * unit_scale(b), uh)))?;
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

fn unit_scale(q: &str) -> f64 {
    let t = q.trim();
    t.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | '−' | '–')))
        .and_then(|i| unit_text(&t[i..]))
        .map_or(1.0, |(s, _)| s)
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
    fn units_and_numbers() {
        assert_eq!(unit_text("mA"), Some((1e-3, Unit::Ampere)));
        assert_eq!(unit_text("°C"), Some((1.0, Unit::Celsius)));
        assert_eq!(unit_text("mm"), Some((1e-3, Unit::Metre)));
        assert_eq!(unit_text("°C/W"), None);
        let n = numbers("-65 to +150");
        assert_eq!(n.iter().map(|x| x.value).collect::<Vec<_>>(), vec![-65.0, 150.0]);
        assert_eq!(numbers("6.5V")[0].unit, Some((1.0, Unit::Volt)));
        assert!(numbers("AP2112 VIN2").is_empty());
        let values = |t: &str| numbers(t).iter().map(|n| n.value).collect::<Vec<_>>();
        assert_eq!(values("- 0.3 V – 6.0 V"), [-0.3, 6.0]);
        assert_eq!(values("- 55 to + 150"), [-55.0, 150.0]);
        assert_eq!(values("VDD - 0.3"), [-0.3]);
        assert_eq!(
            numbers("2.5-6.0").iter().map(|x| x.value).collect::<Vec<_>>(),
            vec![2.5, 6.0]
        );
        assert_eq!(numbers("−40")[0].value, -40.0);
        let (v, _) = parse("-40°C to +85°C").unwrap();
        assert_eq!(
            v,
            Value::Range {
                min: Some(-40.0),
                max: Some(85.0),
                unit: Unit::Celsius
            }
        );
        let (v, c) = parse("250mV@(600mA)").unwrap();
        assert_eq!(v, Value::qty(0.25, Unit::Volt));
        assert_eq!(c[0].name, "current");
    }
}
