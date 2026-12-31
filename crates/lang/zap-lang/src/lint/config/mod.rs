//! Which lints run at which level, and the project's spelling policy.

use std::collections::BTreeMap;

use zap_base::diag::Code;
use zap_syntax::spelling::Spelling;

use crate::lint::registry;
use crate::lint::registry::{Group, Level, Lint};
use crate::project::STD_DIR;

#[cfg(test)]
mod tests;

/// A problem in the `[lints]` or `[style]` table of `zap.toml` (warning).
pub const CONFIG: Code = Code("lint.config");

/// Which files of a program [`crate::lint::lint`] reports on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The program's root file only (an editor's open file).
    #[default]
    Root,
    /// Every project file, except those under the directories in `exclude` (`zap lint` over a project).
    Project { exclude: Vec<String> },
}

impl Scope {
    /// Every project file except the standard library under `std/`.
    pub fn project() -> Scope {
        Scope::Project {
            exclude: vec![STD_DIR.to_owned()],
        }
    }
}

/// Levels per lint and per group, and the project's spelling policy (`[style] spelling`).
///
/// The level of a lint is the first that is set of: its own entry, its group's entry, the `all` entry, its
/// default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LintConfig {
    pub spelling: Spelling,
    pub scope: Scope,
    lints: BTreeMap<&'static str, Level>,
    groups: BTreeMap<Group, Level>,
    all: Option<Level>,
}

impl LintConfig {
    pub fn new() -> LintConfig {
        LintConfig::default()
    }

    pub fn with_spelling(mut self, spelling: Spelling) -> LintConfig {
        self.spelling = spelling;
        self
    }

    pub fn with_scope(mut self, scope: Scope) -> LintConfig {
        self.scope = scope;
        self
    }

    /// Sets the level of a lint (by name or code), a group (`style`) or `all`. Returns `false` and
    /// changes nothing if `key` names none of them.
    pub fn set(&mut self, key: &str, level: Level) -> bool {
        if key == "all" {
            self.all = Some(level);
        } else if let Some(group) = Group::parse(key) {
            self.groups.insert(group, level);
        } else if let Some(lint) = registry::find(key) {
            self.lints.insert(lint.name, level);
        } else {
            return false;
        }
        true
    }

    /// Builder form of [`LintConfig::set`]; unknown keys are ignored.
    pub fn with(mut self, key: &str, level: Level) -> LintConfig {
        self.set(key, level);
        self
    }

    /// The level `lint` runs at.
    pub fn level(&self, lint: &Lint) -> Level {
        self.lints
            .get(lint.name)
            .or_else(|| self.groups.get(&lint.group))
            .copied()
            .or(self.all)
            .unwrap_or(lint.default)
    }
}

/// `keep`, `ascii` or `unicode`.
pub fn parse_spelling(text: &str) -> Option<Spelling> {
    match text {
        "keep" => Some(Spelling::Keep),
        "ascii" => Some(Spelling::Ascii),
        "unicode" => Some(Spelling::Unicode),
        _ => None,
    }
}
