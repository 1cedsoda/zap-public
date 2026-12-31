use zap_syntax::spelling::Spelling;

use crate::lint::config::{LintConfig, parse_spelling};
use crate::lint::registry::{Level, UNUSED_IMPORT, UNUSED_LET};

#[test]
fn defaults() {
    let config = LintConfig::new();
    assert_eq!(config.level(&UNUSED_LET), Level::Warn);
    assert_eq!(config.spelling, Spelling::Keep);
}

#[test]
fn lint_beats_group_beats_all() {
    let config = LintConfig::new().with("all", Level::Deny);
    assert_eq!(config.level(&UNUSED_LET), Level::Deny);
    let config = config
        .with("style", Level::Allow)
        .with("unused_import", Level::Warn);
    assert_eq!(config.level(&UNUSED_LET), Level::Allow);
    assert_eq!(config.level(&UNUSED_IMPORT), Level::Warn);
}

#[test]
fn codes_name_lints_too() {
    let mut config = LintConfig::new();
    assert!(config.set("lint.unused_let", Level::Deny));
    assert!(!config.set("no_such_lint", Level::Deny));
    assert_eq!(config.level(&UNUSED_LET), Level::Deny);
}

#[test]
fn spellings() {
    assert_eq!(parse_spelling("unicode"), Some(Spelling::Unicode));
    assert_eq!(parse_spelling("ASCII"), None);
}
