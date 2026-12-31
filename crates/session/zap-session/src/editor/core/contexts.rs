//! Which context the session builds, and whose designators its views show. Each is one choice for everybody: the scenes, the
//! findings and the operations of a session are about one build.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_build::Role;
use zap_build::labels::{self, NoLabels};
use zap_model::Path;
use zap_protocol::context::{ContextList, DesignatorChoice, DesignatorRole, Shown};
use zap_protocol::{Cause, Delta, FileDelta, Reply, RequestId, SceneDelta, ServerMessage, ViewKey};

use super::{ClientId, Editor, Output, failed};
use crate::editor::codes;
use crate::editor::query::contexts;
use crate::editor::views::changed;
use crate::rights::{self, Act, Actor};

/// What a new build of the same revision changed.
#[derive(Default)]
pub(super) struct Rebuilt {
    pub(super) findings: Option<Vec<zap_base::diag::Report>>,
    pub(super) scenes: BTreeMap<ViewKey, SceneDelta>,
}

impl Editor {
    /// The contexts of the project and what is built, as the clients see it.
    pub fn contexts(&self) -> &ContextList {
        &self.contexts
    }

    pub(super) fn show(&mut self, client: ClientId, id: RequestId, by: &Actor, shown: Shown) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::Build) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let refused = |message: String| vec![failed(client, id, codes::NO_CONTEXT, message)];
        let (context, module) = match shown {
            Shown::Default => (None, None),
            Shown::Context(name) if self.contexts.contexts.contains(&name) => (Some(name), None),
            Shown::Context(name) => return refused(format!("there is no context `{name}`")),
            Shown::Module(module) if self.contexts.modules.iter().any(|m| m.module == module) => {
                (None, Some((module.file, module.name)))
            }
            Shown::Module(module) => {
                return refused(format!("`{}` declares no module `{}`", module.file, module.name));
            }
        };
        let reply = Reply::Done {
            revision: self.revision,
            findings: Vec::new(),
            written: Vec::new(),
            notes: Vec::new(),
        };
        let mut out = vec![Output::Send(client, ServerMessage::Reply { id, reply })];
        if (&context, &module) != (&self.options.context, &self.options.module) {
            self.session.set_context(context.clone());
            self.options.context = context;
            self.options.module = module;
            // What the last build of another context looked like says nothing about this one.
            self.design = None;
            self.rules = None;
            out.extend(self.rebuild_for(&Cause::Build {
                by: by.id.to_string(),
            }));
        }
        out
    }

    /// Shows other designators: the scenes change, and neither the build nor what is found in it.
    pub(super) fn show_designators(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        choice: &DesignatorChoice,
    ) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::Build) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let refused = |code: &str, message: String| vec![failed(client, id, code, message)];
        let Some(design) = &self.design else {
            let message = "the design has not elaborated yet".to_owned();
            return refused(codes::NO_DESIGN, message);
        };
        let place = match choice.place.as_deref().map(|text| (text, Path::parse(text))) {
            Some((text, None)) => {
                return refused(codes::UNKNOWN_PATH, format!("`{text}` is not a design path"));
            }
            place => place.and_then(|(_, path)| path),
        };
        let current = design.context_name();
        let context = choice
            .context
            .clone()
            .filter(|name| current.as_ref() != Some(name));
        let shown = labels::Shown {
            role: match choice.role {
                DesignatorRole::Print => Role::Print,
                DesignatorRole::Assembly => Role::Assembly,
            },
            place: place.filter(|_| context.is_some()),
            context,
        };
        let labels = match design.labels(&shown) {
            Ok(labels) => labels,
            Err(why) => {
                let name = shown.context.unwrap_or_default();
                return refused(
                    codes::NO_CONTEXT,
                    match why {
                        NoLabels::UnknownContext => format!("there is no context `{name}`"),
                        NoLabels::Broken => format!("the context `{name}` does not elaborate"),
                        NoLabels::Unrelated => {
                            format!("the context `{name}` has no board in common with what is shown")
                        }
                    },
                );
            }
        };
        if let Some(place) = shown.place.as_ref().filter(|p| !labels.places.contains(p)) {
            let message = format!("what is shown is not at `{place}` in that context");
            return refused(codes::UNKNOWN_PATH, message);
        }
        let reply = Reply::Done {
            revision: self.revision,
            findings: Vec::new(),
            written: Vec::new(),
            notes: Vec::new(),
        };
        let mut out = vec![Output::Send(client, ServerMessage::Reply { id, reply })];
        self.shown = shown;
        if labels != *self.labels {
            self.labels = Arc::new(labels);
            let rebuilt = Rebuilt {
                findings: None,
                scenes: self.redraw(),
            };
            let cause = Cause::Designators {
                by: by.id.to_string(),
            };
            out.extend(self.tell(&rebuilt, &cause, |_| Vec::new()));
        }
        self.read_contexts();
        out
    }

    /// Makes the scenes of the design anew. Returns what changed in them.
    fn redraw(&mut self) -> BTreeMap<ViewKey, SceneDelta> {
        let mut scenes = BTreeMap::new();
        for (view, old) in std::mem::take(&mut self.scenes) {
            let new = match &view {
                ViewKey::File { .. } | ViewKey::Diff { .. } => None,
                _ => self.build_view(&view),
            };
            let new = new.unwrap_or_else(|| old.clone());
            if let Some(delta) = changed(&old, &new) {
                scenes.insert(view.clone(), delta);
            }
            self.scenes.insert(view, new);
        }
        scenes
    }

    /// The designators to show for the design that was just built. While the other context does not elaborate they stay
    /// as they were; one that is gone, or has nothing to do with the design any more, is shown no longer.
    pub(super) fn read_labels(&mut self) {
        let Some(design) = self.design.clone().filter(|_| self.is_current()) else {
            return;
        };
        if self.shown.context.is_some() && self.shown.context == design.context_name() {
            self.shown.context = None;
            self.shown.place = None;
        }
        let labels = match design.labels(&self.shown) {
            Err(NoLabels::Broken) => return,
            Err(NoLabels::UnknownContext | NoLabels::Unrelated) => {
                self.shown = labels::Shown::default();
                design.labels(&self.shown)
            }
            labels => labels,
        };
        let labels = labels.unwrap_or_default();
        if labels != *self.labels {
            self.labels = Arc::new(labels);
        }
    }

    /// Builds the same text anew for `cause` and tells the clients, at the same revision, what came of it.
    pub(super) fn rebuild_for(&mut self, cause: &Cause) -> Vec<Output> {
        let rebuilt = self.rebuild();
        self.tell(&rebuilt, cause, |_| Vec::new())
    }

    /// Builds the same text anew, after something else than the text changed.
    pub(super) fn rebuild(&mut self) -> Rebuilt {
        self.build_anew();
        self.see_anew()
    }

    /// What follows from the last build: the findings and the scenes.
    pub(super) fn see_anew(&mut self) -> Rebuilt {
        let old_findings = std::mem::take(&mut self.findings);
        self.read_build();
        let findings = (self.findings != old_findings).then(|| self.findings.clone());
        let scenes = self.redraw();
        self.want_rules();
        Rebuilt { findings, scenes }
    }

    /// Tells every client what of `rebuilt` it subscribed to, with the `files` that changed for it.
    pub(super) fn tell(
        &self,
        rebuilt: &Rebuilt,
        cause: &Cause,
        files: impl Fn(&super::Client) -> Vec<FileDelta>,
    ) -> Vec<Output> {
        let joined = self.clients.iter().filter(|(_, c)| c.participant.is_some());
        let told = joined.filter_map(|(id, c)| {
            let sub = &c.subscription;
            let delta = Delta {
                base: self.revision,
                revision: self.revision,
                cause: cause.clone(),
                files: files(c),
                findings: rebuilt.findings.clone().filter(|_| sub.findings),
                scenes: c.scenes(&rebuilt.scenes),
                proposals: None,
                checking: self.is_checking(),
            };
            let news = !delta.files.is_empty() || delta.findings.is_some() || !delta.scenes.is_empty();
            news.then_some(Output::Send(*id, ServerMessage::Delta(delta)))
        });
        told.collect()
    }

    /// Reads the contexts of the build that was just made.
    pub(super) fn read_contexts(&mut self) {
        let mut list = self.build.as_ref().map(|b| contexts(b)).unwrap_or_default();
        let text = |path: &Path| path.to_string();
        list.designators = DesignatorChoice {
            role: match self.shown.role {
                Role::Print => DesignatorRole::Print,
                Role::Assembly => DesignatorRole::Assembly,
            },
            context: self.shown.context.clone(),
            place: self.labels.place.as_ref().map(text),
        };
        list.designator_places = self.labels.places.iter().map(text).collect();
        list.renumbers = self.labels.print != self.labels.assembly;
        self.contexts = list;
    }

    pub(super) fn contexts_message(&self) -> ServerMessage {
        ServerMessage::Contexts {
            state: Box::new(self.contexts.clone()),
        }
    }

    /// The contexts to who subscribed to files, when they changed since the last time.
    pub(super) fn contexts_news(&mut self) -> Vec<Output> {
        if self.contexts == self.told_contexts {
            return Vec::new();
        }
        self.told_contexts = self.contexts.clone();
        let listeners = self.clients.iter().filter(|(_, c)| c.subscription.files);
        listeners
            .map(|(id, _)| Output::Send(*id, self.contexts_message()))
            .collect()
    }
}
