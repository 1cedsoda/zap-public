//! The `syntax.*` diagnostic codes. They are stable: renaming one is a breaking change (`zap_base::diag` `Code`).
//! `spec/spec.md`, section 17, lists them.

use zap_base::diag::Code;

/// A character that starts no token.
pub const INVALID_CHARACTER: Code = Code("syntax.invalid_character");
/// A string literal not closed before the end of its line.
pub const UNTERMINATED_STRING: Code = Code("syntax.unterminated_string");
/// A token that does not fit where it stands.
pub const UNEXPECTED_TOKEN: Code = Code("syntax.unexpected_token");
/// An expression was required.
pub const EXPECTED_EXPRESSION: Code = Code("syntax.expected_expression");
/// A type was required.
pub const EXPECTED_TYPE: Code = Code("syntax.expected_type");
/// A name was required (a keyword in name position is reported with this code too).
pub const EXPECTED_IDENT: Code = Code("syntax.expected_ident");
/// A line that starts no declaration or statement.
pub const EXPECTED_STATEMENT: Code = Code("syntax.expected_statement");
/// An opening `(`, `[`, `{`, `<` or `|` without its closing partner.
pub const UNCLOSED_DELIMITER: Code = Code("syntax.unclosed_delimiter");
/// Nesting deeper than the parser's limit.
pub const TOO_DEEP: Code = Code("syntax.too_deep");

/// A non-ASCII spelling in a project that requires ASCII (warning, [`crate::non_ascii`]). Not a
/// `syntax.*` code: the text is valid.
pub const NON_ASCII: Code = Code("style.non_ascii");

/// Every `syntax.*` code above, for documentation checks.
pub const ALL: &[Code] = &[
    INVALID_CHARACTER,
    UNTERMINATED_STRING,
    UNEXPECTED_TOKEN,
    EXPECTED_EXPRESSION,
    EXPECTED_TYPE,
    EXPECTED_IDENT,
    EXPECTED_STATEMENT,
    UNCLOSED_DELIMITER,
    TOO_DEEP,
];
