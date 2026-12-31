//! The files of the projects this one depends on. The session shows them and never changes them: they are listed with the
//! documents, opened like one, and read again when they change on disk ([`super::Input::Dependencies`]).

use std::collections::BTreeMap;

use zap_base::world::{Root, RootedPath};
use zap_build::BuildOptions;
use zap_protocol::{
    Cause, Change, DependencyFile, DocumentInfo, FileDelta, FileState, RequestId, ServerMessage,
};

use super::{ClientId, Dependencies, Editor, Output};

/// By the path a client names them with (`../blocks/src/ldo.zap`).
pub(super) type Files = BTreeMap<String, (RootedPath, Vec<u8>)>;

pub(super) fn by_name(files: &[(RootedPath, Vec<u8>)]) -> Files {
    let named = files
        .iter()
        .map(|(path, data)| (path.to_string(), (path.clone(), data.clone())));
    named.collect()
}

impl Editor {
    pub(super) fn dependency_infos(&self) -> Vec<DocumentInfo> {
        let names = self.options.links.names();
        let infos = self.dependencies.iter().map(|(path, (file, data))| {
            let name = match &file.root {
                Root::Dependency(id) => names.get(id),
                _ => None,
            };
            DocumentInfo {
                path: path.clone(),
                bytes: u64::try_from(data.len()).unwrap_or(u64::MAX),
                read_only: true,
                dependency: name.map(|name| DependencyFile {
                    name: name.clone(),
                    path: file.path.to_string(),
                }),
            }
        });
        infos.collect()
    }

    /// A file with text; a drawing or model that has none cannot be opened.
    pub(super) fn dependency(&self, path: &str) -> Option<FileState> {
        let (_, data) = self.dependencies.get(path)?;
        Some(FileState {
            path: path.to_owned(),
            text: String::from_utf8(data.clone()).ok()?,
        })
    }

    pub(super) fn open_dependency(&mut self, client: ClientId, id: RequestId, path: &str) -> Option<Output> {
        let file = self.dependency(path)?;
        if let Some(c) = self.clients.get_mut(&client) {
            c.open_dependencies.insert(path.to_owned());
        }
        Some(Output::Send(client, ServerMessage::Opened { id, file }))
    }

    /// Takes the dependencies as they are on disk now, and tells everybody what that changes.
    pub(super) fn dependencies_changed(&mut self, now: Dependencies) -> Vec<Output> {
        let files = by_name(&now.files);
        if files == self.dependencies
            && now.modules == self.dependency_modules
            && now.links == self.options.links
        {
            return Vec::new();
        }
        let listed = self.dependency_infos();
        let before = std::mem::replace(&mut self.dependencies, files);
        let modules_before = std::mem::replace(&mut self.dependency_modules, now.modules.clone());
        self.options = BuildOptions {
            name: self.options.name.clone(),
            models: self.options.models.clone(),
            libraries: self.options.libraries.clone(),
            context: self.options.context.clone(),
            module: self.options.module.clone(),
            code: self.options.code.clone(),
            releases: self.options.releases.clone(),
            ..BuildOptions::linked(now.links.clone())
        };
        let gone = before.values().map(|(path, _)| path);
        let gone = gone.chain(modules_before.iter().map(|(path, _)| path));
        self.session
            .set_dependencies(gone, now.contents(), now.links.clone());

        let rebuilt = self.rebuild();

        let changed: Vec<FileDelta> = before
            .iter()
            .filter(|(path, (_, text))| self.dependencies.get(*path).is_none_or(|(_, new)| new != text))
            .map(|(path, _)| FileDelta {
                path: path.clone(),
                change: match self.dependency(path) {
                    Some(FileState { text, .. }) => Change::Create { text },
                    None => Change::Delete,
                },
            })
            .collect();
        let mut out = match self.dependency_infos() == listed {
            true => Vec::new(),
            false => self.tell_documents(),
        };
        out.extend(self.tell(&rebuilt, &Cause::Disk, |c| {
            let files = changed.iter().filter(|f| c.open_dependencies.contains(&f.path));
            files.cloned().collect()
        }));
        out
    }
}
