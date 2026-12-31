//! Inline expectations: `//~ <severity> <code> [@<column>] ["<message part>"]`, `//~^ …`.

use std::fmt;

use zap_base::diag::Severity;

#[cfg(test)]
mod tests;

/// An expected diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expectation {
    /// One-based line in the case source where the primary span starts.
    pub line: u32,
    pub severity: Severity,
    pub code: String,
    /// One-based column (in chars) where the primary span starts, when the expectation pins it (`@12`).
    pub column: Option<u32>,
    /// A part the message must contain, when the expectation pins it (`"expected Voltage"`).
    pub message: Option<String>,
}

impl fmt::Display for Expectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.severity, self.code)?;
        if let Some(column) = self.column {
            write!(f, " @{column}")?;
        }
        if let Some(message) = &self.message {
            write!(f, " \"{message}\"")?;
        }
        Ok(())
    }
}

/// A malformed corpus file or expectation, at a one-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: u32,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

const MARK: &str = "//~";

/// Parses every expectation in `source`. Lines are one-based within `source`.
pub fn parse_expectations(source: &str) -> (Vec<Expectation>, Vec<Problem>) {
    let mut expectations = Vec::new();
    let mut problems = Vec::new();
    for (index, text) in source.lines().enumerate() {
        let line = u32::try_from(index).unwrap_or(u32::MAX - 1) + 1;
        let Some(position) = text.find(MARK) else { continue };
        for item in text[position..].split(MARK).skip(1) {
            match parse_item(line, item) {
                Ok(expectation) => expectations.push(expectation),
                Err(message) => problems.push(Problem { line, message }),
            }
        }
    }
    (expectations, problems)
}

/// One expectation after its `//~`: carets, severity, code, then optionally `@<column>` and a quoted part of
/// the message.
fn parse_item(line: u32, item: &str) -> Result<Expectation, String> {
    let rest = item.trim_start_matches('^');
    let up = item.len() - rest.len();
    let malformed = || {
        format!(
            "expected `//~ <severity> <code> [@<column>] [\"<message>\"]`, found `//~{}`",
            item.trim_end()
        )
    };
    let rest = rest.trim_start();
    let (severity, rest) = rest.split_once(char::is_whitespace).ok_or_else(malformed)?;
    let rest = rest.trim_start();
    let (code, mut rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    if code.is_empty() {
        return Err(malformed());
    }
    let Some(severity) = Severity::parse(severity) else {
        return Err(format!(
            "unknown severity `{severity}` (use error, warning, info or hint)"
        ));
    };
    rest = rest.trim();
    let mut column = None;
    if let Some(after) = rest.strip_prefix('@') {
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        let value: u32 = digits.parse().map_err(|_| malformed())?;
        if value == 0 {
            return Err("columns are one-based; `@0` is not a column".to_owned());
        }
        column = Some(value);
        rest = after[digits.len()..].trim();
    }
    let mut message = None;
    if let Some(after) = rest.strip_prefix('"') {
        let (part, tail) = after.split_once('"').ok_or_else(malformed)?;
        message = Some(part.to_owned());
        rest = tail.trim();
    }
    if !rest.is_empty() {
        return Err(malformed());
    }
    let up = u32::try_from(up).unwrap_or(u32::MAX);
    if up >= line {
        return Err(format!(
            "`//~{}` points above the first line",
            "^".repeat(up as usize)
        ));
    }
    Ok(Expectation {
        line: line - up,
        severity,
        code: code.to_owned(),
        column,
        message,
    })
}

impl Expectation {
    /// Whether a diagnostic at `line` and one-based `column` with `message` meets this expectation (the
    /// severity and code are compared by the caller).
    pub fn matches_place(&self, line: u32, column: u32, message: &str) -> bool {
        self.line == line
            && self.column.is_none_or(|c| c == column)
            && self.message.as_deref().is_none_or(|part| message.contains(part))
    }
}
