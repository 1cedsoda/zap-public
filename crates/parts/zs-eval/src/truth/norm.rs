//! One spelling for what a page can print in several ways, so that neither the text check nor the
//! comparison of two labellers trips over glyphs. `data/truth/GUIDELINE.md`, "Not a difference", is the
//! contract: an allowance made here has to stand there.

use regex::Regex;
use std::sync::OnceLock;

/// Glyph variants as one character, without white space. Case and overbars stay: they are printed.
pub fn fold(text: &str) -> String {
    static SUB: OnceLock<Regex> = OnceLock::new();
    // `V_{CC}` and `V^{+}`: the guideline writes subscripts inline.
    let sub = SUB.get_or_init(|| Regex::new(r"[_^]\{([^}]*)\}").expect("valid regex"));
    let mut out = String::with_capacity(text.len());
    for c in sub.replace_all(text, "$1").chars() {
        match c {
            c if c.is_whitespace() || c.is_control() => {}
            // Text layers write an overbar as a macron after each letter; the labels write `~{X}`.
            '\u{af}' => {}
            '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{feff}' | '\u{305}' | '\u{304}' => {}
            '‐' | '‑' | '‒' | '–' | '—' | '―' | '−' | '﹣' | '－' => out.push('-'),
            'µ' | 'μ' => out.push('u'),
            '\u{2126}' => out.push('Ω'),
            'º' | '˚' | '゜' => out.push('°'),
            '℃' => out.push_str("°C"),
            '×' | '✕' => out.push('x'),
            '±' => out.push_str("+/-"),
            '≤' | '≦' => out.push_str("<="),
            '≥' | '≧' => out.push_str(">="),
            '’' | '‘' | '′' | '`' => out.push('\''),
            '“' | '”' | '″' => out.push('"'),
            '…' => out.push_str("..."),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬀ' => out.push_str("ff"),
            '·' | '•' | '∙' | '⋅' => out.push('·'),
            '⁰' => out.push('0'),
            '¹' => out.push('1'),
            '²' => out.push('2'),
            '³' => out.push('3'),
            '⁴'..='⁹' => out.push(char::from(b'4' + (c as u32 - '⁴' as u32) as u8)),
            '₀'..='₉' => out.push(char::from(b'0' + (c as u32 - '₀' as u32) as u8)),
            '！'..='～' => out.extend(char::from_u32(c as u32 - 0xFEE0)),
            c => out.push(c),
        }
    }
    out
}

/// [`fold`] without the overbar notation, which no text layer has.
pub fn plain(text: &str) -> String {
    static BAR: OnceLock<Regex> = OnceLock::new();
    let bar = BAR.get_or_init(|| Regex::new(r"~\{([^}]*)\}").expect("valid regex"));
    fold(&bar.replace_all(text, "$1"))
}

/// The parts of a quotation with something left out (` … ` or ` ... `).
pub fn quoted(text: &str) -> Vec<String> {
    text.replace('…', "...")
        .split("...")
        .map(plain)
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_and_spacing_fold_but_case_and_overbars_stay() {
        assert_eq!(fold("V_{CC} –40 ℃"), fold("VCC −40°C"));
        assert_eq!(fold("10 µA"), fold("10μA"));
        assert_ne!(fold("Vcc"), fold("VCC"));
        assert_ne!(fold("~{RESET}"), fold("RESET"));
        assert_eq!(plain("~{RESET}/PB5"), "RESET/PB5");
        assert_eq!(plain("F¯A¯U¯L¯T¯"), plain("~{FAULT}"));
        assert_eq!(fold("（１２）²"), "(12)2");
        assert_eq!(quoted("Storage … –65 150"), ["Storage", "-65150"]);
    }
}
