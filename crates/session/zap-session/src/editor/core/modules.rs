//! The WebAssembly modules of the project: their bytes as the adapter read them, where they stand, and a person's word
//! that one may run (docs 19, "Security of imported code").

use std::collections::BTreeMap;

use zap_base::diag::TextEdit;
use zap_base::world::{ContentHash, VPath};
use zap_build::modules::{Module, Standing, trusting};
use zap_lang::project::{discover, is_std};
use zap_protocol::{Cause, ModuleInfo, RequestId, ServerMessage, TrustScope};

use super::{ClientId, Editor, Output, done, failed};
use crate::editor::codes;
use crate::ops::{Submission, TextEdits};
use crate::rights::{self, Act, Actor};

/// A WebAssembly module on disk changed: its bytes now, `None` when it was removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleChange {
    pub path: String,
    pub bytes: Option<Vec<u8>>,
}

fn info(module: Module) -> ModuleInfo {
    let Module {
        named,
        declares,
        changed,
    } = module;
    ModuleInfo {
        path: named.path,
        dependency: named.dependency.map(|d| d.to_string()),
        sha256: named.hash.map(|h| h.to_string()),
        bytes: u64::try_from(named.size).unwrap_or(u64::MAX),
        standing: match named.standing {
            Standing::Trusted => zap_protocol::Standing::Trusted,
            Standing::Personal => zap_protocol::Standing::Personal,
            Standing::Untrusted => zap_protocol::Standing::Untrusted,
            Standing::Missing => zap_protocol::Standing::Missing,
        },
        changed,
        declares,
    }
}

impl Editor {
    /// The modules the program names, by path.
    pub fn modules(&self) -> &[ModuleInfo] {
        &self.modules
    }

    pub(super) fn modules_of_build(&self) -> Vec<ModuleInfo> {
        let build = self.build.as_ref();
        build.map_or_else(Vec::new, |b| b.modules().into_iter().map(info).collect())
    }

    pub(super) fn modules_message(&self) -> ServerMessage {
        ServerMessage::Modules {
            modules: self.modules.clone(),
        }
    }

    /// Tells the clients which modules there are when that is something else than they were told last.
    pub(super) fn tell_modules(&mut self) -> Vec<Output> {
        if self.modules == self.told_modules {
            return Vec::new();
        }
        self.told_modules = self.modules.clone();
        let message = self.modules_message();
        self.clients
            .iter()
            .filter(|(_, c)| c.participant.is_some() && c.subscription.files)
            .map(|(id, _)| Output::Send(*id, message.clone()))
            .collect()
    }

    /// Takes in modules changed on disk.
    pub(super) fn modules_changed(&mut self, changes: Vec<ModuleChange>) -> Vec<Output> {
        let mut changed = false;
        for ModuleChange { path, bytes } in changes {
            if let Ok(vpath) = VPath::new(&path)
                && discover::is_module(&path)
                && !is_std(&vpath)
            {
                changed |= self.session.set_module(&vpath, bytes);
            }
        }
        if changed {
            self.rebuild_for(&Cause::Modules)
        } else {
            Vec::new()
        }
    }

    /// Answers [`zap_protocol::Request::Trust`]: `modules` are checksums, so a person accepts the bytes they were
    /// shown and not what took their place since.
    pub(super) fn trust(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        modules: &[String],
        scope: TrustScope,
    ) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::Trust) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let mut accepted = BTreeMap::new();
        for wanted in modules {
            let hash = ContentHash::parse_hex(wanted).ok();
            let mut named = self
                .modules
                .iter()
                .filter(|m| m.standing != zap_protocol::Standing::Missing)
                .filter(|m| m.sha256.as_ref() == Some(wanted))
                .peekable();
            let (Some(hash), Some(_)) = (hash, named.peek()) else {
                let message = format!("the project names no module with the checksum `{wanted}` (any more)");
                return vec![failed(client, id, codes::UNKNOWN_MODULE, message)];
            };
            accepted.extend(named.map(|m| (m.path.clone(), hash)));
        }
        match scope {
            TrustScope::Project => self.trust_for_project(client, id, by, &accepted),
            TrustScope::Personal => {
                self.options.code.personal.extend(accepted.values().copied());
                self.session.trust_personally(accepted.values().copied());
                let mut out = vec![Output::KeepTrust(accepted)];
                out.extend(self.rebuild_for(&Cause::Modules));
                out.push(done(client, id, self.revision));
                out
            }
        }
    }

    fn trust_for_project(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        accepted: &BTreeMap<String, ContentHash>,
    ) -> Vec<Output> {
        let path = VPath::manifest();
        let old = self.session.project().text(&path);
        let Some(new) = trusting(old.as_deref().unwrap_or_default(), accepted) else {
            let message = "`zap.toml` has an error that must be fixed first".to_owned();
            return vec![failed(client, id, codes::BAD_EDIT, message)];
        };
        let mut edits = TextEdits::new();
        let made = match &old {
            Some(old) => edits.push_edits(&path, change(old, &new)),
            None => edits.push_create(&path, new),
        };
        let names: Vec<&str> = accepted.keys().map(String::as_str).collect();
        let submission = Submission {
            intent: Some(format!("trust {}", names.join(", "))),
            ..Submission::of(by)
        };
        let result = made.and_then(|()| self.session.submit_text(submission, edits));
        self.after(client, id, result)
    }
}

/// The one edit that makes `new` of `old`.
fn change(old: &str, new: &str) -> Vec<TextEdit> {
    if old == new {
        return Vec::new();
    }
    let same = |(a, b): &((usize, char), (usize, char))| a.1 == b.1;
    let start: usize = old
        .char_indices()
        .zip(new.char_indices())
        .take_while(same)
        .map(|(a, _)| a.1.len_utf8())
        .sum();
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let end: usize = old_rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let at = |offset: usize| u32::try_from(offset).unwrap_or(u32::MAX);
    vec![TextEdit {
        start: at(start),
        end: at(old.len() - end),
        insert: new_rest[..new_rest.len() - end].to_owned(),
    }]
}
