//! The client's copy of the session: files, findings, scenes and participants at one revision, kept
//! current by applying the server's snapshots and deltas.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Report;
use zap_base::diag::TextEdit;
use zap_protocol::{
    Change, ContextList, Delta, DependencyFile, FileState, ModuleInfo, Participant, Proposal, Revision,
    SceneSnapshot, Snapshot, Solids, VcsState, ViewKey,
};

/// What the client knows of the session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replica {
    pub revision: Revision,
    /// By path.
    pub files: BTreeMap<String, FileState>,
    /// The other files of the project's directory with their size on disk. `files` has the text of those this
    /// client opened.
    pub documents: BTreeMap<String, u64>,
    /// Those of `documents` nobody edits here.
    pub read_only: BTreeSet<String>,
    /// Those of `documents` that belong to a project this one depends on.
    pub dependencies: BTreeMap<String, DependencyFile>,
    /// What Git says of the files; `None` for a project outside a repository.
    pub vcs: Option<VcsState>,
    /// The contexts of the project and what the session builds.
    pub contexts: ContextList,
    /// The WebAssembly modules the program names, by path.
    pub modules: Vec<ModuleInfo>,
    pub findings: Vec<Report>,
    /// Rules still run in the background; `findings` are not complete.
    pub checking: bool,
    pub scenes: BTreeMap<ViewKey, SceneSnapshot>,
    pub participants: Vec<Participant>,
    /// The open proposals, oldest first.
    pub proposals: Vec<Proposal>,
}

impl Replica {
    /// Replaces what the snapshot covers.
    pub fn reset(&mut self, snapshot: Snapshot) {
        self.revision = snapshot.revision;
        self.files = snapshot
            .files
            .unwrap_or_default()
            .into_iter()
            .map(|f| (f.path.clone(), f))
            .collect();
        self.findings = snapshot.findings.unwrap_or_default();
        self.checking = snapshot.checking;
        self.proposals = snapshot.proposals;
        let mut before = std::mem::take(&mut self.scenes);
        let scenes = snapshot.scenes.into_iter().map(|scene| {
            let mut scene = Arc::unwrap_or_clone(scene);
            // Who has solids gets the new ones right after this; until then a 3D view shows those it had.
            if let Some(before) = before.remove(&scene.view) {
                (scene.meshes, scene.bodies) = (before.meshes, before.bodies);
            }
            (scene.view.clone(), scene)
        });
        self.scenes = scenes.collect();
    }

    pub fn put_solids(&mut self, solids: Vec<Arc<Solids>>) {
        for solids in solids {
            if let Some(scene) = self.scenes.get_mut(&solids.view) {
                scene.put_solids(Arc::unwrap_or_clone(solids));
            }
        }
    }
    /// Applies a delta that starts at this replica's revision. Returns `false` (and changes nothing) for a
    /// delta from another revision or one whose text changes do not fit: the replica then needs a new
    /// snapshot.
    pub fn apply(&mut self, delta: &Delta) -> bool {
        if delta.base != self.revision {
            return false;
        }
        let mut files = self.files.clone();
        for file in &delta.files {
            match &file.change {
                Change::Delete => {
                    files.remove(&file.path);
                }
                Change::Create { text } => {
                    files.insert(
                        file.path.clone(),
                        FileState {
                            path: file.path.clone(),
                            text: text.clone(),
                        },
                    );
                }
                Change::Edit { edits } => {
                    let Some(state) = files.get_mut(&file.path) else {
                        return false;
                    };
                    let edits: Vec<TextEdit> = edits
                        .iter()
                        .map(|r| TextEdit {
                            start: r.start,
                            end: r.end,
                            insert: r.insert.clone(),
                        })
                        .collect();
                    let Some(text) = zap_base::diag::edits::apply(&state.text, &edits) else {
                        return false;
                    };
                    state.text = text;
                }
            }
        }
        self.files = files;
        if let Some(findings) = &delta.findings {
            self.findings = findings.clone();
        }
        if let Some(proposals) = &delta.proposals {
            self.proposals = proposals.clone();
        }
        for scene in &delta.scenes {
            if let Some(snapshot) = self.scenes.get_mut(&scene.view) {
                snapshot.apply(scene);
            }
        }
        self.checking = delta.checking;
        self.revision = delta.revision;
        true
    }

    /// Whether nobody edits the file here: it is generated, or of a dependency.
    pub fn is_read_only(&self, path: &str) -> bool {
        // Std comes with zap; its files are shown and never listed.
        self.read_only.contains(path) || path.starts_with("std/")
    }

    /// The text of a file.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(|f| f.text.as_str())
    }
}
