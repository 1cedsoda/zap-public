//! Questions about what made the items of a view. The scenes do not say it: the statements are looked up when somebody
//! asks, once for a view until the next build.

use std::sync::Arc;

use zap_build::Build;
use zap_protocol::{Query, QueryResult, SceneSnapshot, ViewKey};

use super::Editor;
use crate::editor::provenance::{self, Traced};
use crate::editor::query::NoAnswer;
use crate::editor::{codes, views};

/// The statements behind one view.
#[derive(Debug)]
pub(super) struct TracedView {
    /// The analysis whose text the spans are in.
    generation: u64,
    of: Arc<SceneSnapshot>,
    traced: Arc<Traced>,
}

impl Editor {
    /// The answer to a question about the items of `view` in the design shown.
    pub(super) fn ask_sources(
        &mut self,
        build: &Build,
        view: &ViewKey,
        query: &Query,
    ) -> Result<QueryResult, NoAnswer> {
        if !views::exists(view, Some(build.elaborated())) {
            return Err(NoAnswer::new(
                codes::UNKNOWN_VIEW,
                format!("`{view:?}` names no sheet"),
            ));
        }
        provenance::answer(&*self.traced(build, view)?, build, query)
    }

    fn traced(&mut self, build: &Build, view: &ViewKey) -> Result<Arc<Traced>, NoAnswer> {
        let generation = self.generation;
        self.traced.retain(|_, t| t.generation == generation);
        let shown = self.scenes.get(view).cloned().or_else(|| match view {
            // Kept although no client has it open: who asks about a sheet mostly asks again.
            ViewKey::Schematic { sheet } => {
                let sheet = views::sheet_path(sheet)?;
                Some(self.views.sheet(view, build, &self.labels, &sheet))
            }
            ViewKey::Board | ViewKey::File { .. } | ViewKey::Diff { .. } => None,
        });
        if let (Some(known), Some(shown)) = (self.traced.get(view), &shown)
            && Arc::ptr_eq(&known.of, &shown.scene)
        {
            return Ok(Arc::clone(&known.traced));
        }
        let drawn = shown.or_else(|| views::draw_labelled(view, Some(build), &self.labels));
        let drawn =
            drawn.ok_or_else(|| NoAnswer::new(codes::UNKNOWN_VIEW, format!("`{view:?}` has no scene")))?;
        let traced = Arc::new(drawn.trace_in(build, &self.views.shared(build, &self.labels)));
        let entry = TracedView {
            generation,
            of: drawn.scene,
            traced: Arc::clone(&traced),
        };
        self.traced.insert(view.clone(), entry);
        Ok(traced)
    }
}

#[cfg(test)]
mod tests {
    use zap_lang::project::stdlib::embedded;
    use zap_protocol::{ClientMessage, Hello, Request, RequestId, Role, ServerMessage, Subscription};
    use zap_test::designs::{Shape, blocks};

    use super::*;
    use crate::editor::{ClientId, DiskChange, Input, Output, ProjectFiles};
    use crate::rights::Authority;

    const CLIENT: ClientId = ClientId(1);

    fn open(root: &str, files: Vec<(String, String)>) -> Editor {
        let project = ProjectFiles {
            name: "case".to_owned(),
            root: root.to_owned(),
            files,
            std: embedded(),
            ..ProjectFiles::default()
        };
        let mut editor = Editor::open(project).unwrap();
        editor.handle(Input::Connect(CLIENT, Authority::Owner));
        send(&mut editor, Request::Hello(Hello::new("case", Role::Writer)));
        let board = Subscription::all(vec![ViewKey::Board]);
        send(&mut editor, Request::Subscribe(board));
        editor.settle();
        editor
    }

    fn send(editor: &mut Editor, request: Request) -> Vec<Output> {
        let id = RequestId(1);
        editor.handle(Input::Message(CLIENT, ClientMessage { id, request }))
    }

    /// What the statement at `byte` of the main file made on the root sheet, and the drawing the answer is from.
    fn ask(editor: &mut Editor, byte: u32) -> (Vec<u64>, Arc<SceneSnapshot>) {
        let query = Query::MadeBy {
            sheet: Some(String::new()),
            file: "main.zap".to_owned(),
            byte,
        };
        let out = send(editor, Request::Query(query));
        let made = out.into_iter().find_map(|o| match o {
            Output::Send(_, ServerMessage::Answer { answer, .. }) => Some(answer.result),
            _ => None,
        });
        let Some(QueryResult::MadeBy(made)) = made else {
            panic!("no answer")
        };
        (made, Arc::clone(&editor.traced[&ViewKey::root_sheet()].of))
    }

    #[test]
    fn a_sheet_that_nobody_has_open_is_drawn_once_for_many_questions() {
        let design = blocks(&Shape {
            blocks: 4,
            files: 2,
            channels: 2,
        });
        let mut files = design.files.clone();
        let manifest = "[package]\nname = \"case\"\nversion = \"0.1.0\"\n";
        files.push(("zap.toml".to_owned(), manifest.to_owned()));
        let (path, text) = design.edit.clone();
        let (_, main) = files.iter().find(|(p, _)| p == "main.zap").unwrap();
        let part = u32::try_from(main.find("let mcu").unwrap()).unwrap();

        let mut editor = open(design.root, files.clone());
        let (_, first) = ask(&mut editor, part);
        let (_, again) = ask(&mut editor, part);
        assert!(Arc::ptr_eq(&first, &again));

        // A value the root sheet does not show.
        let change = DiskChange {
            path: path.clone(),
            text: Some(text.clone()),
        };
        editor.handle(Input::Disk(vec![change]));
        editor.settle();
        let (made, after) = ask(&mut editor, part);
        assert!(Arc::ptr_eq(&first, &after));

        files.iter_mut().find(|(p, _)| *p == path).unwrap().1 = text;
        let (anew, scene) = ask(&mut open(design.root, files), part);
        assert!(!made.is_empty());
        assert_eq!((made, &*after), (anew, &*scene));
    }
}
