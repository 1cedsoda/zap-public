//! What the views show of Git: a mark for each file that is not as in the last commit, the branch, and the choices a
//! person makes in an open merge.

use std::collections::BTreeMap;

use gpui::SharedString;
use zap_protocol::{MarkState, MergeChoice, MergeConflict, MergeId, OpenMerge, VcsState};

use crate::kit::TreeMark;
use crate::theme::Severity;

/// The mark of a file: a letter for the eye, words for screen readers.
pub fn mark(state: &MarkState) -> TreeMark {
    let (letter, name, tone) = match state {
        MarkState::Added => ("A", t!("vcs-added"), Severity::Success),
        MarkState::Modified => ("M", t!("vcs-changed"), Severity::Warning),
        MarkState::Moved { from } => ("R", t!("vcs-moved", from = from), Severity::Info),
        MarkState::Deleted => ("D", t!("vcs-deleted"), Severity::Error),
        MarkState::Conflicted => ("!", t!("vcs-conflicted"), Severity::Error),
    };
    TreeMark::new(letter, name, tone)
}

/// The states of the files by path.
pub fn states(vcs: Option<&VcsState>) -> BTreeMap<&str, &MarkState> {
    let files = vcs.into_iter().flat_map(|v| &v.files);
    files.map(|f| (f.path.as_str(), &f.state)).collect()
}

/// The deleted files the project's tree still shows. Files in hidden directories are never in it.
pub fn deleted(vcs: Option<&VcsState>) -> impl Iterator<Item = &str> {
    let files = vcs.into_iter().flat_map(|v| &v.files);
    files
        .filter(|f| f.state == MarkState::Deleted && !f.path.split('/').any(|part| part.starts_with('.')))
        .map(|f| f.path.as_str())
}

/// The mark of a folder by what is in it.
pub fn folder_mark<'a>(within: impl IntoIterator<Item = &'a MarkState>) -> Option<TreeMark> {
    let mut within = within.into_iter().peekable();
    within.peek()?;
    Some(if within.any(|s| *s == MarkState::Conflicted) {
        TreeMark::new("!", t!("vcs-holds-conflicts"), Severity::Error)
    } else {
        TreeMark::new("•", t!("vcs-holds-changes"), Severity::Warning)
    })
}

/// The status bar's view of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatus {
    /// The branch, or the commit when none is checked out.
    pub branch: String,
    pub changed: usize,
    /// What an open merge leaves to decide; `None` without one.
    pub conflicts: Option<usize>,
}

/// `None` outside a repository.
pub fn git_status(vcs: Option<&VcsState>) -> Option<GitStatus> {
    let vcs = vcs?;
    let branch = vcs
        .branch
        .clone()
        .or_else(|| vcs.commit.as_ref().map(|c| t!("vcs-commit", commit = c).into()))?;
    Some(GitStatus {
        branch,
        changed: vcs.files.len(),
        conflicts: vcs.merge.as_ref().map(|m| m.conflicts.len() + m.others.len()),
    })
}

/// "3 conflicts", "1 conflict", "merge open".
pub fn conflicts_label(count: usize) -> SharedString {
    match count {
        0 => t!("conflicts-open"),
        n => t!("conflicts-count", count = n),
    }
}

/// What a conflict is about, and the file it is in.
pub fn place(conflict: &MergeConflict) -> (String, String) {
    let path = &conflict.path;
    // `value.arguments.package` is the argument `package` of what a declaration is set to, `head.arguments.at` the
    // argument `at` of a fact.
    let property = ["value.arguments.", "head.arguments."]
        .iter()
        .find_map(|call| conflict.property.strip_prefix(call))
        .unwrap_or(&conflict.property);
    let what = match (path.is_empty(), property.is_empty()) {
        (true, true) => t!("conflict-whole-file").into(),
        (true, false) => property.to_owned(),
        (false, true) => path.clone(),
        (false, false) => format!("{path} · {property}"),
    };
    let file = if conflict.file.is_empty() {
        t!("conflict-all-files").into()
    } else {
        conflict.file.clone()
    };
    (what, file)
}

/// The open merge with the choices made so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settling {
    merge: Option<OpenMerge>,
    choices: Vec<Option<MergeChoice>>,
}

impl Settling {
    /// Takes the merge as it is now. Choices stay with the conflicts that are still the same. Returns whether
    /// it is another merge.
    pub fn follow(&mut self, merge: Option<&OpenMerge>) -> bool {
        if self.merge.as_ref() == merge {
            return false;
        }
        let old = std::mem::take(self);
        let mut known: Vec<(MergeConflict, Option<MergeChoice>)> = old
            .merge
            .into_iter()
            .flat_map(|m| m.conflicts)
            .zip(old.choices)
            .collect();
        self.choices = merge
            .into_iter()
            .flat_map(|m| &m.conflicts)
            .map(|c| {
                let at = known.iter().position(|(k, _)| k == c)?;
                known.remove(at).1
            })
            .collect();
        self.merge = merge.cloned();
        true
    }

    pub fn merge(&self) -> Option<&OpenMerge> {
        self.merge.as_ref()
    }

    pub fn conflicts(&self) -> &[MergeConflict] {
        self.merge.as_ref().map_or(&[], |m| &m.conflicts)
    }

    pub fn choice(&self, at: usize) -> Option<&MergeChoice> {
        self.choices.get(at)?.as_ref()
    }

    /// Decides the conflict `at`; "both" only where it is possible.
    pub fn choose(&mut self, at: usize, choice: MergeChoice) {
        let both = self.conflicts().get(at).is_some_and(|c| c.both);
        if choice == MergeChoice::Both && !both {
            return;
        }
        if let Some(slot) = self.choices.get_mut(at) {
            *slot = Some(choice);
        }
    }

    pub fn decided(&self) -> usize {
        self.choices.iter().flatten().count()
    }

    /// What settles the merge, once everything is decided and there is a file the session can settle.
    pub fn answer(&self) -> Option<(MergeId, Vec<MergeChoice>)> {
        let merge = self.merge.as_ref().filter(|m| !m.files.is_empty())?;
        Some((merge.id, self.choices.iter().cloned().collect::<Option<_>>()?))
    }

    /// The text to start editing from: what is chosen, else ours, else theirs.
    pub fn draft(&self, at: usize) -> String {
        let Some(c) = self.conflicts().get(at) else {
            return String::new();
        };
        let (ours, theirs) = (c.ours.clone(), c.theirs.clone());
        match self.choice(at) {
            Some(MergeChoice::Text { text }) => text.clone(),
            Some(MergeChoice::Theirs) => theirs.unwrap_or_default(),
            Some(MergeChoice::Both) => {
                let (ours, theirs) = (ours.unwrap_or_default(), theirs.unwrap_or_default());
                format!("{}\n{theirs}", ours.trim_end_matches('\n'))
            }
            Some(MergeChoice::Ours) => ours.unwrap_or_default(),
            None => ours.or(theirs).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zap_protocol::FileMark;

    fn conflict(path: &str, both: bool) -> MergeConflict {
        MergeConflict {
            file: "src/main.zap".to_owned(),
            path: path.to_owned(),
            property: String::new(),
            base: None,
            ours: Some("mine\n".to_owned()),
            theirs: Some("yours".to_owned()),
            both,
        }
    }

    fn merge(id: u64, conflicts: Vec<MergeConflict>) -> OpenMerge {
        OpenMerge {
            id: MergeId(id),
            conflicts,
            files: vec!["src/main.zap".to_owned()],
            others: Vec::new(),
        }
    }

    #[test]
    fn a_merge_is_answered_when_everything_is_decided() {
        let mut s = Settling::default();
        assert!(s.follow(Some(&merge(1, vec![conflict("a", true), conflict("b", false)]))));
        assert_eq!((s.decided(), s.answer()), (0, None));
        s.choose(0, MergeChoice::Both);
        s.choose(1, MergeChoice::Both);
        assert_eq!(s.decided(), 1, "b has one place");
        s.choose(1, MergeChoice::Theirs);
        s.choose(7, MergeChoice::Ours);
        let choices = vec![MergeChoice::Both, MergeChoice::Theirs];
        assert_eq!(s.answer(), Some((MergeId(1), choices)));
        assert_eq!(
            (s.draft(0), s.draft(1)),
            ("mine\nyours".to_owned(), "yours".to_owned())
        );
    }

    #[test]
    fn choices_stay_with_the_conflicts_that_stay() {
        let mut s = Settling::default();
        s.follow(Some(&merge(1, vec![conflict("a", true), conflict("b", true)])));
        s.choose(1, MergeChoice::Theirs);
        assert!(!s.follow(Some(&merge(1, vec![conflict("a", true), conflict("b", true)]))));
        assert!(s.follow(Some(&merge(2, vec![conflict("b", true), conflict("c", true)]))));
        assert_eq!((s.choice(0), s.choice(1)), (Some(&MergeChoice::Theirs), None));
        assert!(s.follow(None));
        assert_eq!((s.conflicts().len(), s.answer()), (0, None));
    }

    #[test]
    fn a_merge_without_conflicts_needs_no_choice_and_one_of_other_files_has_no_answer() {
        let mut s = Settling::default();
        s.follow(Some(&merge(1, Vec::new())));
        assert_eq!(s.answer(), Some((MergeId(1), Vec::new())));
        s.follow(Some(&OpenMerge {
            files: Vec::new(),
            others: vec!["photo.png".to_owned()],
            ..merge(2, Vec::new())
        }));
        assert_eq!(s.answer(), None);
    }

    #[test]
    fn a_conflict_says_where_it_is() {
        let at = |path: &str, property: &str, file: &str| {
            place(&MergeConflict {
                file: file.to_owned(),
                property: property.to_owned(),
                ..conflict(path, false)
            })
        };
        let said = |what: &str, file: &str| (what.to_owned(), file.to_owned());
        assert_eq!(
            at("Main.r1", "value.arguments.value", "a.zap"),
            said("Main.r1 · value", "a.zap")
        );
        assert_eq!(
            at("place r1", "head.arguments.at", "a.pcb.zap"),
            said("place r1 · at", "a.pcb.zap")
        );
        assert_eq!(at("Main.r1", "", "a.zap"), said("Main.r1", "a.zap"));
        assert_eq!(at("", "line 2", "stock.csv"), said("line 2", "stock.csv"));
        assert_eq!(at("", "", "stock.csv"), said("the whole file", "stock.csv"));
        assert_eq!(at("Main.r1", "name", ""), said("Main.r1 · name", "all files"));
    }

    #[test]
    fn the_status_names_branch_or_commit() {
        assert_eq!(git_status(None), None);
        assert_eq!(git_status(Some(&VcsState::default())), None);
        let mut vcs = VcsState {
            commit: Some("0123456".to_owned()),
            files: vec![FileMark {
                path: "a.zap".to_owned(),
                state: MarkState::Modified,
            }],
            ..VcsState::default()
        };
        let detached = git_status(Some(&vcs)).unwrap();
        assert_eq!(
            (detached.branch.as_str(), detached.changed),
            ("commit 0123456", 1)
        );
        vcs.branch = Some("main".to_owned());
        vcs.merge = Some(merge(1, vec![conflict("a", true)]));
        let merging = git_status(Some(&vcs)).unwrap();
        assert_eq!((merging.branch.as_str(), merging.conflicts), ("main", Some(1)));
    }
}
