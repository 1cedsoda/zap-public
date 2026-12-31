//! Text edits per file, on the algebra of [`zap_base::diag::edits`]: joining the edits of one operation,
//! merging several into one transaction, inverting them for undo, and moving them past later changes.

use std::collections::BTreeMap;

use zap_base::diag::{Diagnostic, Span};
use zap_base::world::VPath;

use zap_base::diag::TextEdit;
use zap_base::diag::edits::{apply, compose, inverse, normalize, rebase_tie, replace_all};

use crate::ops::codes;

/// What happens to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// Edits against the file's current text: sorted by start, non-overlapping, each changing something.
    Edit(Vec<TextEdit>),
    /// A new file with this text; the file must not exist.
    Create(String),
    /// Removes the file, which must contain exactly this text.
    Delete(String),
}

/// The change of one project file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdit {
    pub path: VPath,
    pub change: FileChange,
}

/// The text changes of an operation or transaction: at most one entry per file, sorted by path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEdits {
    pub files: Vec<FileEdit>,
}

impl TextEdits {
    pub fn new() -> TextEdits {
        TextEdits::default()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The changes as the protocol carries them.
    pub fn to_protocol(&self) -> Vec<zap_protocol::FileChange> {
        self.files
            .iter()
            .map(|file| zap_protocol::FileChange {
                path: file.path.to_string(),
                change: match &file.change {
                    FileChange::Edit(edits) => zap_protocol::Change::Edit {
                        edits: edits
                            .iter()
                            .map(|e| zap_protocol::TextRange {
                                start: e.start,
                                end: e.end,
                                insert: e.insert.clone(),
                            })
                            .collect(),
                    },
                    FileChange::Create(text) => zap_protocol::Change::Create { text: text.clone() },
                    FileChange::Delete(_) => zap_protocol::Change::Delete,
                },
            })
            .collect()
    }

    /// The change of `path`, if any.
    pub fn file(&self, path: &VPath) -> Option<&FileChange> {
        self.files.iter().find(|f| &f.path == path).map(|f| &f.change)
    }

    /// Adds edits of `path` against its current text. Fails on overlap with edits already added for it.
    pub fn push_edits(&mut self, path: &VPath, edits: Vec<TextEdit>) -> Result<(), Diagnostic> {
        if edits.is_empty() {
            return Ok(());
        }
        let existing = self.files.iter_mut().find(|f| &f.path == path);
        match existing {
            Some(FileEdit {
                change: FileChange::Edit(old),
                ..
            }) => {
                let mut all = std::mem::take(old);
                all.extend(edits);
                *old = normalize(all).ok_or_else(|| conflict(path, "two edits of one operation overlap"))?;
            }
            Some(_) => {
                return Err(conflict(
                    path,
                    "the file is created or deleted by the same operation",
                ));
            }
            None => {
                let edits =
                    normalize(edits).ok_or_else(|| conflict(path, "two edits of one operation overlap"))?;
                if !edits.is_empty() {
                    self.files.push(FileEdit {
                        path: path.clone(),
                        change: FileChange::Edit(edits),
                    });
                }
            }
        }
        self.sort();
        Ok(())
    }

    /// Adds the creation of `path` with `text`.
    pub fn push_create(&mut self, path: &VPath, text: String) -> Result<(), Diagnostic> {
        if self.file(path).is_some() {
            return Err(conflict(path, "the file is changed twice by one operation"));
        }
        self.files.push(FileEdit {
            path: path.clone(),
            change: FileChange::Create(text),
        });
        self.sort();
        Ok(())
    }

    fn sort(&mut self) {
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
    }

    /// The edits that undo `self`, given the texts before `self` (`None` for a file that does not exist).
    pub fn inverse(&self, before: &dyn Fn(&VPath) -> Option<String>) -> Result<TextEdits, Diagnostic> {
        let mut out = TextEdits::new();
        for f in &self.files {
            let change = match &f.change {
                FileChange::Edit(edits) => {
                    let text = before(&f.path).ok_or_else(|| missing(&f.path))?;
                    FileChange::Edit(
                        inverse(&text, edits).ok_or_else(|| conflict(&f.path, "edit out of range"))?,
                    )
                }
                FileChange::Create(text) => FileChange::Delete(text.clone()),
                FileChange::Delete(text) => FileChange::Create(text.clone()),
            };
            out.files.push(FileEdit {
                path: f.path.clone(),
                change,
            });
        }
        Ok(out)
    }

    /// One edit set with the effect of `self` followed by `next` (whose edits are against the texts after
    /// `self`), against the texts before `self` (`before`, `None` for a missing file).
    pub fn merge(
        &self,
        next: &TextEdits,
        before: &dyn Fn(&VPath) -> Option<String>,
    ) -> Result<TextEdits, Diagnostic> {
        let mut by_path: BTreeMap<VPath, (Option<&FileChange>, Option<&FileChange>)> = BTreeMap::new();
        for f in &self.files {
            by_path.entry(f.path.clone()).or_default().0 = Some(&f.change);
        }
        for f in &next.files {
            by_path.entry(f.path.clone()).or_default().1 = Some(&f.change);
        }
        let mut out = TextEdits::new();
        for (path, pair) in by_path {
            let change = match pair {
                (Some(a), None) => Some(a.clone()),
                (None, Some(b)) => Some(b.clone()),
                (None, None) => None,
                (Some(a), Some(b)) => merge_file(&path, a, b, before)?,
            };
            if let Some(change) = change {
                out.files.push(FileEdit { path, change });
            }
        }
        Ok(out)
    }

    /// `self` (edits against some texts) moved past `through` (another change of the same texts), so that
    /// it applies to the texts after `through`. `None` when both touch the same text, or one creates or
    /// deletes a file the other changes.
    pub fn rebase(&self, through: &TextEdits) -> Option<TextEdits> {
        self.rebase_tie(through, true)
    }

    /// [`TextEdits::rebase`] with the order of same-offset insertions given ([`rebase_tie`]).
    pub fn rebase_tie(&self, through: &TextEdits, through_first: bool) -> Option<TextEdits> {
        let mut out = TextEdits::new();
        for f in &self.files {
            let change = match (&f.change, through.file(&f.path)) {
                (change, None) => change.clone(),
                (FileChange::Edit(mine), Some(FileChange::Edit(theirs))) => {
                    FileChange::Edit(rebase_tie(mine, theirs, through_first)?)
                }
                _ => return None,
            };
            out.files.push(FileEdit {
                path: f.path.clone(),
                change,
            });
        }
        Some(out)
    }
}

fn merge_file(
    path: &VPath,
    a: &FileChange,
    b: &FileChange,
    before: &dyn Fn(&VPath) -> Option<String>,
) -> Result<Option<FileChange>, Diagnostic> {
    let out = match (a, b) {
        (FileChange::Edit(x), FileChange::Edit(y)) => {
            let text = before(path).ok_or_else(|| missing(path))?;
            let edits = compose(&text, x, y).ok_or_else(|| conflict(path, "edits do not fit the text"))?;
            (!edits.is_empty()).then_some(FileChange::Edit(edits))
        }
        (FileChange::Create(t), FileChange::Edit(y)) => Some(FileChange::Create(
            apply(t, y).ok_or_else(|| conflict(path, "edits do not fit the text"))?,
        )),
        (FileChange::Create(_), FileChange::Delete(_)) => None,
        (FileChange::Edit(_), FileChange::Delete(_)) => {
            Some(FileChange::Delete(before(path).ok_or_else(|| missing(path))?))
        }
        (FileChange::Delete(old), FileChange::Create(new)) => {
            let edits = replace_all(old, new);
            (!edits.is_empty()).then_some(FileChange::Edit(edits))
        }
        _ => {
            return Err(conflict(
                path,
                "the file is created twice or edited after deletion",
            ));
        }
    };
    Ok(out)
}

fn conflict(path: &VPath, what: &str) -> Diagnostic {
    Diagnostic::error(codes::EDIT_CONFLICT, Span::DETACHED, format!("`{path}`: {what}"))
}

fn missing(path: &VPath) -> Diagnostic {
    Diagnostic::error(
        codes::EDIT_CONFLICT,
        Span::DETACHED,
        format!("`{path}` does not exist"),
    )
}

#[cfg(test)]
mod tests;
