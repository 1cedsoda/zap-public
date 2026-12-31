//! The view of one file in one renderer: what a tab of the centre holds for a file. A bar switches the renderer;
//! below it is the code, a form, a tree, tables or the image of a fabrication file. The view waits for the text
//! of a document the session has not opened yet, and says why when there is none.

mod document;
mod form;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, prelude::FluentBuilder as _,
};
use zap_base::diag::Location;
use zap_base::files::{FileKind, Renderer};
use zap_client::data::{Format, read, tables};
use zap_protocol::command::View;
use zap_protocol::{FileData, ViewKey};

use crate::canvas::{CanvasEvent, CanvasView, button_width};
use crate::code::CodeView;
use crate::i18n::Text;
use crate::kit::{
    Button, ButtonSize, EmptyState, IconButton, IconName, Label, LabelSize, LoadingState, TableModel,
    TableView, Toolbar, ToolbarGroup, TreeModel, TreeView, color, px16, theme, track_bounds,
};
use crate::model::commands::{CommandId, short_title};
use crate::model::files::{self, Grid};
use crate::model::tools;
use crate::session::{Session, SessionEvent};
use document::{DocumentEvent, DocumentView};
use form::FormView;

/// A tree opens its first level when that shows no more than this.
const OPEN_ROOTS: usize = 40;

/// What a file view asks the workspace for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileEvent {
    /// Show the file in this renderer instead, in this tab.
    Switch(Renderer),
    /// Run this command, for this tab.
    Run(CommandId),
    /// Show the statement in the code: beside this tab, or only where code is on screen already.
    Source { at: Location, beside: bool },
    /// Give the person this file.
    Save { name: String, data: FileData },
    /// A canvas was arranged (its grid, its guides), which is saved with the layout.
    Arranged,
}

enum Body {
    Waiting,
    /// Why there is nothing to show.
    Failed(SharedString),
    Code(Entity<CodeView>),
    Form(Entity<FormView>),
    Tree(Entity<TreeView>),
    Tables(Entity<TablesView>),
    Image(Entity<CanvasView>),
    Pages(Entity<DocumentView>),
}

pub struct FileView {
    session: Entity<Session>,
    path: String,
    renderer: Renderer,
    body: Body,
    /// Where the code goes once it is there.
    target: Option<(u32, u32)>,
    focus: FocusHandle,
    /// The bounds of the bar as last laid out, and the handle its controls are inside of.
    bar: Rc<Cell<Bounds<Pixels>>>,
    bar_focus: FocusHandle,
    _events: Subscription,
}

impl EventEmitter<FileEvent> for FileView {}

impl FileView {
    pub fn new(
        session: Entity<Session>,
        path: String,
        renderer: Renderer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FileView {
        let events = cx.subscribe_in(&session, window, |this, _, event: &SessionEvent, window, cx| {
            this.session_event(event, window, cx);
        });
        if renderer == Renderer::Gerber {
            cx.on_release(|this, cx| {
                let path = this.path.clone();
                this.session.update(cx, |s, cx| s.hide_image(&path, cx));
            })
            .detach();
        }
        let mut view = FileView {
            session,
            path,
            renderer,
            body: Body::Waiting,
            target: None,
            focus: cx.focus_handle(),
            bar: Rc::new(Cell::new(Bounds::default())),
            bar_focus: cx.focus_handle(),
            _events: events,
        };
        view.load(window, cx);
        view
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn renderer(&self) -> Renderer {
        self.renderer
    }

    /// The code view, when this shows code that is there.
    pub fn code(&self) -> Option<&Entity<CodeView>> {
        match &self.body {
            Body::Code(view) => Some(view),
            _ => None,
        }
    }

    /// The canvas of a fabrication file.
    pub fn canvas(&self) -> Option<&Entity<CanvasView>> {
        match &self.body {
            Body::Image(view) => Some(view),
            _ => None,
        }
    }

    /// Puts the cursor of the code at a zero-based line and column, now or once the text is there.
    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        match &self.body {
            Body::Code(view) => view.update(cx, |v, cx| v.go_to(line, column, window, cx)),
            _ => self.target = Some((line, column)),
        }
    }

    /// The same without taking the keyboard, when the text is there.
    pub fn show(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        match &self.body {
            Body::Code(view) => view.update(cx, |v, cx| v.show(line, column, window, cx)),
            _ => self.target = Some((line, column)),
        }
    }

    /// Makes the view once the text is there; asks for the text when it is not.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_text = self
            .session
            .read(cx)
            .client()
            .replica()
            .text(&self.path)
            .is_some();
        if !has_text {
            // Before the first snapshot nothing is known of any file.
            if self.session.read(cx).synced() {
                let path = self.path.clone();
                self.session.update(cx, |s, cx| s.open_document(&path, cx));
            }
            return;
        }
        let (session, path) = (self.session.clone(), self.path.clone());
        self.body = match self.renderer {
            Renderer::Form => Body::Form(cx.new(|cx| FormView::new(session, path, window, cx))),
            Renderer::Tree => {
                let tree = cx.new(|cx| TreeView::new(TreeModel::new(Vec::new()), cx).label(path.clone()));
                Body::Tree(tree)
            }
            Renderer::Lock | Renderer::Offers | Renderer::Table => Body::Tables(cx.new(TablesView::new)),
            Renderer::Gerber => {
                self.session.update(cx, |s, cx| s.show_image(&path, cx));
                let canvas = cx.new(|cx| CanvasView::new(session, ViewKey::File { path }, cx));
                cx.subscribe(&canvas, |_, _, event: &CanvasEvent, cx| match event {
                    CanvasEvent::Arranged => cx.emit(FileEvent::Arranged),
                    CanvasEvent::Run(command) => cx.emit(FileEvent::Run(*command)),
                    _ => {}
                })
                .detach();
                Body::Image(canvas)
            }
            Renderer::Document => {
                let pages = cx.new(|cx| DocumentView::new(session, path, cx));
                cx.subscribe(&pages, |_, _, event: &DocumentEvent, cx| {
                    cx.emit(match event.clone() {
                        DocumentEvent::Source { at, beside } => FileEvent::Source { at, beside },
                        DocumentEvent::Save { name, data } => FileEvent::Save { name, data },
                    });
                })
                .detach();
                Body::Pages(pages)
            }
            // The canvases of the design are views of their own; a saved tab that asks for one gets the code.
            Renderer::Code | Renderer::Schematic | Renderer::Board | Renderer::Board3d => {
                let code = cx.new(|cx| CodeView::new(session, path, window, cx));
                if let Some((line, column)) = self.target.take() {
                    code.update(cx, |v, cx| v.go_to(line, column, window, cx));
                }
                Body::Code(code)
            }
        };
        self.refresh(cx);
        cx.notify();
    }

    fn session_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SessionEvent::OpenFailed { path, message } if *path == self.path => {
                self.body = Body::Failed(message.clone().into());
                cx.notify();
            }
            SessionEvent::Synced | SessionEvent::Opened { .. } if matches!(self.body, Body::Waiting) => {
                self.load(window, cx);
            }
            SessionEvent::Synced | SessionEvent::Language => self.refresh(cx),
            SessionEvent::Changed { files, .. } if files.contains(&self.path) => {
                if self
                    .session
                    .read(cx)
                    .client()
                    .replica()
                    .text(&self.path)
                    .is_none()
                {
                    self.body = Body::Failed(t!("file-gone"));
                    cx.notify();
                } else if matches!(self.body, Body::Failed(_)) {
                    self.load(window, cx);
                } else {
                    self.refresh(cx);
                }
            }
            SessionEvent::Documents if matches!(self.body, Body::Failed(_)) => {
                let listed = self
                    .session
                    .read(cx)
                    .client()
                    .replica()
                    .documents
                    .contains_key(&self.path);
                if listed {
                    self.body = Body::Waiting;
                    self.load(window, cx);
                }
            }
            _ => {}
        }
    }

    /// Takes the text into the views that only show it.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.body, Body::Tree(_) | Body::Tables(_)) {
            return;
        }
        let session = self.session.read(cx);
        let replica = session.client().replica();
        let Some(text) = replica.text(&self.path) else {
            return;
        };
        let format =
            Format::of(files::kind(replica, session.root_file(), &self.path)).unwrap_or(Format::Json);
        let failed = |e: zap_client::data::DataError| SharedString::from(e.shown());
        match &self.body {
            Body::Tree(tree) => match read(format, text) {
                Ok(data) => {
                    let roots = files::data_tree(&data);
                    let few = roots.len() <= OPEN_ROOTS;
                    tree.update(cx, |t, cx| {
                        let first = t.model().roots().is_empty();
                        let ids: Vec<SharedString> = roots.iter().map(|r| r.id.clone()).collect();
                        t.set_roots(roots, cx);
                        if first && few {
                            t.expand(ids, cx);
                        }
                    });
                }
                Err(e) => self.body = Body::Failed(failed(e)),
            },
            Body::Tables(view) => {
                let content = match self.renderer {
                    Renderer::Table => Ok((Vec::new(), vec![files::csv_grid(text)])),
                    renderer => read(format, text).map(|data| {
                        let overview = if renderer == Renderer::Lock {
                            tables::lock(&data)
                        } else {
                            tables::offers(&data)
                        };
                        let grids = files::grids(&overview);
                        (overview.facts, grids)
                    }),
                };
                match content {
                    Ok((facts, grids)) => view.update(cx, |v, cx| v.set(facts, grids, cx)),
                    Err(e) => self.body = Body::Failed(failed(e)),
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let session = self.session.read(cx);
        let renderers = files::renderers(session.client().replica(), session.root_file(), &self.path);
        let read_only = session.client().replica().is_read_only(&self.path);
        let writer = session.role() == zap_protocol::Role::Writer;
        let zap = self.renderer == Renderer::Code && self.path.ends_with(".zap");
        if renderers.len() < 2 && !read_only && !zap {
            return None;
        }
        let path = if zap_base::files::is_generated(&self.path) {
            t!("file-generated", path = self.path)
        } else if read_only {
            t!("file-of-dependency", path = self.path)
        } else {
            self.path.clone().into()
        };
        let offered = tools::toolbar(View::Code).iter().filter(|_| zap);
        let controls = offered.flat_map(|group| group.controls);
        let commands: Vec<CommandId> = controls.flat_map(|c| c.commands()).collect();
        let titles: Vec<SharedString> = renderers
            .iter()
            .map(|r| Text::of(files::title_key(*r)).shown())
            .collect();
        // In a narrow pane the renderers are icons, so that nothing is cut off.
        let named: f32 = titles
            .iter()
            .map(|title| button_width(Some(title), true, window, cx) + f32::from(t.spacing.xxs))
            .sum();
        let small = button_width(None, true, window, cx) + f32::from(t.spacing.xxs);
        let rest = commands.len() as f32 * small + 5.0 * f32::from(t.spacing.sm);
        let across = f32::from(self.bar.get().size.width);
        let icons = across > 0.0 && named + rest > across;
        let buttons = renderers.into_iter().zip(titles).map(|(renderer, title)| {
            let id = SharedString::from(format!("renderer-{}", renderer.name()));
            let switch = cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(FileEvent::Switch(renderer)));
            let (icon, on) = (files::icon(renderer), renderer == self.renderer);
            if icons {
                IconButton::new(id, icon, title)
                    .size(ButtonSize::Small)
                    .selected(on)
                    .on_click(switch)
                    .into_any_element()
            } else {
                Button::new(id, title)
                    .ghost()
                    .size(ButtonSize::Small)
                    .icon(icon)
                    .selected(on)
                    .on_click(switch)
                    .into_any_element()
            }
        });
        let buttons: Vec<AnyElement> = buttons.collect();
        let tools: Vec<AnyElement> = commands
            .into_iter()
            .filter_map(|command| {
                let id = SharedString::from(format!("tool-{}", command.id()));
                let run = cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(FileEvent::Run(command)));
                let button = IconButton::new(id, tools::icon(command)?, short_title(command))
                    .size(ButtonSize::Small)
                    .disabled(command.spec().writes && (!writer || read_only))
                    .keys(command.keys().unwrap_or_default())
                    .on_click(run);
                Some(button.into_any_element())
            })
            .collect();
        let mut bar = Toolbar::new()
            .label(t!("tools-view"))
            .track_focus(&self.bar_focus)
            .group(
                ToolbarGroup::new()
                    .label("renderers", t!("tools-views"))
                    .children(buttons),
            );
        if !tools.is_empty() {
            bar = bar.group(ToolbarGroup::new().label("code", t!("code")).children(tools));
        }
        if let Body::Pages(pages) = &self.body {
            bar = bar.group(document_tools(pages, cx));
        }
        let path = Label::new(path).size(LabelSize::Small).muted().truncate();
        Some(
            div()
                .relative()
                .flex_none()
                .w_full()
                .overflow_hidden()
                .child(bar.end(div().min_w_0().flex_shrink(1.).overflow_hidden().child(path)))
                .child(track_bounds(self.bar.clone()))
                .into_any_element(),
        )
    }
}

impl Focusable for FileView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.body {
            Body::Code(v) => v.read(cx).editor().read(cx).focus_handle(cx),
            Body::Form(v) => v.read(cx).focus_handle(cx),
            Body::Tree(v) => v.read(cx).focus_handle(cx),
            Body::Tables(v) => v.read(cx).focus_handle(cx),
            Body::Image(v) => v.read(cx).focus_handle(),
            Body::Pages(v) => v.read(cx).focus_handle(cx),
            Body::Waiting | Body::Failed(_) => self.focus.clone(),
        }
    }
}

impl Render for FileView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let centred = |child: AnyElement| {
            div()
                .id("file-state")
                .role(gpui::Role::Group)
                .aria_label(self.path.clone())
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(child)
                .into_any_element()
        };
        let body = match &self.body {
            Body::Waiting => centred(LoadingState::new(t!("file-reading")).into_any_element()),
            Body::Failed(why) => centred(
                EmptyState::new(IconName::CircleAlert, t!("file-not-shown"))
                    .hint(why.clone())
                    .into_any_element(),
            ),
            Body::Code(v) => v.clone().into_any_element(),
            Body::Form(v) => v.clone().into_any_element(),
            Body::Tree(v) => v.clone().into_any_element(),
            Body::Tables(v) => v.clone().into_any_element(),
            Body::Image(v) => v.clone().into_any_element(),
            Body::Pages(v) => v.clone().into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.surface))
            .when_some(self.bar(window, cx), |d, bar| d.child(bar))
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// The zoom of a document and its way out.
fn document_tools(pages: &Entity<DocumentView>, cx: &App) -> ToolbarGroup {
    let view = pages.read(cx);
    let zoom = |id: &'static str, icon, title, step| {
        let pages = pages.clone();
        IconButton::new(id, icon, title)
            .size(ButtonSize::Small)
            .on_click(move |_, _, cx| pages.update(cx, |v, cx| v.zoom_by(step, cx)))
    };
    let save = {
        let pages = pages.clone();
        IconButton::new("document-save", IconName::Download, t!("document-save"))
            .size(ButtonSize::Small)
            .disabled(!view.has_pages() || view.is_saving())
            .on_click(move |_, _, cx| pages.update(cx, |v, cx| v.save(cx)))
    };
    ToolbarGroup::new()
        .label("document", t!("renderer-pages"))
        .child(zoom(
            "document-smaller",
            IconName::ZoomOut,
            t!("document-smaller"),
            -1,
        ))
        .child(zoom(
            "document-larger",
            IconName::ZoomIn,
            t!("document-larger"),
            1,
        ))
        .child(zoom("document-fit", IconName::Maximize, t!("document-fit"), 0).disabled(view.fits()))
        .child(save)
}

/// Facts about a file and its tables, one at a time.
struct TablesView {
    facts: Vec<(&'static str, String)>,
    tables: Vec<(Text, f32, usize, Entity<TableView>)>,
    shown: usize,
    focus: FocusHandle,
}

impl TablesView {
    fn new(cx: &mut Context<Self>) -> TablesView {
        TablesView {
            facts: Vec::new(),
            tables: Vec::new(),
            shown: 0,
            focus: cx.focus_handle(),
        }
    }

    fn set(&mut self, facts: Vec<(&'static str, String)>, grids: Vec<Grid>, cx: &mut Context<Self>) {
        self.facts = facts;
        self.tables = grids
            .into_iter()
            .enumerate()
            .map(|(i, grid)| {
                let (width, count) = (grid.width(), grid.rows.len());
                let title = grid.title.unwrap_or(Text::of("table-rows"));
                let same = self
                    .tables
                    .get(i)
                    .filter(|(.., view)| same_columns(view.read(cx).model().columns(), &grid.columns))
                    .map(|(.., view)| view.clone());
                let view = match same {
                    // Keeps the widths and the order the user chose.
                    Some(view) => {
                        view.update(cx, |v, cx| v.model_mut(cx).set_rows(grid.rows));
                        view
                    }
                    None => cx.new(|cx| {
                        TableView::new(TableModel::new(grid.columns, grid.rows), cx).label(title.clone())
                    }),
                };
                (title, width, count, view)
            })
            .collect();
        self.shown = self.shown.min(self.tables.len().saturating_sub(1));
        cx.notify();
    }
}

fn same_columns(a: &[crate::kit::Column], b: &[crate::kit::Column]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.title == b.title && a.align == b.align)
}

impl Focusable for TablesView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.tables
            .get(self.shown)
            .map_or_else(|| self.focus.clone(), |(.., view)| view.read(cx).focus_handle(cx))
    }
}

impl Render for TablesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let several = self.tables.len() > 1;
        let facts = self.facts.iter().map(|(key, value)| {
            let name = Text::of(key).shown();
            div()
                .id(*key)
                .role(gpui::Role::Label)
                .aria_value(format!("{name}: {value}"))
                .flex()
                .gap(px16(t.spacing.xs))
                .child(Label::new(name).size(LabelSize::Small).muted())
                .child(Label::new(value.clone()).size(LabelSize::Small))
        });
        let choices = self.tables.iter().enumerate().map(|(i, (title, _, rows, _))| {
            Button::new(("table-choice", i), format!("{} ({rows})", title.shown()))
                .size(ButtonSize::Small)
                .selected(i == self.shown)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.shown = i;
                    cx.notify();
                }))
        });
        let count = self.tables.get(self.shown).map_or(0, |(_, _, rows, _)| *rows);
        let table = self.tables.get(self.shown).map(|(_, width, _, view)| {
            div().id("table-scroll").size_full().overflow_x_scroll().child(
                div()
                    .h_full()
                    .w_full()
                    .min_w(gpui::px(*width))
                    .child(view.clone()),
            )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px16(t.spacing.md))
                    .px(px16(t.spacing.md))
                    .py(px16(t.spacing.xs))
                    .when(several, |d| d.children(choices))
                    .when(!several, |d| {
                        d.child(
                            Label::new(t!("table-count", count = count))
                                .size(LabelSize::Small)
                                .muted(),
                        )
                    })
                    .children(facts),
            )
            .child(div().flex_1().min_h_0().children(table))
    }
}

/// Whether the format of `kind` can be written, so that a form of it edits.
pub(crate) fn writable(kind: FileKind) -> bool {
    matches!(Format::of(kind), Some(Format::Toml | Format::Json))
}
