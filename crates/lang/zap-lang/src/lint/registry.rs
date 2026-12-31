//! The lints, their groups and levels, as data.

use std::fmt;

use zap_base::diag::{Code, Severity};

use crate::query::codes;

/// What a lint does when it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Not reported.
    Allow,
    /// Reported as a warning.
    Warn,
    /// Reported as an error.
    Deny,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Allow, Level::Warn, Level::Deny];

    /// `allow`, `warn` or `deny`, as written in `zap.toml`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Level::Allow => "allow",
            Level::Warn => "warn",
            Level::Deny => "deny",
        }
    }

    /// Inverse of [`Level::as_str`].
    pub fn parse(text: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.as_str() == text)
    }

    /// The severity of a reported finding; `None` for [`Level::Allow`].
    pub fn severity(&self) -> Option<Severity> {
        match self {
            Level::Allow => None,
            Level::Warn => Some(Severity::Warning),
            Level::Deny => Some(Severity::Error),
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The groups of Clippy that have a lint here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// How the source is written; no change in meaning.
    Style,
}

impl Group {
    pub const ALL: [Group; 1] = [Group::Style];

    pub fn as_str(&self) -> &'static str {
        match self {
            Group::Style => "style",
        }
    }

    pub fn parse(text: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|g| g.as_str() == text)
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One lint. The `name` is what `zap.toml` and `allow` lists use; the `code` is the diagnostic code, which is
/// `lint.<name>` except for `non_ascii`, whose code `style.non_ascii` predates the framework.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lint {
    pub name: &'static str,
    pub group: Group,
    pub default: Level,
    pub code: Code,
    pub description: &'static str,
}

pub const NON_ASCII: Lint = Lint {
    name: "non_ascii",
    group: Group::Style,
    default: Level::Warn,
    code: zap_syntax::codes::NON_ASCII,
    description: "A non-ASCII spelling of sugar or a unit suffix where the project requires ASCII \
                  (`[style] spelling = \"ascii\"`). Fix: the ASCII spelling.",
};

pub const UNUSED_IMPORT: Lint = Lint {
    name: "unused_import",
    group: Group::Style,
    default: Level::Warn,
    code: Code("lint.unused_import"),
    description: "A name or bulk import that nothing in the file uses. Fix: remove it.",
};

pub const UNUSED_LET: Lint = Lint {
    name: "unused_let",
    group: Group::Style,
    default: Level::Warn,
    code: Code("lint.unused_let"),
    description: "A `let` of a value (not an instance, net or interface) that nothing reads. Fix: remove it. \
                  Names starting with `_` are exempt.",
};

/// Every lint, in name order.
pub const ALL: &[&Lint] = &[&NON_ASCII, &UNUSED_IMPORT, &UNUSED_LET];

/// The codes of findings about the design whose level `[lints]` may set (`allow` with a reason, `warn`, `deny`): the
/// warnings of the query core and the electrical rules of `std/electrical/erc.zap`. Not those about annotations
/// (`waive.*`, `allow.unused`).
pub const LEVELED: &[Code] = &[
    codes::ASSERT_UNDECIDED,
    codes::GUARD_UNDECIDED,
    codes::NET_MERGED,
    codes::FIELD_PREFER_OUTSIDE,
    codes::MEANING_PAIRING,
    Code("erc.range"),
    Code("erc.abs_max"),
    Code("erc.overload"),
    Code("erc.unavailable"),
    Code("erc.driver_conflict"),
    Code("erc.no_driver"),
    Code("erc.multiple_sources"),
    Code("erc.obligation"),
    Code("erc.obligation_implicit"),
    Code("erc.purpose"),
    Code("erc.no_return"),
    Code("erc.ground_island"),
    Code("erc.domain_crossing"),
];

/// An `allow` in `[lints]` for a code the design does not report (warning).
pub const ALLOW_UNUSED: Code = Code("allow.unused");

/// The lint called `name`; also accepts its diagnostic code (`lint.unused_let`, `style.non_ascii`).
pub fn find(name: &str) -> Option<&'static Lint> {
    ALL.iter()
        .copied()
        .find(|l| l.name == name || l.code.as_str() == name)
}

/// The lint that reports diagnostics with `code`.
pub fn by_code(code: Code) -> Option<&'static Lint> {
    ALL.iter().copied().find(|l| l.code == code)
}
