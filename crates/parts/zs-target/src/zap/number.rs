//! Numbers in SI base units as literals of the language: `0.6 A` is `600mA`.

/// The dimension of `std::units` for a unit we store; `None` where the language has none.
pub fn dimension(unit: &str) -> Option<&'static str> {
    Some(match unit {
        "V" => "Voltage",
        "A" => "Current",
        "Ω" => "Resistance",
        "F" => "Capacitance",
        "H" => "Inductance",
        "Hz" => "Frequency",
        "W" => "Wattage",
        "s" => "Time",
        _ => return None,
    })
}

const PREFIXES: [(i32, &str); 8] = [
    (-15, "f"),
    (-12, "p"),
    (-9, "n"),
    (-6, "µ"),
    (-3, "m"),
    (0, ""),
    (3, "k"),
    (6, "M"),
];

/// `value` with the prefix that leaves one to three digits before the point. Ten digits are kept: a product of two stored
/// numbers has noise behind them.
pub fn quantity(value: f64, unit: &str) -> Option<String> {
    dimension(unit)?;
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some(format!("0{unit}"));
    }
    let text = format!("{:.9e}", value.abs());
    let (mantissa, exponent) = text.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let (power, prefix) = match PREFIXES.iter().rev().find(|(p, _)| *p <= exponent) {
        Some(found) => *found,
        None => PREFIXES[0],
    };
    // Where the point stands in `digits`.
    let point = exponent - power + 1;
    let number = match usize::try_from(point) {
        Ok(point) if point > 0 && point >= digits.len() => format!("{digits:0<point$}"),
        Ok(point) if point > 0 => format!("{}.{}", &digits[..point], &digits[point..]),
        _ => format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize)),
    };
    let sign = if value < 0.0 { "-" } else { "" };
    Some(format!("{sign}{number}{prefix}{unit}"))
}
