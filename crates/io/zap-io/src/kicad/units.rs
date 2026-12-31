//! KiCad numbers: millimeters and degrees as decimal text, read exactly into nanometers and
//! microdegrees (rounded half away from zero beyond that), and written back the same way.

use zap_base::num::{Angle, Nm};

#[cfg(test)]
mod tests;

/// A decimal in text scaled by `10^scale` and rounded half away from zero; `None` for anything that is
/// not a plain decimal (KiCad writes no exponents).
fn scaled(text: &str, scale: u32) -> Option<i64> {
    let (negative, digits) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value: i64 = 0;
    for b in int.bytes() {
        value = value.checked_mul(10)?.checked_add(i64::from(b - b'0'))?;
    }
    let mut frac_bytes = frac.bytes();
    for _ in 0..scale {
        let digit = frac_bytes.next().map_or(0, |b| i64::from(b - b'0'));
        value = value.checked_mul(10)?.checked_add(digit)?;
    }
    if frac_bytes.next().is_some_and(|b| b >= b'5') {
        value = value.checked_add(1)?;
    }
    Some(if negative { -value } else { value })
}

/// Millimeters to nanometers.
pub fn parse_nm(text: &str) -> Option<Nm> {
    scaled(text, 6).map(Nm)
}

/// Degrees to an angle.
pub fn parse_angle(text: &str) -> Option<Angle> {
    scaled(text, 6).map(Angle)
}

fn decimal(value: i64, scale: u32) -> String {
    let unit = 10_i64.pow(scale);
    let sign = if value < 0 { "-" } else { "" };
    let abs = value.unsigned_abs();
    let unit = unit.unsigned_abs();
    let int = abs / unit;
    let frac = abs % unit;
    if frac == 0 {
        return format!("{sign}{int}");
    }
    let mut frac = format!("{frac:0width$}", width = scale as usize);
    while frac.ends_with('0') {
        frac.pop();
    }
    format!("{sign}{int}.{frac}")
}

/// Nanometers as KiCad millimeters (`1.27`, `-0.5`, `3`).
pub fn kicad_mm(v: Nm) -> String {
    decimal(v.0, 6)
}

/// An angle as KiCad degrees.
pub fn kicad_deg(a: Angle) -> String {
    decimal(a.0, 6)
}

/// A length as a Zap quantity (`1.27mm`).
pub fn zap_mm(v: Nm) -> String {
    format!("{}mm", decimal(v.0, 6))
}

/// An angle as a Zap quantity (`90deg`).
pub fn zap_deg(a: Angle) -> String {
    format!("{}deg", decimal(a.0, 6))
}
