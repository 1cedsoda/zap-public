use super::super::kind::SyntaxKind::{self, *};
use super::*;

fn kinds(source: &str) -> Vec<SyntaxKind> {
    let (tokens, errors) = lex(source);
    assert!(errors.is_empty(), "{source}: {errors:?}");
    let text: String = tokens.iter().map(|t| t.text(source)).collect();
    assert_eq!(text, source);
    tokens.iter().map(|t| t.kind).filter(|k| !k.is_trivia()).collect()
}

#[test]
fn both_spellings_give_the_same_tokens() {
    assert_eq!(kinds("4.7kΩ ± 1%"), [QUANTITY, PLUS_MINUS, QUANTITY]);
    assert_eq!(kinds("4.7kOhm +- 1%"), [QUANTITY, PLUS_MINUS, QUANTITY]);
    assert_eq!(kinds("4.7 kΩ"), [QUANTITY]);
}

#[test]
fn a_spaced_suffix_is_no_keyword_and_no_call() {
    assert_eq!(kinds("3 in x"), [NUMBER, IN_KW, IDENT]);
    assert_eq!(kinds("3 max(1)"), [NUMBER, IDENT, L_PAREN, NUMBER, R_PAREN]);
    assert_eq!(kinds("3 a::b"), [NUMBER, IDENT, COLON2, IDENT]);
}

#[test]
fn numbers_ranges_and_dates() {
    assert_eq!(kinds("0..3"), [NUMBER, DOT2, NUMBER]);
    assert_eq!(kinds("1_000.5e-3"), [NUMBER]);
    assert_eq!(kinds("2027-01-15"), [DATE]);
}

#[test]
fn interpolation_is_made_of_real_tokens() {
    assert_eq!(kinds("\"plain {{x}}\""), [STRING]);
    assert_eq!(
        kinds("\"a {x.y} b {\"in {z}\"} c\""),
        [
            STRING_START,
            IDENT,
            DOT,
            IDENT,
            STRING_MIDDLE,
            STRING_START,
            IDENT,
            STRING_END,
            STRING_END
        ]
    );
}

#[test]
fn problems_keep_every_byte() {
    for (source, kind) in [
        ("a ~ b", LexErrorKind::InvalidCharacter),
        ("\"open", LexErrorKind::UnterminatedString),
        ("\"a {b\nc", LexErrorKind::UnterminatedString),
    ] {
        let (tokens, errors) = lex(source);
        let text: String = tokens.iter().map(|t| t.text(source)).collect();
        assert_eq!(text, source);
        assert_eq!(errors.first().map(|e| e.kind), Some(kind), "{source}");
    }
}

#[test]
fn hard_keywords_are_no_names() {
    assert!(is_name("out") && is_name("°C") && is_name("größe"));
    assert!(!is_name("match") && !is_name("3a") && !is_name(""));
}
