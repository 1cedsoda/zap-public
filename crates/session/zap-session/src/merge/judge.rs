//! Who decides a conflict: a preference for one side, as in the live session, or a person's choice for each.

use super::{Conflict, Prefer};

/// What a person decided about one conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Ours,
    Theirs,
    /// Ours and then theirs, where the two can stand side by side ([`Conflict::takes_both`]).
    Both,
    /// This text in the place of either; an empty one removes the part.
    Text(String),
}

/// Why [`super::settle`] has no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsettled {
    /// There are not as many choices as conflicts.
    Count { conflicts: usize, choices: usize },
    /// [`Choice::Both`] for the conflict at this position, which has one place.
    Both(usize),
    /// A name for a conflict of names that is none.
    Name(usize),
    /// Files that do not parse with what was chosen.
    Syntax(Vec<String>),
}

/// Decides the conflicts in the order the merge comes to them, and keeps them.
pub(super) struct Judge<'a> {
    pub prefer: Prefer,
    choices: Option<&'a [Choice]>,
    /// Two statements both sides added under one name are one conflict, not a mixture of the two.
    pub by_statement: bool,
    pub conflicts: Vec<Conflict>,
    pub problem: Option<Unsettled>,
    pub broken: Vec<String>,
}

impl<'a> Judge<'a> {
    pub fn preferring(prefer: Prefer) -> Judge<'a> {
        Judge {
            prefer,
            choices: None,
            by_statement: false,
            conflicts: Vec::new(),
            problem: None,
            broken: Vec::new(),
        }
    }

    /// For a person who settles the conflicts later, or now with `choices`.
    pub fn asking(choices: Option<&'a [Choice]>) -> Judge<'a> {
        Judge {
            choices,
            by_statement: true,
            ..Judge::preferring(Prefer::Ours)
        }
    }
    pub fn is_choosing(&self) -> bool {
        self.choices.is_some()
    }

    /// A judge of the same preference that has seen nothing and asks nobody.
    pub fn plain(&self) -> Judge<'static> {
        Judge {
            by_statement: self.by_statement,
            ..Judge::preferring(self.prefer)
        }
    }

    /// The text that stands, `None` for no such part. `indent` goes before the second of two statements.
    pub fn settle(&mut self, conflict: Conflict, indent: &str) -> Option<String> {
        let at = self.conflicts.len();
        let choice = self.choices.and_then(|c| c.get(at)).unwrap_or(match self.prefer {
            Prefer::Ours => &Choice::Ours,
            Prefer::Theirs => &Choice::Theirs,
            Prefer::Base => {
                let text = conflict.base.clone();
                self.conflicts.push(conflict);
                return text;
            }
        });
        let text = match choice {
            Choice::Ours => conflict.ours.clone(),
            Choice::Theirs => conflict.theirs.clone(),
            Choice::Both => match (&conflict.ours, &conflict.theirs) {
                (Some(ours), Some(theirs)) if conflict.takes_both() => Some(if conflict.is_lines() {
                    format!("{}{theirs}", ended(ours))
                } else {
                    format!("{ours}\n{indent}{theirs}")
                }),
                _ => {
                    self.problem.get_or_insert(Unsettled::Both(at));
                    None
                }
            },
            Choice::Text(text) if text.trim().is_empty() => None,
            // Whole lines stay whole.
            Choice::Text(text) if conflict.is_lines() || conflict.is_file() => Some(ended(text)),
            Choice::Text(text) => Some(text.trim().to_owned()),
        };
        self.conflicts.push(conflict);
        text
    }

    /// The name that stands of two for one object.
    pub fn name(&mut self, conflict: Conflict, ours: &str) -> String {
        let at = self.conflicts.len();
        let name = self.settle(conflict, "").unwrap_or_default();
        let word = name.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        if word {
            return name;
        }
        self.problem.get_or_insert(Unsettled::Name(at));
        ours.to_owned()
    }
}

fn ended(text: &str) -> String {
    let end = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{end}")
}
