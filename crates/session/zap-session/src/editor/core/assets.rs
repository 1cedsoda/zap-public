//! The files a design names that are no sources: drawings (`import_shape`) and models (`step`). Their bytes are part of
//! the working state, so that every build reads them, but no text of the session: loading one is no revision and no step
//! of an undo history, and nothing is written back.
//!
//! A design that names a listed document the working state does not hold asks for it ([`Output::Load`]), and is analyzed
//! again when it is there. A document that somebody opened is held as its text instead ([`super::documents`]).

use std::collections::BTreeMap;

use zap_base::diag::TextEdit;
use zap_base::world::{Root, VPath};
use zap_lang::project::{discover, is_std};
use zap_protocol::drawing::MAX_FILE;
use zap_protocol::{
    Apply, Cause, ClientMessage, Delta, Exchange, FileData, OpGroup, Query, QueryResult, Request, RequestId,
    ViewKey,
};

use super::{ClientId, DocumentChange, Editor, Output, done, failed};
use crate::editor::views::changed;
use crate::editor::{codes, drawing, exchange};
use crate::ops::{Submission, TextEdits};
use crate::rights::{self, Act, Actor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asset {
    /// Asked for; nobody hears that it is missing meanwhile.
    Loading,
    Held,
    /// It could not be read. It is asked for again when it changes.
    Unreadable,
}

/// A request about a file that is being read.
#[derive(Debug)]
struct Waiting {
    client: ClientId,
    message: ClientMessage,
}

#[derive(Debug, Default)]
pub(super) struct Assets {
    files: BTreeMap<VPath, Asset>,
    /// Those to ask the adapter for next.
    wanted: Vec<VPath>,
    waiting: BTreeMap<VPath, Vec<Waiting>>,
}

impl Assets {
    pub(super) fn are_loading(&self) -> bool {
        self.files.values().any(|a| *a == Asset::Loading)
    }

    /// Whether it was asked for, whatever became of it.
    pub(super) fn contains(&self, path: &VPath) -> bool {
        self.files.contains_key(path)
    }

    /// The text of a document stands for the file from now on, or the file is gone.
    pub(super) fn release(&mut self, path: &VPath) {
        self.files.remove(path);
    }

    fn load(&mut self, path: &VPath) -> Output {
        let asset = self.files.entry(path.clone()).or_insert(Asset::Loading);
        if *asset == Asset::Unreadable {
            *asset = Asset::Loading;
        }
        Output::Load {
            path: path.to_string(),
        }
    }
}

impl Editor {
    /// Whether the design of the current text was made from the file, or misses it.
    pub(super) fn design_reads(&self, path: &VPath) -> bool {
        let design = self.build.as_ref().and_then(|b| b.design());
        design.is_some_and(|d| {
            let mut own = d.reads.keys().filter(|read| read.root == Root::Project);
            own.any(|read| read.path == *path)
        })
    }

    /// Notes which documents the design names and nobody read yet; [`Editor::load_assets`] asks for them.
    pub(super) fn want_assets(&mut self) {
        let Some(design) = self.build.as_ref().and_then(|b| b.design()) else {
            return;
        };
        let missing = design.reads.iter().filter(|(_, content)| content.is_none());
        let missing: Vec<VPath> = missing
            .filter(|(path, _)| path.root == Root::Project)
            .map(|(path, _)| path.path.clone())
            .filter(|path| self.documents.contains(path) && !self.assets.contains(path))
            .collect();
        for path in missing {
            self.assets.files.insert(path.clone(), Asset::Loading);
            self.assets.wanted.push(path);
        }
    }

    pub(super) fn load_assets(&mut self) -> Vec<Output> {
        self.want_assets();
        let wanted = std::mem::take(&mut self.assets.wanted);
        wanted.iter().map(|path| self.assets.load(path)).collect()
    }

    /// A file that was asked for before is another one now, or gone.
    pub(super) fn asset_changed(&mut self, path: &VPath, exists: bool) -> Vec<Output> {
        if exists {
            return vec![self.assets.load(path)];
        }
        self.assets.release(path);
        self.session.unload(path);
        if self.design_reads(path) {
            self.refresh()
        } else {
            Vec::new()
        }
    }

    /// Takes in a file the adapter read ([`Output::Load`]), or why it could not.
    pub(super) fn asset_read(&mut self, path: &str, data: Result<Vec<u8>, String>) -> Vec<Output> {
        let Ok(path) = VPath::new(path) else {
            return Vec::new();
        };
        let waiting = self.assets.waiting.remove(&path).unwrap_or_default();
        let before = self.assets.files.get(&path).copied();
        let mut out = Vec::new();
        // Of a document that somebody opened meanwhile, the design reads the text.
        if before.is_some() && !self.documents.loaded.contains(&path) {
            let (now, changed) = match &data {
                Ok(bytes) if self.session.bytes(&path).as_ref() == Some(bytes) => (Asset::Held, false),
                Ok(bytes) => match self.session.load(&path, bytes.clone()) {
                    Ok(()) => (Asset::Held, true),
                    Err(_) => (Asset::Unreadable, false),
                },
                Err(_) => (Asset::Unreadable, self.session.unload(&path)),
            };
            self.assets.files.insert(path.clone(), now);
            if (changed || before == Some(Asset::Loading)) && self.design_reads(&path) {
                out.extend(self.refresh());
            }
        }
        for Waiting { client, message } in waiting {
            match (&data, &message.request) {
                (Ok(bytes), Request::Query(query)) => out.push(self.drawn(client, message.id, query, bytes)),
                (Err(why), Request::Query(_)) => {
                    let message_text = format!("`{path}`: {why}");
                    out.push(failed(client, message.id, codes::UNREADABLE, message_text));
                }
                // An operation is judged without the file; another it names may still be on its way.
                _ => out.extend(self.request(client, message)),
            }
        }
        out
    }

    /// Reads a document first that an operation names and nobody read yet, whether a source names it or not: the operation
    /// is judged by what the design becomes. Then the request is taken up again.
    pub(super) fn load_for(
        &mut self,
        client: ClientId,
        id: RequestId,
        request: &Apply,
    ) -> Option<Vec<Output>> {
        // Whichever operation it is and wherever it has the name; a file read in vain costs only the reading.
        let text = zap_protocol::encode(&request.ops).ok()?;
        let path = self.documents.paths().find(|path| {
            let name = path.components().last().unwrap_or_default();
            name.contains('.')
                && text.contains(name)
                && !self.documents.loaded.contains(path)
                && !self.assets.contains(path)
        })?;
        let path = path.clone();
        let request = Request::Apply(request.clone());
        Some(self.wait_for(&path, client, ClientMessage { id, request }))
    }

    fn wait_for(&mut self, path: &VPath, client: ClientId, message: ClientMessage) -> Vec<Output> {
        let waiting = self.assets.waiting.entry(path.clone()).or_default();
        waiting.push(Waiting { client, message });
        if waiting.len() > 1 {
            return Vec::new();
        }
        vec![self.assets.load(path)]
    }

    /// Analyzes the same texts again, since a file they name is another one, and tells what came of it.
    pub(super) fn refresh(&mut self) -> Vec<Output> {
        let old_findings = std::mem::take(&mut self.findings);
        let old_scenes = std::mem::take(&mut self.scenes);
        self.analyze();
        let mut scenes = BTreeMap::new();
        for (view, old) in old_scenes {
            let new = match view {
                ViewKey::File { .. } | ViewKey::Diff { .. } => None,
                _ => self.build_view(&view),
            };
            let new = new.unwrap_or_else(|| old.clone());
            if let Some(delta) = changed(&old, &new) {
                scenes.insert(view.clone(), delta);
            }
            self.scenes.insert(view, new);
        }
        self.want_rules();
        let findings = (self.findings != old_findings).then(|| self.findings.clone());
        if findings.is_none() && scenes.is_empty() {
            return Vec::new();
        }
        let delta = Delta {
            base: self.revision,
            revision: self.revision,
            cause: Cause::Asset,
            files: Vec::new(),
            findings,
            scenes: Vec::new(),
            proposals: None,
            checking: self.is_checking(),
        };
        self.broadcast(delta, &scenes)
    }

    // ---- questions and new files --------------------------------------------------------------------------------------------

    /// Answers [`Query::Drawing`], after the adapter read the file if nobody did.
    pub(super) fn ask_drawing(&mut self, client: ClientId, id: RequestId, query: &Query) -> Vec<Output> {
        let Query::Drawing { path, data, .. } = query else {
            return Vec::new();
        };
        let path = match (path, data) {
            (None, Some(FileData(bytes))) => return vec![self.drawn(client, id, query, bytes)],
            (Some(path), None) => path,
            _ => {
                return vec![failed(
                    client,
                    id,
                    codes::BAD_QUERY,
                    drawing::ONE_SOURCE.to_owned(),
                )];
            }
        };
        let known = VPath::new(path).ok();
        if let Some(bytes) = known.as_ref().and_then(|p| self.session.bytes(p)) {
            return vec![self.drawn(client, id, query, &bytes)];
        }
        let Some(path) = known.filter(|p| self.documents.contains(p)) else {
            let message = format!("the project has no file `{path}`");
            return vec![failed(client, id, codes::UNREADABLE, message)];
        };
        let request = Request::Query(query.clone());
        self.wait_for(&path, client, ClientMessage { id, request })
    }

    fn drawn(&self, client: ClientId, id: RequestId, query: &Query, bytes: &[u8]) -> Output {
        match drawing::answer(bytes, query) {
            Ok(info) => self.answer(client, id, true, QueryResult::Drawing(Box::new(info))),
            Err(no) => failed(client, id, no.code, no.message),
        }
    }

    /// Has the adapter write the file of a [`zap_protocol::Request::AddFile`].
    pub(super) fn add_file(
        &self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        path: String,
        FileData(data): FileData,
    ) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::AddFile(&path)) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let is_own = VPath::new(&path).is_ok_and(|p| p.to_string() == path && !is_std(&p));
        let of_a_tool = discover::is_generated(&path) || discover::is_project_data(&path);
        if !is_own || of_a_tool || !discover::is_document(&path) {
            let message = format!("`{path}` is no place for a file of another program");
            return vec![failed(client, id, codes::BAD_FILE, message)];
        }
        vec![Output::Create {
            client,
            id,
            path,
            data,
        }]
    }

    /// Proposes what a message from mechanical design changes ([`zap_protocol::Request::Exchange`]).
    pub(super) fn exchange(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        message: Exchange,
    ) -> Vec<Output> {
        let refuse = |code, message| vec![failed(client, id, code, message)];
        // Before anything is read for somebody who may not even propose.
        if let Err(problem) = rights::admit(by, Act::Change(&[OpGroup::Text].into())) {
            return refuse(problem.code.as_str(), problem.message);
        }
        let given = match &message.data {
            Some(FileData(data)) => data.clone(),
            None => {
                let known = VPath::new(&message.name).ok();
                let Some(file) = known.filter(|p| self.documents.contains(p)) else {
                    let what = format!("the project has no file `{}`", message.name);
                    return refuse(codes::UNREADABLE, what);
                };
                match self.session.bytes(&file) {
                    Some(bytes) => bytes,
                    None if matches!(self.assets.files.get(&file), Some(Asset::Unreadable)) => {
                        return refuse(codes::UNREADABLE, format!("`{file}` cannot be read"));
                    }
                    None => {
                        let request = Request::Exchange(message);
                        return self.wait_for(&file, client, ClientMessage { id, request });
                    }
                }
            }
        };
        if given.len() > MAX_FILE {
            let what = format!("`{}` is larger than {} MB", message.name, MAX_FILE >> 20);
            return refuse(codes::BAD_FILE, what);
        }
        let Ok(path) = VPath::new(exchange::BOARD_FILE) else {
            return Vec::new();
        };
        let is_broken = matches!(self.assets.files.get(&path), Some(Asset::Unreadable));
        let is_known = self.documents.contains(&path) && !is_broken;
        if is_known && self.session.bytes(&path).is_none() {
            let request = Request::Exchange(message);
            return self.wait_for(&path, client, ClientMessage { id, request });
        }
        match self.exchanged(&path, &message.name, &given) {
            Ok((edits, intent)) => {
                let submission = Submission {
                    by: by.clone(),
                    base: None,
                    live: false,
                    propose: true,
                    intent: Some(intent),
                };
                let result = self.session.submit_text(submission, edits);
                self.after(client, id, result)
            }
            Err((code, message)) => vec![failed(client, id, code, message)],
        }
    }

    /// The changes of the sources and of the file of the board, and what they are.
    fn exchanged(
        &self,
        path: &VPath,
        name: &str,
        given: &[u8],
    ) -> Result<(TextEdits, String), (&'static str, String)> {
        let project = self.session.project();
        // Compared with the design as it is now, not as it was before the last mistake.
        let build = self
            .build
            .as_ref()
            .filter(|b| b.elaborated().elaborated && b.design().is_some());
        let build = build.ok_or_else(|| {
            let message = "a board is compared with a design without errors".to_owned();
            (codes::NO_DESIGN, message)
        })?;
        let texts: Vec<String> = self.paths.iter().filter_map(|p| project.text(p)).collect();
        let target = exchange::Target {
            build,
            root: zap_lang::MAIN,
            texts: &texts,
        };
        let known = self.session.bytes(path);
        let incoming = exchange::incoming(&target, given, known.as_deref())
            .map_err(|e| (codes::UNREADABLE, format!("`{name}`: {e}")))?;
        let mut left_out = incoming.left_out;
        let mut said = Vec::new();
        let mut ops = Vec::new();
        for change in incoming.changes {
            // One the source has no way to say must not hold up the others.
            let tried = [ops.clone(), change.ops.clone()].concat();
            match self.session.check(&tried) {
                Ok(_) => {
                    ops = tried;
                    said.push(change.what);
                }
                Err(problem) => left_out.push(format!("{}: {}", change.what, problem.message)),
            }
        }
        let refused = |d: zap_base::diag::Diagnostic| (codes::BAD_EDIT, d.message);
        let mut edits = match ops.is_empty() {
            true => TextEdits::new(),
            false => self.session.check(&ops).map_err(refused)?.edits,
        };
        match project.text(path) {
            None => edits.push_create(path, incoming.file).map_err(refused)?,
            Some(old) if old != incoming.file => {
                let whole = TextEdit {
                    start: 0,
                    end: u32::try_from(old.len()).unwrap_or(u32::MAX),
                    insert: incoming.file,
                };
                edits.push_edits(path, vec![whole]).map_err(refused)?;
            }
            Some(_) => {}
        }
        let changed = match said.is_empty() {
            true => "changes nothing in the design".to_owned(),
            false => format!("changes {}", said.join(", ")),
        };
        let mut intent = format!("mechanical design ({name}) {changed}");
        if !left_out.is_empty() {
            intent.push_str(&format!(". Not taken over: {}", left_out.join("; ")));
        }
        Ok((edits, intent))
    }

    /// Has the adapter write the document of a [`zap_protocol::Request::AddDocument`], unless it is there.
    pub(super) fn add_document(
        &self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        template: String,
    ) -> Vec<Output> {
        let build = self.design.as_ref().or(self.build.as_ref());
        let context = build.and_then(|b| b.context_name());
        let path = zap_protocol::document::path(&template, context.as_deref());
        if let Err(problem) = rights::admit(by, Act::AddFile(&path)) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        if !zap_protocol::document::TEMPLATES.contains(&template.as_str()) {
            let message = format!("there is no template `{template}`");
            return vec![failed(client, id, codes::BAD_FILE, message)];
        }
        if VPath::new(&path).is_ok_and(|p| self.documents.contains(&p)) {
            return vec![done(client, id, self.revision)];
        }
        vec![Output::CreateDocument {
            client,
            id,
            path,
            template,
            project: build.map_or(self.name.as_str(), |b| b.name()).to_owned(),
            context,
        }]
    }

    /// The adapter wrote the file, or says why not.
    pub(super) fn file_created(
        &mut self,
        client: ClientId,
        id: RequestId,
        path: String,
        result: Result<u64, String>,
    ) -> Vec<Output> {
        match result {
            Err(why) => vec![failed(client, id, codes::BAD_FILE, format!("`{path}`: {why}"))],
            Ok(bytes) => {
                // The watcher tells of it too, but later than an operation that names the file.
                let bytes = Some(bytes);
                let mut out = self.documents_changed(vec![DocumentChange { path, bytes }]);
                out.push(done(client, id, self.revision));
                out
            }
        }
    }
}
