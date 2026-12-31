//! ASCII and Unicode spellings of Zap's sugar (`spec/spec.md`, section 2).
//!
//! Every non-ASCII token the language accepts outside identifiers, comments and strings has exactly one
//! canonical ASCII spelling, and both spellings give the same token kind and the same value:
//!
//! | Unicode | ASCII | Where |
//! | --- | --- | --- |
//! | `±` (U+00B1) | `+-` | tolerance operator (one token, no space inside) |
//! | `Ω` (U+03A9), `Ω` (U+2126) | `Ohm` | unit symbol in a quantity suffix (`10kΩ`, `10kOhm`) |
//! | `µ` (U+00B5), `μ` (U+03BC) | `u` | SI prefix in a quantity suffix (`4.7µF`, `4.7uF`) |
//! | `°` (U+00B0) | `deg` | unit symbol (`90°`, `90deg`) |
//! | `°C` | `degC` | unit symbol (`25°C`, `25degC`) |
//! | Unicode white space | space | between tokens |
//!
//! The canonical Unicode spellings are `±`, `Ω` (U+03A9), `µ` (U+00B5), `°`, `°C`. The conversion of quantity
//! suffixes is syntactic: it uses the fixed table of standard symbols below ([`UNITS`], [`PREFIXES`],
//! [`PAIRS`]) and converts a suffix only when it reads as one standard unit, optionally behind one SI prefix
//! the unit accepts. Suffixes of user-declared units are left alone, and identifiers are never rewritten.
//!
//! The tables mirror the spelling data of `zap_base::units` (`zap_base::units::STANDARD_SPELLINGS`, `standard_units`,
//! `standard_prefixes`): zap-syntax may depend on `zap_base::diag` only (layer table in AGENTS.md). They are public
//! so that a crate seeing both (`zap-lang`) tests that the mirror equals the source. The target is to drop the
//! mirror: spellings become data of the unit declarations in std, collected by the type checker into a table
//! that the formatter and the lint take as an argument.

use zap_base::diag::{Diagnostic, FileId, Fix, Span};

use crate::SyntaxKind::QUANTITY;
use crate::codes;
use crate::lexer::{self, split_quantity};

#[cfg(test)]
mod tests;

/// Which spelling the formatter writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Spelling {
    /// Every token as the user wrote it (only whitespace is normalized).
    #[default]
    Keep,
    /// The ASCII spelling of every sugar token and standard unit suffix.
    Ascii,
    /// The canonical Unicode spelling of the same fixed table.
    Unicode,
}

/// Every Unicode spelling with its ASCII spelling, in the order of the table above (white space aside).
pub const PAIRS: &[(&str, &str)] = &[
    ("\u{b1}", "+-"),
    ("\u{3a9}", "Ohm"),
    ("\u{2126}", "Ohm"),
    ("\u{b5}", "u"),
    ("\u{3bc}", "u"),
    ("\u{b0}", "deg"),
    ("\u{b0}C", "degC"),
];

/// One symbol in its spellings: ASCII, canonical Unicode (equal to ASCII when there is none) and further
/// accepted Unicode code points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub ascii: &'static str,
    pub unicode: &'static str,
    pub alternatives: &'static [&'static str],
}

impl Symbol {
    const fn plain(s: &'static str) -> Symbol {
        Symbol {
            ascii: s,
            unicode: s,
            alternatives: &[],
        }
    }

    fn spellings(&self) -> impl Iterator<Item = &'static str> + use<> {
        let unicode = (self.unicode != self.ascii).then_some(self.unicode);
        let alternatives: &'static [&'static str] = self.alternatives;
        std::iter::once(self.ascii)
            .chain(unicode)
            .chain(alternatives.iter().copied())
    }

    fn written(&self, spelling: Spelling, original: &'static str) -> &'static str {
        match spelling {
            Spelling::Keep => original,
            Spelling::Ascii => self.ascii,
            Spelling::Unicode => self.unicode,
        }
    }
}

/// The SI prefixes a quantity suffix may carry, in their spellings.
pub const PREFIXES: &[Symbol] = &[
    Symbol::plain("f"),
    Symbol::plain("p"),
    Symbol::plain("n"),
    Symbol {
        ascii: "u",
        unicode: "\u{b5}",
        alternatives: &["\u{3bc}"],
    },
    Symbol::plain("m"),
    Symbol::plain("c"),
    Symbol::plain("k"),
    Symbol::plain("M"),
    Symbol::plain("G"),
    Symbol::plain("T"),
];

/// The standard unit symbols and whether SI prefixes attach to them. `%` has no other spelling and is not
/// listed.
pub const UNITS: &[(Symbol, bool)] = &[
    (Symbol::plain("m"), true),
    (Symbol::plain("g"), true),
    (Symbol::plain("s"), true),
    (Symbol::plain("A"), true),
    (Symbol::plain("K"), true),
    (Symbol::plain("mol"), true),
    (Symbol::plain("cd"), true),
    (Symbol::plain("rad"), true),
    (
        Symbol {
            ascii: "deg",
            unicode: "\u{b0}",
            alternatives: &[],
        },
        false,
    ),
    (Symbol::plain("V"), true),
    (
        Symbol {
            ascii: "Ohm",
            unicode: "\u{3a9}",
            alternatives: &["\u{2126}"],
        },
        true,
    ),
    (Symbol::plain("F"), true),
    (Symbol::plain("H"), true),
    (Symbol::plain("Hz"), true),
    (Symbol::plain("W"), true),
    (Symbol::plain("J"), true),
    (Symbol::plain("C"), true),
    (Symbol::plain("S"), true),
    (Symbol::plain("ppm"), false),
    (Symbol::plain("mil"), false),
    (Symbol::plain("inch"), false),
    (
        Symbol {
            ascii: "degC",
            unicode: "\u{b0}C",
            alternatives: &[],
        },
        false,
    ),
];

/// A quantity suffix in `spelling`, if it reads as exactly one standard unit (with an optional prefix) and
/// that spelling differs from `suffix`. `None` leaves the suffix as written.
pub fn respell_suffix(suffix: &str, spelling: Spelling) -> Option<String> {
    if spelling == Spelling::Keep {
        return None;
    }
    let mut readings = Vec::new();
    for (unit, prefixed) in UNITS {
        for u in unit.spellings() {
            let Some(head) = suffix.strip_suffix(u) else {
                continue;
            };
            if head.is_empty() {
                readings.push(unit.written(spelling, u).to_owned());
            } else if *prefixed {
                for prefix in PREFIXES {
                    if let Some(p) = prefix.spellings().find(|p| *p == head) {
                        readings.push(format!(
                            "{}{}",
                            prefix.written(spelling, p),
                            unit.written(spelling, u)
                        ));
                    }
                }
            }
        }
    }
    match readings.as_slice() {
        [one] if one != suffix => Some(one.clone()),
        _ => None,
    }
}

/// The canonical text of a quantity literal in `spelling`: the suffix respelled where the table allows,
/// glued to the number unless gluing would lex differently (`1 e5` stays spaced; `1e5` is a number).
pub fn quantity_text(text: &str, spelling: Spelling) -> String {
    let (number, suffix) = split_quantity(text);
    let suffix = respell_suffix(suffix, spelling).unwrap_or_else(|| suffix.to_owned());
    let glued = format!("{number}{suffix}");
    let (tokens, errors) = lexer::lex(&glued);
    let same = errors.is_empty()
        && matches!(tokens.as_slice(), [t] if t.kind == QUANTITY)
        && split_quantity(&glued) == (number, suffix.as_str());
    if same { glued } else { format!("{number} {suffix}") }
}

/// The text of a `±`/`+-` token in `spelling`; `written` is the source text.
pub fn plus_minus_text(written: &str, spelling: Spelling) -> &str {
    match spelling {
        Spelling::Keep => written,
        Spelling::Ascii => "+-",
        Spelling::Unicode => "\u{b1}",
    }
}

/// The tokens with a second spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sugar {
    Space,
    PlusMinus,
    Quantity,
}

/// The finding of [`crate::non_ascii`] for one token at the byte `start`.
pub(crate) fn non_ascii_token(file: FileId, sugar: Sugar, text: &str, start: u32) -> Option<Diagnostic> {
    if text.is_ascii() {
        return None;
    }
    let end = start + u32::try_from(text.len()).unwrap_or(0);
    let span = Span::new(file, start, end);
    Some(match sugar {
        Sugar::Space => {
            let ascii: String = text.chars().map(|c| if c.is_ascii() { c } else { ' ' }).collect();
            Diagnostic::warning(codes::NON_ASCII, span, "non-ASCII white space").with_fix(Fix::replace(
                "replace it with spaces",
                span,
                ascii,
            ))
        }
        Sugar::PlusMinus => {
            let message = format!("`{text}` has the ASCII spelling `+-`");
            Diagnostic::warning(codes::NON_ASCII, span, message).with_fix(Fix::replace(
                "write `+-`",
                span,
                "+-",
            ))
        }
        Sugar::Quantity => {
            let (_, suffix) = split_quantity(text);
            let offset = u32::try_from(text.len() - suffix.len()).unwrap_or(0);
            let suffix_span = Span::new(file, start + offset, end);
            match respell_suffix(suffix, Spelling::Ascii) {
                Some(ascii) => {
                    let message = format!("`{suffix}` has the ASCII spelling `{ascii}`");
                    let fix = Fix::replace(format!("write `{ascii}`"), suffix_span, ascii);
                    Diagnostic::warning(codes::NON_ASCII, suffix_span, message).with_fix(fix)
                }
                None => {
                    let message = format!("the unit suffix `{suffix}` is not ASCII");
                    Diagnostic::warning(codes::NON_ASCII, suffix_span, message)
                        .with_hint("declare an ASCII name for the unit (`unit name = symbol`) and use it")
                }
            }
        }
    })
}
