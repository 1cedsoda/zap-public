//! Parsing a reviewer's typed value (`3.3V`, `600mA`, `-40..85C`) into a [`Value`].

use zs_model::{Unit, Value};

/// Longest symbols first, so `Hz` is not read as `H` with a stray `z`.
const UNITS: [(&str, Unit); 17] = [
    ("degC", Unit::Celsius),
    ("ohm", Unit::Ohm),
    ("Ohm", Unit::Ohm),
    ("°C", Unit::Celsius),
    ("Hz", Unit::Hertz),
    ("dB", Unit::Decibel),
    ("Ω", Unit::Ohm),
    ("%", Unit::Percent),
    ("V", Unit::Volt),
    ("A", Unit::Ampere),
    ("F", Unit::Farad),
    ("H", Unit::Henry),
    ("W", Unit::Watt),
    ("C", Unit::Celsius),
    ("R", Unit::Ohm),
    ("m", Unit::Metre),
    ("s", Unit::Second),
];

/// A number as written, its SI prefix exponent, its unit, and whether it is a plain integer.
type Num = (f64, i32, Option<Unit>, bool);

fn prefix_exponent(p: &str) -> Option<i32> {
    Some(match p {
        "p" => -12,
        "n" => -9,
        "u" | "µ" | "μ" => -6,
        "m" => -3,
        "k" | "K" => 3,
        "M" => 6,
        "G" => 9,
        _ => return None,
    })
}

fn scale(n: f64, exp: i32) -> f64 {
    // Dividing keeps `600m` at exactly 0.6; multiplying by 1e-3 does not.
    if exp < 0 {
        n / 10f64.powi(-exp)
    } else {
        n * 10f64.powi(exp)
    }
}

fn suffix(s: &str) -> Option<(i32, Option<Unit>)> {
    if s.is_empty() {
        return Some((0, None));
    }
    if let Some((_, unit)) = UNITS.iter().find(|(sym, _)| *sym == s) {
        return Some((0, Some(*unit)));
    }
    for (sym, unit) in UNITS {
        if let Some(p) = s.strip_suffix(sym)
            && !matches!(unit, Unit::Celsius | Unit::Percent | Unit::Decibel)
            && let Some(exp) = prefix_exponent(p)
        {
            return Some((exp, Some(unit)));
        }
    }
    prefix_exponent(s).map(|exp| (exp, None))
}

fn number(s: &str) -> Option<Num> {
    let s = s.trim();
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let digits_start = i;
    let mut integer = true;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
        if b[i] == b'.' {
            integer = false;
        }
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    if i + 1 < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if b[j] == b'-' || b[j] == b'+' {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
            integer = false;
        }
    }
    let n: f64 = s[..i].parse().ok()?;
    let (exp, unit) = suffix(s[i..].trim())?;
    Some((n, exp, unit, integer && exp == 0 && unit.is_none()))
}

fn range(a: &str, b: &str) -> Option<Value> {
    let side = |s: &str| {
        if s.trim().is_empty() {
            Some(None)
        } else {
            number(s).map(Some)
        }
    };
    let (lo, hi): (Option<Num>, Option<Num>) = (side(a)?, side(b)?);
    if lo.is_none() && hi.is_none() {
        return None;
    }
    let unit_of = |x: Option<Num>| x.and_then(|(_, _, u, _)| u);
    let unit = match (unit_of(lo), unit_of(hi)) {
        (Some(x), Some(y)) if x != y => return None,
        (x, y) => x.or(y),
    };
    // `1..2mA` means 1 mA to 2 mA: a bare side takes the other side's prefix.
    let exp_of = |x: Option<Num>| x.filter(|(_, _, u, _)| u.is_some()).map(|(_, e, _, _)| e);
    let shared = exp_of(hi).or(exp_of(lo)).unwrap_or(0);
    let value =
        |x: Option<Num>| x.map(|(n, e, u, _)| scale(n, if u.is_none() && e == 0 { shared } else { e }));
    Some(Value::Range {
        min: value(lo),
        max: value(hi),
        unit: unit.unwrap_or(Unit::One),
    })
}

pub fn parse_value(s: &str) -> Value {
    let t = s.trim();
    match t.to_ascii_lowercase().as_str() {
        "true" => return Value::Bool { value: true },
        "false" => return Value::Bool { value: false },
        _ => {}
    }
    if let Some((a, b)) = t.split_once("..")
        && let Some(v) = range(a, b)
    {
        return v;
    }
    match number(t) {
        Some((n, _, _, true)) if n.fract() == 0.0 && n.abs() < 9e15 => Value::Int { value: n as i64 },
        Some((n, exp, unit, _)) => Value::qty(scale(n, exp), unit.unwrap_or(Unit::One)),
        None => Value::text(t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qty(v: &Value) -> (f64, Unit) {
        match v {
            Value::Quantity { value, unit } => (*value, *unit),
            other => panic!("not a quantity: {other:?}"),
        }
    }

    #[test]
    fn quantities() {
        assert_eq!(qty(&parse_value("3.3V")), (3.3, Unit::Volt));
        assert_eq!(qty(&parse_value("600mA")), (0.6, Unit::Ampere));
        assert_eq!(qty(&parse_value("100 nF")), (1e-7, Unit::Farad));
        assert_eq!(qty(&parse_value("1.5MHz")), (1.5e6, Unit::Hertz));
        assert_eq!(qty(&parse_value("10kΩ")), (1e4, Unit::Ohm));
        assert_eq!(qty(&parse_value("85°C")), (85.0, Unit::Celsius));
        assert_eq!(qty(&parse_value("2.5mm")), (0.0025, Unit::Metre));
        assert_eq!(qty(&parse_value("1e-3s")), (0.001, Unit::Second));
    }

    #[test]
    fn ranges() {
        assert_eq!(
            parse_value("-40..85C"),
            Value::Range {
                min: Some(-40.0),
                max: Some(85.0),
                unit: Unit::Celsius
            }
        );
        assert_eq!(
            parse_value("1..2mA"),
            Value::Range {
                min: Some(0.001),
                max: Some(0.002),
                unit: Unit::Ampere
            }
        );
        assert_eq!(
            parse_value("..6V"),
            Value::Range {
                min: None,
                max: Some(6.0),
                unit: Unit::Volt
            }
        );
    }

    #[test]
    fn other_values() {
        assert_eq!(parse_value("8"), Value::Int { value: 8 });
        assert_eq!(parse_value("true"), Value::Bool { value: true });
        assert_eq!(parse_value("SOT-23-5"), Value::text("SOT-23-5"));
        assert_eq!(parse_value("3.3V..5Hz"), Value::text("3.3V..5Hz"));
        assert_eq!(parse_value("5 pins"), Value::text("5 pins"));
    }
}
