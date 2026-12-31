//! From what a canvas draws to the statement that made it: a click moves the cursor of code that is on
//! screen, an alt-click or the context menu opens the code beside the canvas.

use gpui::{App, Context, Pixels, Point, SharedString, Window};
use zap_base::diag::Location;
use zap_base::num::Nm;
use zap_client::source::Made;
use zap_protocol::QueryResult;
use zap_protocol::scene::{Change, ChangeKind, Provenance, Tool, place};

use super::{CanvasEvent, CanvasView, Mode, OnceMade};
use crate::kit::MenuItem;
use crate::model::Selected;
use crate::model::commands::CommandId;
use crate::session::SessionEvent;

/// How many of the further statements the menu lists: a ground net has one for every part.
const LISTED: usize = 6;

/// [`Provenance::summary`] in the language of the editor.
pub(super) fn headline(made: &Provenance) -> SharedString {
    let from = place(&made.statement);
    match &made.tool {
        Some(Tool::Router { net }) => t!("source-routed", net = net.as_str(), place = from),
        Some(Tool::FanOut { net }) => t!("source-fanned-out", net = net.as_str(), place = from),
        Some(Tool::Outline) => t!("source-outlined", place = from),
        Some(Tool::Teardrops) => t!("source-teardrop", place = from),
        Some(Tool::Fence { net }) => t!("source-fence", net = net.as_str(), place = from),
        Some(Tool::Stitching { net }) => t!("source-stitching", net = net.as_str(), place = from),
        None if made.path.is_empty() => t!("source-from", place = from),
        None => t!("source-of", path = made.path.as_str(), place = from),
    }
}

/// The menu entry for a further statement.
fn change(change: &Change) -> SharedString {
    let place = place(&change.at);
    match change.kind {
        ChangeKind::Declare => t!("source-go-declared", place = place),
        ChangeKind::Connect => t!("source-go-connected", place = place),
        ChangeKind::Place => t!("source-go-placed", place = place),
        ChangeKind::Default => t!("source-go-default", place = place),
        ChangeKind::Preset => t!("source-go-preset", place = place),
        ChangeKind::Transform => t!("source-go-transformed", place = place),
        ChangeKind::Override => t!("source-go-overridden", place = place),
    }
}
impl CanvasView {
    /// What made the topmost item at a window position (2D; in 3D the renderer is asked).
    pub(super) fn made_under(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Made> {
        if self.mode == Mode::Orbit {
            return None;
        }
        let at = self.world(position, window, cx)?;
        let tolerance = Nm(self.plan_camera(cx)?.nm_per_pixel.0.saturating_mul(4));
        let client = self.session.read(cx).client();
        let scene = client.replica().scenes.get(&self.view)?;
        let shown = client.view.shown(&self.view, self.front(cx));
        zap_client::source::source_at(scene, at, tolerance, shown).map(Made::Item)
    }

    /// The selected part, net or track.
    pub(super) fn made_selection(&self, cx: &App) -> Option<Made> {
        let session = self.session.read(cx);
        let name = match session.selected()? {
            Selected::Track(name) => name,
            other => other.design_name()?,
        };
        Some(Made::Named(name.to_owned()))
    }

    /// Opens the source of the selection beside the canvas, or says that this view shows nothing of it
    /// ([`CanvasEvent::NoSource`]).
    pub fn go_to_source(&mut self, cx: &mut Context<Self>) {
        let then = OnceMade::Show {
            beside: true,
            asked: true,
        };
        let made = self.made_selection(cx);
        if !self.ask_source(made, then, cx) {
            cx.emit(CanvasEvent::NoSource);
        }
    }

    /// After a click on what `made` names. The click asks about the item, so what the cursor in the code lit
    /// goes out.
    pub(super) fn clicked_source(&mut self, made: Option<Made>, beside: bool, cx: &mut Context<Self>) {
        self.by_tool = None;
        self.session.update(cx, |s, cx| {
            if s.client_mut().view.forget_code() {
                cx.notify();
            }
        });
        let then = OnceMade::Show { beside, asked: false };
        self.ask_source(made, then, cx);
    }

    /// Opens the context menu at `position`, with the statements behind `made` once the server said them.
    pub(super) fn menu_about(
        &mut self,
        position: Point<Pixels>,
        made: Option<Made>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ask_source(made, OnceMade::Menu(position), cx) {
            self.open_context(position, None, window, cx);
        }
    }

    /// Asks what made `made`; `false` when there is nothing to ask. A new question replaces one that is out.
    fn ask_source(&mut self, made: Option<Made>, then: OnceMade, cx: &mut Context<Self>) -> bool {
        let view = self.view.clone();
        let id = made.and_then(|made| self.session.update(cx, |s, cx| s.ask_source(&view, made, cx)));
        self.asked_source = id.map(|id| (id, then));
        id.is_some()
    }

    pub(super) fn source_event(&mut self, event: &SessionEvent, cx: &mut Context<Self>) {
        let (id, made) = match event {
            SessionEvent::Answered { id, answer } => match &answer.result {
                QueryResult::Provenance(made) => (id, made.first()),
                _ => return,
            },
            SessionEvent::Replied { id, .. } => (id, None),
            _ => return,
        };
        let Some((_, then)) = self.asked_source.take_if(|(asked, _)| asked == id) else {
            return;
        };
        match (then, made) {
            (OnceMade::Show { beside, .. }, Some(made)) => {
                // The name of a part says enough; copper that nobody drew only looks like the rest of its net.
                let selected = self.session.read(cx).selected().cloned();
                self.by_tool = made.tool.is_some().then(|| (selected, made.clone()));
                self.show_source(&made.statement, beside, cx);
                cx.notify();
            }
            (OnceMade::Show { asked: true, .. }, None) => cx.emit(CanvasEvent::NoSource),
            (OnceMade::Show { .. }, None) => {}
            (OnceMade::Menu(position), made) => {
                self.menu_ready = Some((position, made.cloned()));
                cx.notify();
            }
        }
    }

    fn show_source(&mut self, at: &Location, beside: bool, cx: &mut Context<Self>) {
        cx.emit(CanvasEvent::Source {
            at: at.clone(),
            beside,
        });
    }

    /// What laid the copper of the last click, while that is what is selected.
    pub(super) fn by_tool_note(&self, cx: &App) -> Option<SharedString> {
        let (selected, made) = self.by_tool.as_ref()?;
        (self.session.read(cx).selected() == selected.as_ref()).then(|| headline(made))
    }

    /// The entries of the context menu for the statements behind an item.
    pub(super) fn source_items(&self, made: &Provenance, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let canvas = cx.entity();
        let go = |label: SharedString, at: &Location| {
            let (canvas, at) = (canvas.clone(), at.clone());
            MenuItem::action(label, move |window, cx| {
                let (canvas, at) = (canvas.clone(), at.clone());
                // The closing menu gives the keyboard back to the canvas; the code takes it after that.
                window.defer(cx, move |_, cx| {
                    canvas.update(cx, |c, cx| c.show_source(&at, true, cx));
                });
            })
        };
        let mut source = go(t!("source-go"), &made.statement);
        if let Some(keys) = CommandId::GoToSource.keys() {
            source = source.keys(keys);
        }
        let mut items = vec![MenuItem::Header(headline(made)), source];
        if let Some(inner) = &made.inner {
            items.push(go(t!("source-go-inner", place = place(inner)), inner));
        }
        let further = made.changes.iter().take(LISTED);
        items.extend(further.map(|c| go(change(c), &c.at)));
        items
    }
}
