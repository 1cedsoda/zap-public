//! zap-syntax keeps a copy of the standard unit and prefix spellings for the formatter (it may not depend on
//! `zap_base::units`). `zap_base::units` is the source; this test fails when the copy drifts from it.

use zap_base::units::{STANDARD_SPELLINGS, spelling_of, standard_prefixes, standard_units};
use zap_syntax::spelling::{PAIRS, Spelling, respell_suffix};

/// The ASCII and canonical Unicode spelling of a unit or prefix symbol.
fn spellings(symbol: &str) -> (&str, &str) {
    match spelling_of(symbol) {
        Some(pair) => (pair.ascii, pair.unicode),
        None => (symbol, symbol),
    }
}

#[test]
fn pairs_match_zap_units() {
    for (unicode, ascii) in PAIRS {
        let pair =
            spelling_of(unicode).unwrap_or_else(|| panic!("zap_base::units has no spelling `{unicode}`"));
        assert_eq!(pair.ascii, *ascii, "ASCII spelling of `{unicode}`");
    }
    for pair in STANDARD_SPELLINGS {
        for unicode in std::iter::once(&pair.unicode).chain(pair.alternatives) {
            assert!(
                PAIRS.contains(&(*unicode, pair.ascii)),
                "zap-syntax misses the spelling `{unicode}` = `{}`",
                pair.ascii
            );
        }
    }
}

#[test]
fn units_match_zap_units() {
    for unit in standard_units() {
        if unit.symbol == "%" {
            continue;
        }
        let (ascii, unicode) = spellings(&unit.symbol);
        let to_ascii = (unit.symbol != ascii).then(|| ascii.to_owned());
        assert_eq!(
            respell_suffix(&unit.symbol, Spelling::Ascii),
            to_ascii,
            "unit `{}`",
            unit.symbol
        );
        // A micro prefix tells whether zap-syntax lets prefixes attach where `zap_base::units` does.
        let micro = respell_suffix(&format!("u{ascii}"), Spelling::Unicode);
        let expected = unit.prefixes.is_some().then(|| format!("\u{b5}{unicode}"));
        assert_eq!(micro, expected, "prefixes on unit `{}`", unit.symbol);
    }
}

#[test]
fn prefixes_match_zap_units() {
    for prefix in standard_prefixes() {
        let (ascii, unicode) = spellings(&prefix.symbol);
        assert_eq!(
            respell_suffix(&format!("{ascii}Ohm"), Spelling::Unicode),
            Some(format!("{unicode}\u{3a9}")),
            "prefix `{}`",
            prefix.symbol
        );
    }
}
