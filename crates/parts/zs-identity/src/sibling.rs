//! Which rows of a datasheet's ordering table name orderable parts. Extraction reads the table column by
//! column, so a row's number may be a package, a memory size, a document number or the stem a table
//! header gives for a whole series; such rows must not become part identities.

use crate::PackageName;
use regex::Regex;
use std::sync::OnceLock;

/// Why a row's number is not a part, per row of `rows` (number, package text); `None` where the number
/// plausibly is one. `own` is the number of the part whose datasheet holds the table: it shows what a full
/// number of the series looks like.
///
/// A series stem is a number ending in a digit that a longer number of the table (or `own`) extends by
/// more than a packaging letter or a `/` suffix, in the same package family; numbers of the same shape as
/// a stem (`CRCW0603` beside the stem `CRCW0402`) are stems too.
/// A number that heads a dashed selection (`BC807W` over `BC807-16W`) is one as well.
pub fn sibling_rejections(own: &str, rows: &[(String, String)]) -> Vec<Option<&'static str>> {
    let up: Vec<String> = rows.iter().map(|(n, _)| n.trim().to_uppercase()).collect();
    let families: Vec<Option<String>> = rows
        .iter()
        .map(|(_, t)| PackageName::parse(t).map(|k| k.family))
        .collect();
    let own = own.trim().to_uppercase();
    let mut out: Vec<Option<&'static str>> = up.iter().map(|n| text_rejection(n)).collect();
    let mut stem_shapes = Vec::new();
    for (i, n) in up.iter().enumerate() {
        if let Some((_, b)) = alias_pair(n) {
            stem_shapes.push(shape(b));
            continue;
        }
        if out[i].is_some() {
            continue;
        }
        // Not taken as a shape: full numbers end in letters too.
        if up.iter().chain([&own]).any(|m| is_infixed(n, m)) {
            out[i] = Some("series stem");
            continue;
        }
        if !n.ends_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let by_row = up.iter().enumerate().any(|(j, m)| {
            j != i
                && extends(n, m)
                && match (&families[i], &families[j]) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                }
        });
        if by_row || extends(n, &own) {
            out[i] = Some("series stem");
            stem_shapes.push(shape(n));
        }
    }
    for (i, n) in up.iter().enumerate() {
        if out[i].is_none() && stem_shapes.contains(&shape(n)) {
            out[i] = Some("series stem");
        }
    }
    out
}

/// Rejections a number earns by its text alone.
fn text_rejection(n: &str) -> Option<&'static str> {
    static SIZE: OnceLock<Regex> = OnceLock::new();
    static LENGTH: OnceLock<Regex> = OnceLock::new();
    static VERSION: OnceLock<Regex> = OnceLock::new();
    static PACKAGE: OnceLock<Regex> = OnceLock::new();
    let re = |cell: &'static OnceLock<Regex>, p: &str| -> &'static Regex {
        cell.get_or_init(|| Regex::new(p).expect("valid regex"))
    };
    if n.len() < 3 || !n.chars().any(|c| c.is_ascii_digit()) {
        return Some("no part number");
    }
    if n.chars().any(char::is_whitespace) || n.ends_with(['.', ';', ':']) {
        return Some("prose, not a part number");
    }
    if re(&SIZE, r"^\d+(\.\d+)?-?[KMG]?(BIT|BYTE)S?$").is_match(n) {
        return Some("a memory size");
    }
    if re(&LENGTH, r"^\d+(\.\d+)?(MM|MIL|INCH)$").is_match(n) {
        return Some("a length");
    }
    if re(&VERSION, r"^(VER|REV|V)\.?\d+(\.\d+)*[A-Z]?$").is_match(n) {
        return Some("a version");
    }
    if n.ends_with("/D") {
        return Some("a document number");
    }
    if alias_pair(n).is_some() {
        return Some("two names in one cell");
    }
    let package = re(
        &PACKAGE,
        r"^(TO|SOT|SOD|SC|USP|DFN|QFN|SOP|SOIC|SSOP|TSSOP|MSOP|DIP|PDIP|SIP|BGA|LGA|WLCSP|SON|WSON|UDFN)-?\d+[A-Z]?$",
    );
    if package.is_match(n) || PackageName::parse(n).is_some_and(|k| k.name() == n) {
        return Some("a package name");
    }
    None
}

/// `D10/CRCW0402`: two names, the second with digits, so not a `/NOPB` style suffix.
fn alias_pair(n: &str) -> Option<(&str, &str)> {
    n.split_once('/')
        .filter(|(a, b)| !a.is_empty() && b.chars().any(|c| c.is_ascii_digit()))
}

/// Whether `full` extends `stem` by more than packaging: not by one letter (`X` for tape and reel), not by
/// a `/` or `,` suffix (`/NOPB`, `,215`), not by one letter and a `/` suffix.
fn extends(stem: &str, full: &str) -> bool {
    let Some(ext) = full.strip_prefix(stem) else {
        return false;
    };
    if ext.is_empty() || ext.starts_with(['/', ',']) {
        return false;
    }
    let mut c = ext.chars();
    let letter = c.next().is_some_and(|x| x.is_ascii_alphabetic());
    let rest = c.as_str();
    !(letter && (rest.is_empty() || rest.starts_with('/')))
}
/// Whether `full` puts a dashed selection into `stem`, before its last letters: `BC807-16W` is what
/// `BC807W` heads.
fn is_infixed(stem: &str, full: &str) -> bool {
    let base = stem.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let letters = &stem[base.len()..];
    !letters.is_empty()
        && base.ends_with(|c: char| c.is_ascii_digit())
        && full
            .split([',', '/'])
            .next()
            .and_then(|full| full.strip_prefix(base))
            .and_then(|rest| rest.strip_suffix(letters))
            .and_then(|infix| infix.strip_prefix('-'))
            .is_some_and(|infix| infix.starts_with(|c: char| c.is_ascii_digit()))
}

/// Letters as `A`, digits as `9`, the rest as it is.
fn shape(n: &str) -> String {
    n.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                'A'
            } else if c.is_ascii_digit() {
                '9'
            } else {
                c
            }
        })
        .collect()
}
