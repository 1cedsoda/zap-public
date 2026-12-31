//! What Git says of the project's files, told to the clients, and the conflicts of a merge it left open: found by
//! merging Git's three versions again by statement, settled by a person's choices, written and handed back for
//! staging. The adapter reads and stages; nothing here knows Git.

use std::sync::Arc;

use zap_base::num::hash::fnv1a64;
use zap_base::world::VPath;
use zap_lang::MAIN;
use zap_lang::project::{discover, is_std};
use zap_protocol::{
    FileMark, MergeChoice, MergeConflict, MergeId, OpenMerge, Reply, RequestId, ServerMessage, VcsState,
};

use super::{ClientId, Editor, Output, failed};
use crate::editor::codes;
use crate::merge::{self, Choice, Files, Unsettled};
use crate::ops::{FileChange, FileEdit, Submission, TextEdits};
use crate::rights::Actor;

/// The state of the repository around the project, as the adapter read it. Paths are project-relative.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VcsReport {
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub files: Vec<FileMark>,
    pub conflicts: Vec<ConflictReport>,
}

/// A file in conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictReport {
    pub path: String,
    /// `None` when a version is no text.
    pub versions: Option<Versions>,
    /// The file as it is on disk, with the marks Git put in.
    pub working: Option<String>,
}

/// The versions of a merge; a missing one is a side without the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Versions {
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// A file to stage, once the disk has this text (`None`: no such file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub path: String,
    pub text: Option<String>,
}

/// What the session knows of the repository.
#[derive(Debug, Default)]
pub(super) struct Repository {
    /// As told to the clients; `None` without a repository.
    state: Option<VcsState>,
    /// The files of the open merge.
    conflicts: Vec<(VPath, Versions, Option<String>)>,
}

impl Repository {
    /// The versions of the open merge, as the merge library takes them.
    fn versions(&self) -> [Files; 3] {
        let side = |text: fn(&Versions) -> &Option<String>| -> Files {
            self.conflicts
                .iter()
                .filter_map(|(path, v, _)| Some((path.to_string(), Arc::from(text(v).as_deref()?))))
                .collect()
        };
        [side(|v| &v.base), side(|v| &v.ours), side(|v| &v.theirs)]
    }

    /// Changes with every text of every side.
    fn id(&self) -> MergeId {
        let mut bytes = Vec::new();
        for (path, v, _) in &self.conflicts {
            for text in [
                Some(path.as_str()),
                v.base.as_deref(),
                v.ours.as_deref(),
                v.theirs.as_deref(),
            ] {
                bytes.push(u8::from(text.is_some()));
                let text = text.unwrap_or("");
                bytes.extend(text.len().to_le_bytes());
                bytes.extend(text.as_bytes());
            }
        }
        MergeId(fnv1a64(&bytes))
    }
}

impl Editor {
    /// What is known of the repository; `None` without one.
    pub fn vcs(&self) -> Option<&VcsState> {
        self.repository.state.as_ref()
    }

    pub(super) fn vcs_message(&self) -> Option<ServerMessage> {
        let state = Box::new(self.repository.state.clone()?);
        Some(ServerMessage::Vcs { state })
    }

    /// Takes in the state of the repository; the clients hear of it when it is another one.
    pub(super) fn vcs_changed(&mut self, report: Option<VcsReport>) -> Vec<Output> {
        let before = self.repository.state.take();
        self.repository.state = match report {
            Some(report) => Some(self.vcs_state(report, before.as_ref())),
            None => {
                self.repository.conflicts.clear();
                None
            }
        };
        if self.repository.state == before {
            return Vec::new();
        }
        let commit = |state: &Option<VcsState>| state.as_ref().map(|s| (s.branch.clone(), s.commit.clone()));
        if commit(&self.repository.state) != commit(&before) {
            self.comparisons.forget();
        }
        // Clients that knew of a repository learn that it is gone by an empty state.
        let state = Box::new(self.repository.state.clone().unwrap_or_default());
        self.clients
            .iter()
            .filter(|(_, c)| c.participant.is_some() && c.subscription.files)
            .map(|(id, _)| Output::Send(*id, ServerMessage::Vcs { state: state.clone() }))
            .collect()
    }

    fn vcs_state(&mut self, report: VcsReport, before: Option<&VcsState>) -> VcsState {
        let mut others = Vec::new();
        let mut conflicts = Vec::new();
        for file in report.conflicts {
            let path = VPath::new(&file.path)
                .ok()
                .filter(|p| !is_std(p))
                .filter(|_| discover::is_project_file(&file.path) || discover::is_document(&file.path));
            match (path, file.versions) {
                (Some(path), Some(versions)) => conflicts.push((path, versions, file.working)),
                _ => others.push(file.path),
            }
        }
        self.repository.conflicts = conflicts;
        let merge = (!self.repository.conflicts.is_empty() || !others.is_empty()).then(|| {
            let id = self.repository.id();
            let known = before.and_then(|b| b.merge.as_ref()).filter(|m| m.id == id);
            OpenMerge {
                id,
                conflicts: match known {
                    Some(known) => known.conflicts.clone(),
                    None => self.merge_conflicts(),
                },
                files: self
                    .repository
                    .conflicts
                    .iter()
                    .map(|(path, ..)| path.to_string())
                    .collect(),
                others,
            }
        });
        VcsState {
            branch: report.branch,
            commit: report.commit,
            files: report.files,
            merge,
        }
    }

    fn merge_conflicts(&self) -> Vec<MergeConflict> {
        let [base, ours, theirs] = self.repository.versions();
        merge::conflicts(MAIN, &base, &ours, &theirs)
            .into_iter()
            .map(|c| MergeConflict {
                both: c.takes_both(),
                file: c.file,
                path: c.path,
                property: c.property,
                base: c.base,
                ours: c.ours,
                theirs: c.theirs,
            })
            .collect()
    }

    /// Settles the open merge: the files change in one step that can be undone, are written, and then staged.
    pub(super) fn resolve(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        merge: MergeId,
        choices: Vec<MergeChoice>,
    ) -> Vec<Output> {
        let open = self.repository.state.as_ref().and_then(|s| s.merge.as_ref());
        if open.is_none_or(|open| open.id != merge) || self.repository.conflicts.is_empty() {
            let message = "the conflicts are other ones by now; look at them again".to_owned();
            return vec![failed(client, id, codes::STALE, message)];
        }
        let choices: Vec<Choice> = choices
            .into_iter()
            .map(|c| match c {
                MergeChoice::Ours => Choice::Ours,
                MergeChoice::Theirs => Choice::Theirs,
                MergeChoice::Both => Choice::Both,
                MergeChoice::Text { text } => Choice::Text(text),
            })
            .collect();
        let [base, ours, theirs] = self.repository.versions();
        let files = match merge::settle(MAIN, &base, &ours, &theirs, &choices) {
            Ok(files) => files,
            Err(problem) => return vec![failed(client, id, codes::UNSETTLED, unsettled(&problem))],
        };
        let edits = match self.settling_edits(&files) {
            Ok(edits) => edits,
            Err(message) => return vec![failed(client, id, codes::BAD_EDIT, message)],
        };
        let submission = Submission {
            intent: Some("settle merge conflicts".to_owned()),
            ..Submission::of(by)
        };
        if let Err(problem) = self.session.submit_text(submission, edits) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let paths: Vec<VPath> = self
            .repository
            .conflicts
            .iter()
            .map(|(p, ..)| p.clone())
            .collect();
        let news = self.publish();
        let ready = self.unwritten().filter(|p| paths.contains(p)).cloned().collect();
        let mut out = self.write_files(ready);
        out.extend(news);
        let settled = paths
            .iter()
            .map(|path| Settled {
                path: path.to_string(),
                text: files.get(path.as_str()).map(|t| t.to_string()),
            })
            .collect();
        out.push(Output::Stage {
            client,
            id,
            files: settled,
        });
        out
    }

    /// The change that makes the working state of the conflicted files what was settled.
    fn settling_edits(&mut self, files: &Files) -> Result<TextEdits, String> {
        let mut out = TextEdits::new();
        for (path, _, working) in self.repository.conflicts.clone() {
            // A document nobody opened is taken in first, as it is on disk: then it changes like any other file.
            if let Some(text) = working.filter(|_| !self.holds(&path) && !self.is_source_path(&path)) {
                self.take_document(&path, text);
            }
            let there = self.session.project().text(&path);
            match (there, files.get(path.as_str())) {
                (Some(old), Some(new)) => out
                    .push_edits(&path, merge::edits(&old, new))
                    .map_err(|d| d.message)?,
                (None, Some(new)) => out.push_create(&path, new.to_string()).map_err(|d| d.message)?,
                (Some(old), None) => out.files.push(FileEdit {
                    path,
                    change: FileChange::Delete(old),
                }),
                (None, None) => {}
            }
        }
        out.files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// Holds the text of a document from now on, which is no change of the session: nobody has seen it yet.
    pub(super) fn take_document(&mut self, path: &VPath, text: String) -> bool {
        if self.session.load(path, text.as_str()).is_err() {
            return false;
        }

        self.documents.loaded.insert(path.clone());
        self.agreed.insert(path.clone(), (text, self.revision));
        true
    }

    /// The adapter staged the files, or says why not.
    pub(super) fn staged(&self, client: ClientId, id: RequestId, result: Result<(), String>) -> Vec<Output> {
        match result {
            Ok(()) => {
                let reply = Reply::Done {
                    revision: self.revision,
                    findings: Vec::new(),
                    written: Vec::new(),
                    notes: Vec::new(),
                };
                vec![Output::Send(client, ServerMessage::Reply { id, reply })]
            }
            Err(why) => {
                let message = format!("the files are settled but not staged: {why}");
                vec![failed(client, id, codes::NOT_STAGED, message)]
            }
        }
    }
}

fn unsettled(problem: &Unsettled) -> String {
    match problem {
        Unsettled::Count { conflicts, choices } => {
            format!("there are {conflicts} conflicts and {choices} choices")
        }
        Unsettled::Both(i) => format!("conflict {} has room for one of the two only", i + 1),
        Unsettled::Name(i) => format!("the name chosen in conflict {} is no name", i + 1),
        Unsettled::Syntax(files) => format!("with these choices `{}` does not parse", files.join("`, `")),
    }
}
