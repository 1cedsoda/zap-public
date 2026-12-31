//! The files of the project's directory that are no sources: which there are, and the texts of those someone
//! opened. An opened document is edited, undone, written and followed on disk like a source, but only clients
//! that opened it hear of it, and only project data (`zap.lock`, `supply/`) is analyzed again for it.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::world::VPath;
use zap_lang::project::{discover, is_std};
use zap_protocol::{DocumentInfo, FileState, RequestId, ServerMessage};

use super::{ClientId, Editor, Output, failed};
use crate::editor::codes;
use crate::ops::TextEdits;
use crate::rights::Actor;

/// A file of the directory that is no source: its size on disk now, or `None` when it is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentChange {
    pub path: String,
    pub bytes: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Documents {
    /// By path, with the size on disk.
    listed: BTreeMap<VPath, u64>,
    /// Those whose text the working state holds.
    pub(super) loaded: BTreeSet<VPath>,
    /// Who waits for the text of a file being read.
    waiting: BTreeMap<VPath, Vec<(ClientId, RequestId)>>,
}

impl Documents {
    pub(super) fn contains(&self, path: &VPath) -> bool {
        self.listed.contains_key(path)
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &VPath> {
        self.listed.keys()
    }

    /// A document whose text came with the project.
    pub(super) fn add_loaded(&mut self, path: VPath, text: &str) {
        self.listed
            .insert(path.clone(), u64::try_from(text.len()).unwrap_or(u64::MAX));
        self.loaded.insert(path);
    }

    fn infos(&self) -> Vec<DocumentInfo> {
        self.listed
            .iter()
            .map(|(path, bytes)| DocumentInfo {
                path: path.to_string(),
                bytes: *bytes,
                read_only: discover::is_generated(&path.to_string()),
                dependency: None,
            })
            .collect()
    }
}

impl Editor {
    /// The documents of the project's directory in path order, then the files of its dependencies.
    pub fn documents(&self) -> Vec<DocumentInfo> {
        let mut infos = self.documents.infos();
        infos.extend(self.dependency_infos());
        infos
    }

    pub(super) fn documents_message(&self) -> ServerMessage {
        ServerMessage::Documents {
            documents: self.documents(),
        }
    }

    /// Whether `path` may be changed by a client: a document it can have opened that no tool generates.
    pub(super) fn is_editable_document(&self, path: &VPath) -> bool {
        self.documents.loaded.contains(path) && !discover::is_generated(&path.to_string())
    }

    fn opened(&mut self, client: ClientId, id: RequestId, path: &VPath) -> Output {
        let Some(text) = self.session.project().text(path) else {
            return failed(client, id, codes::UNREADABLE, format!("`{path}` is gone"));
        };
        if let Some(c) = self.clients.get_mut(&client) {
            c.open.insert(path.clone());
        }
        let file = FileState {
            path: path.to_string(),
            text,
        };
        Output::Send(client, ServerMessage::Opened { id, file })
    }

    /// The text of a file of std, which the statement of a part may lead to. It is the compiler's: nobody
    /// changes it, and no list of the project's files has it.
    fn std_text(&self, path: &VPath) -> Option<String> {
        if !is_std(path) {
            return None;
        }
        let world = self.build.as_ref()?.world();
        let file = world.resolve(&zap_base::world::Root::Project, path).ok()?;
        Some(world.source(file).ok()?.text().to_owned())
    }

    /// Answers [`zap_protocol::Request::Open`], at once when the text is here, else after the adapter read it.
    pub(super) fn open_document(&mut self, client: ClientId, id: RequestId, path: &str) -> Vec<Output> {
        let unknown = || {
            vec![failed(
                client,
                id,
                codes::UNREADABLE,
                format!("the project has no file `{path}`"),
            )]
        };
        if let Some(opened) = self.open_dependency(client, id, path) {
            return vec![opened];
        }
        let Ok(vpath) = VPath::new(path) else {
            return unknown();
        };
        if let Some(text) = self.std_text(&vpath) {
            let file = FileState {
                path: path.to_owned(),
                text,
            };
            return vec![Output::Send(client, ServerMessage::Opened { id, file })];
        }
        if self.paths.contains(&vpath) || self.documents.loaded.contains(&vpath) {
            return vec![self.opened(client, id, &vpath)];
        }
        if !self.documents.contains(&vpath) {
            return unknown();
        }
        let waiting = self.documents.waiting.entry(vpath).or_default();
        waiting.push((client, id));
        if waiting.len() > 1 {
            return Vec::new();
        }
        vec![Output::Read {
            path: path.to_owned(),
        }]
    }

    /// Takes in which documents there are now. Those whose text is held are read again.
    pub(super) fn documents_changed(&mut self, changes: Vec<DocumentChange>) -> Vec<Output> {
        let before = self.documents.listed.clone();
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for change in changes {
            let Ok(path) = VPath::new(&change.path) else {
                continue;
            };
            if !discover::is_document(&change.path) || is_std(&path) {
                continue;
            }
            match change.bytes {
                Some(bytes) => {
                    if self.assets.contains(&path) && !self.documents.loaded.contains(&path) {
                        out.extend(self.asset_changed(&path, true));
                    }
                    // Project data is part of the design: it is read as soon as it is there.
                    if self.documents.loaded.contains(&path) || discover::is_project_data(&change.path) {
                        out.push(Output::Read { path: change.path });
                    }
                    self.documents.listed.insert(path, bytes);
                }
                None => {
                    self.documents.listed.remove(&path);
                    if self.documents.loaded.contains(&path) {
                        gone.push((path, None));
                    } else if self.assets.contains(&path) {
                        out.extend(self.asset_changed(&path, false));
                    }
                }
            }
        }
        out.extend(self.absorb(&Actor::disk(), gone));
        if self.documents.listed != before {
            out.extend(self.tell_documents());
        }
        out
    }

    pub(super) fn tell_documents(&self) -> Vec<Output> {
        let message = self.documents_message();
        self.clients
            .iter()
            .filter(|(_, c)| c.participant.is_some() && c.subscription.files)
            .map(|(id, _)| Output::Send(*id, message.clone()))
            .collect()
    }

    /// Takes in the text of a document the adapter read, or why it could not.
    pub(super) fn document_read(&mut self, path: &str, read: Result<String, String>) -> Vec<Output> {
        let Ok(path) = VPath::new(path) else {
            return Vec::new();
        };
        let waiting = self.documents.waiting.remove(&path).unwrap_or_default();
        let text = match read {
            Ok(text) => text,
            Err(why) => {
                return waiting
                    .into_iter()
                    .map(|(client, id)| failed(client, id, codes::UNREADABLE, format!("`{path}`: {why}")))
                    .collect();
            }
        };
        let mut out = Vec::new();
        if self.documents.loaded.contains(&path) || discover::is_project_data(&path.to_string()) {
            // A change others may see: one step like any change on disk. New project data is one too.
            self.documents.loaded.insert(path.clone());
            out.extend(self.absorb(&Actor::disk(), vec![(path.clone(), Some(text))]));
        } else if self.documents.contains(&path) {
            let changed = !self.session.project().has_text(&path, Some(&text));
            self.assets.release(&path);
            if self.take_document(&path, text) && changed && self.design_reads(&path) {
                out.extend(self.refresh());
            }
        }
        for (client, id) in waiting {
            out.push(self.opened(client, id, &path));
        }
        out
    }

    /// Whether `edits` change what the analysis reads.
    pub(super) fn changes_design(&self, edits: &TextEdits) -> bool {
        edits
            .files
            .iter()
            .any(|f| discover::is_loaded(&f.path.to_string()) || self.design_reads(&f.path))
    }
}
