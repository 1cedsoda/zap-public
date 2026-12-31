//! Exact text forms of integer geometry and the quoting rules of the output formats.

use zap_base::num::{Angle, Nm};

/// `v` nanometers in millimeters, as short as exact: `1.25`, `-0.0005`, `0`.
pub fn mm(v: Nm) -> String {
    decimal(v.0, 6)
}

/// An angle in degrees, as short as exact: `90`, `22.5`.
pub fn degrees(a: Angle) -> String {
    decimal(a.0, 6)
}

/// `v / 10^scale` in decimal, trailing zeros dropped.
fn decimal(v: i64, scale: u32) -> String {
    let unit = 10u64.pow(scale);
    let a = v.unsigned_abs();
    let sign = if v < 0 { "-" } else { "" };
    let (int, frac) = (a / unit, a % unit);
    if frac == 0 {
        format!("{sign}{int}")
    } else {
        let width = scale as usize;
        format!("{sign}{int}.{}", format!("{frac:0width$}").trim_end_matches('0'))
    }
}

/// A Gerber attribute field: `,`, `*`, `%` and `\` escaped as `\uXXXX` (Gerber 2021.02, 3.4.3), so a
/// net name can hold any character.
pub fn gerber_field(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            ',' | '*' | '%' | '\\' => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// Text for a comment line of a Gerber (`G04 ..*`) or drill file: no `*`, `%` or line breaks.
pub fn comment(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '*' | '%' | '\n' | '\r' => ' ',
            c => c,
        })
        .collect()
}

/// A JSON string literal.
pub fn json_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A CSV field (RFC 4180), always quoted.
pub fn csv(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

#[cfg(test)]
mod tests;
