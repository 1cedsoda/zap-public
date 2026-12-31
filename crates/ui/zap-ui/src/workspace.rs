//! The workspace: the whole window of an editor session.

use crate::i18n::{Language, Text, language};
use crate::kit::{
    Button, ColorSwatch, CommandPalette, Dialog, Dock, DockEvent, DockPanel, DockSide, Edge, FocusRing as _,
    Icon, IconButton, IconName, Label, LabelSize, PaletteEvent, SeverityBadge, StatusBar, StatusItem, Tab,
    TabArea, TabAreaEvent, TabPane, TextInput, Toast, ToastStack, Toolbar, ToolbarGroup, Tooltip, color,
    px16, severity_count, theme,
};
use crate::theme::{Severity, Theme};
use gpui::Focusable as _;
use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, StatefulInteractiveElement as _, Styled, Subscription,
    Window, div, prelude::FluentBuilder as _,
};
use zap_base::diag::Location;
use zap_protocol::command::{Invoke, Scope, text as argument};
use zap_protocol::compare::Sides;
use zap_protocol::context::ModuleInfo;
use zap_protocol::registry::Args;
use zap_protocol::{DesignatorChoice, FileData, Query, QueryResult, Reply, RequestId, Role, Shown, ViewKey};

use crate::canvas::{Call, CanvasEvent, CanvasView, Mode};
use crate::editing::{InsertDialog, InsertEvent, PromptDialog, PromptEvent};
use crate::files::{FileEvent, FileView};
use crate::fitting::{FittingEvent, FittingPanel};
use crate::importing::{ImportDialog, ImportEvent};
use crate::kit::{Select, SelectEvent, SelectOption};
use crate::model::build;
use crate::model::commands;
use crate::model::commands::{CommandId, Route};
use crate::model::contexts::{self, Place};
use crate::model::files::{self, from_tab_id, tab_id};
use crate::model::findings::headed;
use crate::model::modules::{waiting, waiting_label};
use crate::model::script::Script;
use crate::model::status::{place_label, status};
use crate::model::vcs::{conflicts_label, git_status};
use crate::model::workbench::{PanelId, SavedGuide, SavedLayers, Workbench};
use crate::model::{Selected, findings, focus_label, names, tools, within};
use crate::ordering::{ChooseDialog, Closed, OrderDialog, SolveDialog};
use crate::panels::{
    CompareEvent, CompareView, ConflictsView, CurrentPanel, DesignPanel, FilesPanel, FindingsPanel,
    FindingsTable, InspectorPanel, LayersPanel, LibraryPanel, ModulesView, PanelEvent, QuotePanel,
    ReadyPanel, SearchPanel, SessionPanel, TestsPanel, WaveView, participant_label,
};
use crate::session::{Connection, Level, Session, SessionEvent};
use crate::similar::{SimilarDialog, SimilarEvent, Start};
use zap_base::files::Renderer;
use zap_client::{Canvas, FocusTarget, Tool};
use zap_protocol::order::Solvable;

/// Runs a command of the workspace: what keys and menus dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_ui, no_json)]
pub struct RunCommand(pub CommandId);

/// The key context of the workspace; its bindings yield to focused inputs (the code editor keeps its own
/// undo).
pub const CONTEXT: &str = "ZapWorkspace";

/// Binds the workspace's keys ([`CommandId::keys`]). Call once, after `crate::kit::init`.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(CommandId::ALL.into_iter().filter_map(|command| {
        let keys = command.keys()?;
        Some(KeyBinding::new(keys, RunCommand(command), Some(CONTEXT)))
    }));
}

const SCHEMATIC_TAB: &str = "view:schematic";
const BOARD_TAB: &str = "view:board";
const FINDINGS_TAB: &str = "view:findings";
const CONFLICTS_TAB: &str = "view:conflicts";
const COMPARE_TAB: &str = "view:compare";
const MODULES_TAB: &str = "view:modules";
const WAVES_TAB: &str = "view:waves";

/// The arguments of a command from what a form holds.
fn args<const N: usize>(texts: [(&str, &str); N]) -> Args {
    texts
        .into_iter()
        .map(|(name, text)| (name.to_owned(), text.into()))
        .collect()
}
/// What a form of the workspace adds to the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormKind {
    Part(&'static build::CatalogPart),
    Port { net: bool },
    Check,
}

/// An open "Insert Part", "Add Port" or "Add Check" dialog.
struct Form {
    kind: FormKind,
    name: Entity<TextInput>,
    value: Entity<TextInput>,
    focus: FocusHandle,
    /// Enter in either field submits.
    _enter: Vec<Subscription>,
}

/// A running edit-to-screen measurement ([`Script::bench`]).
struct Bench {
    instance: String,
    left: u32,
    total: u32,
    step: i64,
}

/// What the workspace tells its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceEvent {
    /// A separator moved, a dock opened, closed or switched its panel, or the centre's panes or tabs changed:
    /// the host may save [`Workspace::layout`].
    LayoutChanged,
    /// The person wants to choose a DXF or SVG file: the host shows its file dialog and hands the file to
    /// [`Workspace::import_file`].
    PickDrawing,
    /// The same for a file from mechanical design: IDX, or the board file of IDF.
    PickBoard,
    /// The person wants to keep this file, whose suggested name is `name`: the host asks where, writes it and says so with
    /// [`Workspace::saved`].
    SaveFile { name: String, data: FileData },
    /// Files were dropped on the window; the host reads them for [`Workspace::import_file`].
    Dropped(Vec<std::path::PathBuf>),
    /// The user chose this language: the host stores it, sees to a font that has it, and calls
    /// [`Workspace::set_language`].
    LanguageChosen(Language),
}

fn schematic_tab(view: &Entity<CanvasView>) -> Tab {
    Tab::new(SCHEMATIC_TAB, Text::of("schematic"), view.clone().into())
        .icon(IconName::Zap)
        .pinned()
}

fn board_tab(view: &Entity<CanvasView>) -> Tab {
    Tab::new(BOARD_TAB, Text::of("board"), view.clone().into())
        .icon(IconName::Layers)
        .pinned()
}

fn findings_tab(view: &Entity<FindingsTable>) -> Tab {
    Tab::new(FINDINGS_TAB, Text::of("panel-findings"), view.clone().into()).icon(IconName::Table)
}

fn conflicts_tab(view: &Entity<ConflictsView>) -> Tab {
    Tab::new(CONFLICTS_TAB, Text::of("merge-conflicts"), view.clone().into()).icon(IconName::TriangleAlert)
}

fn compare_tab(view: &Entity<CompareView>) -> Tab {
    Tab::new(COMPARE_TAB, Text::of("diff-title"), view.clone().into()).icon(IconName::GitBranch)
}
fn waves_tab(view: &Entity<WaveView>) -> Tab {
    Tab::new(WAVES_TAB, Text::of("waves-title"), view.clone().into()).icon(IconName::Waveform)
}
fn modules_tab(view: &Entity<ModulesView>) -> Tab {
    Tab::new(MODULES_TAB, Text::of("modules-title"), view.clone().into()).icon(IconName::TriangleAlert)
}
fn dock_panel(id: PanelId, view: impl Into<gpui::AnyView>, focus: FocusHandle) -> DockPanel {
    DockPanel {
        id: id.id().into(),
        title: id.text(),
        icon: id.icon(),
        keys: id.command().keys().map(Into::into),
        view: view.into(),
        focus,
    }
}

/// Where F6 stops: what takes the keyboard there.
enum Region {
    /// A bar; its first control does.
    Bar(FocusHandle),
    Dock(DockSide, FocusHandle),
    Pane(Entity<TabPane>, FocusHandle),
}

pub struct Workspace {
    session: Entity<Session>,
    focus: FocusHandle,
    toolbar_focus: FocusHandle,
    status_focus: FocusHandle,
    /// What had the keyboard when a palette or form opened, and gets it back.
    before: Option<FocusHandle>,
    dock: Entity<Dock>,
    /// The centre: the canvases and code views, in panes split by dropping a tab on a pane's edge.
    area: Entity<TabArea>,
    /// A saved centre arrangement waiting for the first snapshot (its code tabs need the files).
    pending_centre: Option<crate::kit::AreaLayout>,
    findings_table: Entity<FindingsTable>,
    conflicts: Entity<ConflictsView>,
    /// The comparison, while its tab is open: it costs the server something.
    comparison: Option<gpui::WeakEntity<CompareView>>,
    modules: Entity<ModulesView>,
    tests: Entity<TestsPanel>,
    waves: Entity<WaveView>,
    /// How many modules waited for trust when that was announced last.
    untrusted: usize,
    /// A merge is open and was announced.
    merging: bool,
    schematic: Entity<CanvasView>,
    board: Entity<CanvasView>,
    /// The file tabs; a closed one is gone.
    files: Vec<gpui::WeakEntity<FileView>>,
    /// A document to show once its text is there, in this renderer or the preferred one.
    opening: Option<(String, Option<Renderer>)>,
    /// The request for a document from a template, and where the document is once it is there.
    documenting: Option<(RequestId, String)>,
    /// The export asked for last.
    exporting: Option<RequestId>,
    /// The person was asked for a file from mechanical design.
    picking_board: bool,
    /// The request with one.
    exchanging: Option<RequestId>,
    palette: Option<(Entity<CommandPalette>, Subscription)>,
    insert: Option<(Entity<InsertDialog>, Subscription)>,
    similar: Option<(Entity<SimilarDialog>, Subscription)>,
    /// The form of an order that is open: the fab, what solving changes, or the package of a part.
    ordering: Option<(gpui::AnyView, Subscription)>,
    library: Entity<LibraryPanel>,
    fitting: Option<(Entity<FittingPanel>, Subscription)>,
    import: Option<(Entity<ImportDialog>, Subscription)>,
    prompt: Option<(Entity<PromptDialog>, Subscription)>,
    toasts: Entity<ToastStack>,
    /// Start-up options, run once the first snapshot arrived.
    script: Option<Script>,
    /// The request of a running "check", answered with a toast.
    checking: Option<RequestId>,
    /// The check was answered while rules still ran: the toast waits for their findings.
    check_waits: bool,
    /// The request of running tests, answered with a toast.
    form: Option<Form>,
    bench: Option<Bench>,
    /// The schematic's sheets (`""` the root), and the query for them in flight.
    sheets: Vec<String>,
    sheets_query: Option<RequestId>,
    /// The status bar's selectors: the context the session builds, and where the module at hand is looked at.
    context_select: Entity<Select>,
    context_names: Vec<String>,
    /// The module the last build had as its root, if it was no context's.
    alone: Option<zap_protocol::ModuleName>,
    place_select: Entity<Select>,
    places: Vec<contexts::Choice>,
    numbers_select: Entity<Select>,
    numbers: Vec<contexts::Numbers>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Workspace {
        let schematic = cx.new(|cx| CanvasView::new(session.clone(), ViewKey::root_sheet(), cx));
        let board = cx.new(|cx| CanvasView::new(session.clone(), ViewKey::Board, cx));
        let center = cx.new(|cx| TabPane::new(vec![schematic_tab(&schematic), board_tab(&board)], cx));
        let area = cx.new(|cx| TabArea::new(center, cx));
        let files = cx.new(|cx| FilesPanel::new(session.clone(), cx));
        let design = cx.new(|cx| DesignPanel::new(session.clone(), cx));

        let search = cx.new(|cx| SearchPanel::new(session.clone(), window, cx));
        let library = cx.new(|cx| LibraryPanel::new(session.clone(), window, cx));
        let inspector = cx.new(|cx| InspectorPanel::new(session.clone(), window, cx));
        let findings_list = cx.new(|cx| FindingsPanel::new(session.clone(), cx));
        let layers = cx.new(|cx| LayersPanel::new(session.clone(), cx));
        let quote = cx.new(|cx| QuotePanel::new(session.clone(), cx));
        let ready = cx.new(|cx| ReadyPanel::new(session.clone(), cx));
        let current = cx.new(|cx| CurrentPanel::new(session.clone(), cx));
        let tests = cx.new(|cx| TestsPanel::new(session.clone(), cx));
        let waves = cx.new(|cx| WaveView::new(session.clone(), true, cx));
        let session_panel = cx.new(|cx| SessionPanel::new(session.clone(), cx));
        let table = cx.new(|cx| FindingsTable::new(session.clone(), cx));
        let conflicts = cx.new(|cx| ConflictsView::new(session.clone(), cx));
        let modules = cx.new(|cx| ModulesView::new(session.clone(), cx));
        let panels = PanelId::ALL.map(|id| {
            let panel = match id {
                PanelId::Project => dock_panel(id, files.clone(), files.focus_handle(cx)),
                PanelId::Outline => dock_panel(id, design.clone(), design.focus_handle(cx)),
                PanelId::Search => dock_panel(id, search.clone(), search.focus_handle(cx)),
                PanelId::Library => dock_panel(id, library.clone(), library.focus_handle(cx)),
                PanelId::Inspector => dock_panel(id, inspector.clone(), inspector.focus_handle(cx)),
                PanelId::Findings => dock_panel(id, findings_list.clone(), findings_list.focus_handle(cx)),
                PanelId::Layers => dock_panel(id, layers.clone(), layers.focus_handle(cx)),
                PanelId::Quote => dock_panel(id, quote.clone(), quote.focus_handle(cx)),
                PanelId::Ready => dock_panel(id, ready.clone(), ready.focus_handle(cx)),
                PanelId::Current => dock_panel(id, current.clone(), current.focus_handle(cx)),
                PanelId::Tests => dock_panel(id, tests.clone(), tests.focus_handle(cx)),

                PanelId::Session => dock_panel(id, session_panel.clone(), session_panel.focus_handle(cx)),
            };
            (id.side(), panel)
        });
        let (left, right): (Vec<_>, Vec<_>) =
            panels.into_iter().partition(|(side, _)| *side == DockSide::Left);
        let only = |panels: Vec<(DockSide, DockPanel)>| panels.into_iter().map(|(_, p)| p).collect();
        let dock = cx.new(|cx| Dock::new(area.clone().into(), only(left), only(right), cx));
        let mut subscriptions = vec![
            cx.subscribe_in(&files, window, Self::panel_event),
            cx.subscribe_in(&findings_list, window, Self::panel_event),
            cx.subscribe_in(&ready, window, Self::panel_event),
            cx.subscribe_in(&quote, window, Self::panel_event),
            cx.subscribe_in(&tests, window, Self::panel_event),
            cx.subscribe_in(&table, window, Self::panel_event),
            cx.subscribe_in(&search, window, Self::panel_event),
            cx.subscribe_in(&library, window, Self::panel_event),
            cx.subscribe_in(&layers, window, Self::panel_event),
            cx.subscribe_in(&session, window, Self::session_event),
            cx.subscribe_in(&schematic, window, Self::canvas_event),
            cx.subscribe_in(&board, window, Self::canvas_event),
            cx.subscribe_in(&area, window, |this, _, event: &TabAreaEvent, window, cx| {
                match event {
                    TabAreaEvent::Layout => this.keep_focus(window, cx),
                    TabAreaEvent::Clicked => this.focus_centre(window, cx),
                    _ => {}
                }
                this.tell_place(cx);
                this.follow_canvas(cx);
                cx.emit(WorkspaceEvent::LayoutChanged);
                cx.notify();
            }),
            cx.subscribe_in(&dock, window, |this, _, _: &DockEvent, window, cx| {
                this.leave_closed_docks(window, cx);
                cx.emit(WorkspaceEvent::LayoutChanged);
                cx.notify();
            }),
        ];
        let context_select = cx.new(|cx| {
            Select::new(Vec::new(), None, cx)
                .label(Text::of("context"))
                .placeholder(Text::of("context-none"))
        });
        let place_select = cx.new(|cx| {
            Select::new(Vec::new(), None, cx)
                .label(Text::of("place"))
                .placeholder(Text::of("place-none"))
        });
        let numbers_select = cx.new(|cx| Select::new(Vec::new(), None, cx).label(Text::of("designators")));
        subscriptions.push(cx.subscribe(
            &numbers_select,
            |this: &mut Workspace, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(i) = event;
                if let Some(numbers) = this.numbers.get(*i).cloned() {
                    this.show_designators(numbers.choice, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe(
            &context_select,
            |this: &mut Workspace, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(i) = event;
                if let Some(name) = this.context_names.get(*i).cloned() {
                    this.show_build(Shown::Context(name), cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe(
            &place_select,
            |this: &mut Workspace, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(i) = event;
                if let Some(choice) = this.places.get(*i).cloned() {
                    this.activate_tab(SCHEMATIC_TAB, cx);
                    this.show_place(choice.place, cx);
                }
            },
        ));
        // What had the keyboard is gone from the window (another tab, a closed row): without a focus inside the
        // workspace its keys would be dead.
        subscriptions.push(cx.on_focus_lost(window, |this, window, cx| this.focus_centre(window, cx)));
        // A canvas and not the workspace: a screen reader names what has the focus.
        schematic.read(cx).focus_handle().focus(window, cx);
        Workspace {
            session,
            focus: cx.focus_handle(),
            toolbar_focus: cx.focus_handle(),
            status_focus: cx.focus_handle(),
            before: None,
            dock,
            area,
            pending_centre: None,
            findings_table: table,
            conflicts,
            comparison: None,
            merging: false,
            modules,
            tests,
            waves,
            untrusted: 0,
            schematic,
            board,
            files: Vec::new(),
            opening: None,
            documenting: None,
            exporting: None,
            picking_board: false,
            exchanging: None,
            palette: None,
            insert: None,
            similar: None,
            ordering: None,
            library: library.clone(),
            fitting: None,
            import: None,
            prompt: None,
            toasts: cx.new(|_| ToastStack::new()),
            checking: None,
            check_waits: false,
            script: None,
            form: None,
            bench: None,
            sheets: vec![String::new()],
            sheets_query: None,
            context_select,
            context_names: Vec::new(),
            alone: None,
            numbers_select,
            numbers: Vec::new(),
            place_select,
            places: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn session(&self) -> &Entity<Session> {
        &self.session
    }

    /// The arrangement to save.
    pub fn layout(&self, cx: &App) -> Workbench {
        let dock = self.dock.read(cx);
        Workbench {
            left: dock.layout(DockSide::Left, cx),
            right: dock.layout(DockSide::Right, cx),
            centre: match &self.pending_centre {
                Some(centre) => Some(centre.clone()),
                None => Some(self.area.read(cx).layout(cx)),
            },
            grids: self.session.read(cx).client().view.grids.own,
            guides: SavedGuide::pinned(&self.session.read(cx).client().view.grids),
            layer_sets: SavedLayers::of(&self.session.read(cx).client().view.layers),
            technical_names: self.session.read(cx).technical_names(),
        }
    }

    /// Takes a saved arrangement back: the docks at once, the centre's panes and tabs once the first snapshot
    /// arrived. What no longer exists (a panel, a file that is gone) is left out.
    pub fn restore_layout(&mut self, layout: Workbench, window: &mut Window, cx: &mut Context<Self>) {
        self.dock
            .update(cx, |d, cx| d.restore(&layout.left, &layout.right, cx));
        self.session.update(cx, |s, cx| {
            let grids = &mut s.client_mut().view.grids;
            grids.own = layout.grids;
            SavedGuide::restore(&layout.guides, grids);
            SavedLayers::restore(&layout.layer_sets, &mut s.client_mut().view.layers);
            s.set_technical_names(layout.technical_names, cx);
            cx.notify();
        });
        let Some(centre) = layout.centre else { return };
        if self.session.read(cx).client().replica().scenes.is_empty() {
            self.pending_centre = Some(centre);
        } else {
            self.restore_centre(&centre, window, cx);
        }
    }

    fn restore_centre(
        &mut self,
        centre: &crate::kit::AreaLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut tabs: std::collections::HashMap<String, Tab> = std::collections::HashMap::new();
        for id in centre.tab_ids() {
            let tab = match id.as_str() {
                SCHEMATIC_TAB => Some(schematic_tab(&self.schematic)),
                BOARD_TAB => Some(board_tab(&self.board)),
                FINDINGS_TAB => Some(findings_tab(&self.findings_table)),
                CONFLICTS_TAB => Some(conflicts_tab(&self.conflicts)),
                COMPARE_TAB => Some(compare_tab(&self.comparison(None, window, cx))),
                MODULES_TAB => Some(modules_tab(&self.modules)),
                WAVES_TAB => Some(waves_tab(&self.waves)),
                _ => from_tab_id(&id)
                    .filter(|(path, _)| self.has_file(path, cx))
                    .map(|(path, renderer)| self.file_tab(path, renderer, window, cx)),
            };
            if let Some(tab) = tab {
                tabs.insert(id, tab);
            }
        }
        let restored = self
            .area
            .update(cx, |a, cx| a.restore(centre, &mut |id| tabs.remove(id), cx));
        if !restored {
            return;
        }
        // The canvases are always somewhere.
        for (id, tab) in [
            (SCHEMATIC_TAB, schematic_tab(&self.schematic)),
            (BOARD_TAB, board_tab(&self.board)),
        ] {
            if !self.activate_tab(id, cx) {
                let pane = self.area.read(cx).panes().into_iter().next();
                if let Some(pane) = pane {
                    pane.update(cx, |p, cx| p.add(tab, cx));
                }
            }
        }
    }

    /// The open view of `path` in `renderer`.
    fn file_view(&self, path: &str, renderer: Renderer, cx: &App) -> Option<Entity<FileView>> {
        self.files.iter().filter_map(gpui::WeakEntity::upgrade).find(|v| {
            let v = v.read(cx);
            v.path() == path && v.renderer() == renderer
        })
    }

    /// Whether the project has the file, or may have it: the documents are listed after the first snapshot.
    fn has_file(&self, path: &str, cx: &App) -> bool {
        let replica = self.session.read(cx).client().replica();
        replica.files.contains_key(path)
            || replica.documents.contains_key(path)
            || replica.documents.is_empty()
    }

    fn file_tab(
        &mut self,
        path: &str,
        renderer: Renderer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Tab {
        let view = match self.file_view(path, renderer, cx) {
            Some(view) => view,
            None => {
                let session = self.session.clone();
                let view = cx.new(|cx| FileView::new(session, path.to_owned(), renderer, window, cx));
                cx.subscribe_in(&view, window, |this, view, event: &FileEvent, window, cx| {
                    let renderer = match event {
                        FileEvent::Switch(renderer) => renderer,
                        FileEvent::Run(command) => return this.run(*command, window, cx),
                        FileEvent::Arranged => return cx.emit(WorkspaceEvent::LayoutChanged),
                        FileEvent::Source { at, beside } => {
                            let view = view.read(cx);
                            let home = tab_id(view.path(), view.renderer());
                            return this.show_source(&home, at, *beside, window, cx);
                        }
                        FileEvent::Save { name, data } => {
                            let (name, data) = (name.clone(), data.clone());
                            return cx.emit(WorkspaceEvent::SaveFile { name, data });
                        }
                    };
                    let view = view.read(cx);
                    let (path, from) = (view.path().to_owned(), view.renderer());
                    this.switch_renderer(&path, from, *renderer, window, cx);
                })
                .detach();
                self.files.retain(|v| v.upgrade().is_some());
                self.files.push(view.downgrade());
                view
            }
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let title = if renderer == Renderer::Code {
            Text::from(name.to_owned())
        } else {
            Text::Named(name.to_owned().into(), files::title_key(renderer))
        };
        Tab::new(tab_id(path, renderer), title, view.into()).icon(files::icon(renderer))
    }

    /// Shows the canvas that is the renderer `renderer` of a design file; `false` for the renderers of tabs.
    fn show_canvas(&mut self, renderer: Renderer, cx: &mut Context<Self>) -> bool {
        let mode = match renderer {
            Renderer::Schematic => {
                self.activate_tab(SCHEMATIC_TAB, cx);
                return true;
            }
            Renderer::Board => Mode::Plan,
            Renderer::Board3d => Mode::Orbit,
            _ => return false,
        };
        self.activate_tab(BOARD_TAB, cx);
        self.board.update(cx, |c, cx| c.set_mode(mode, cx));
        true
    }

    /// Shows the file of a tab in another renderer, in the same tab.
    fn switch_renderer(
        &mut self,
        path: &str,
        from: Renderer,
        to: Renderer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if from == to || self.show_canvas(to, cx) || self.activate_tab(&tab_id(path, to), cx) {
            return;
        }
        let Some((pane, index)) = self.area.read(cx).find(&tab_id(path, from), cx) else {
            return;
        };
        let tab = self.file_tab(path, to, window, cx);
        pane.update(cx, |p, cx| p.replace(index, tab, cx));
        cx.emit(WorkspaceEvent::LayoutChanged);
        self.focus_centre(window, cx);
    }

    /// The file of the active tab, its renderer and the one after it.
    fn next_renderer(&self, cx: &App) -> Option<(String, Renderer, Renderer)> {
        let id = self.area.read(cx).active_pane().read(cx).active()?.id.clone();
        let (path, renderer) = from_tab_id(&id)?;
        let session = self.session.read(cx);
        let all = files::renderers(session.client().replica(), session.root_file(), path);
        let at = all.iter().position(|r| *r == renderer)?;
        let next = *all.get((at + 1) % all.len())?;
        (next != renderer).then(|| (path.to_owned(), renderer, next))
    }

    /// The file of the active tab in its next renderer, in a pane beside it.
    fn renderer_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _, next)) = self.next_renderer(cx) else {
            return self.no_renderer(cx);
        };
        if self.show_canvas(next, cx) || self.activate_tab(&tab_id(&path, next), cx) {
            return;
        }
        let pane = self.area.read(cx).active_pane().clone();
        let tab = self.file_tab(&path, next, window, cx);
        self.area.update(cx, |a, cx| a.split(&pane, tab, Edge::Right, cx));
    }

    fn no_renderer(&mut self, cx: &mut Context<Self>) {
        let hint = t!("renderer-one-hint");
        self.toasts.update(cx, |t, cx| {
            t.push(Toast::new(Severity::Info, t!("renderer-one")).body(hint), cx)
        });
    }

    fn canvas_event(
        &mut self,
        canvas: &Entity<CanvasView>,
        event: &CanvasEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Names come from the sheet they stand on; the edit goes into that sheet's component.
        let sheet = |of: Selected| canvas.read(cx).sheet_of(&of, cx);
        match event {
            CanvasEvent::Run(command) => self.run(*command, window, cx),
            CanvasEvent::Sheet(sheet) => self.show_sheet(sheet.clone(), cx),
            CanvasEvent::Rename(path) => {
                let view = sheet(Selected::Instance(path.clone()));
                self.open_prompt(Ask::Rename(view, path.clone()), window, cx);
            }
            CanvasEvent::NameNet(net) => {
                let view = sheet(Selected::Net(net.clone()));
                self.open_prompt(Ask::NameNet(view, net.clone()), window, cx);
            }
            CanvasEvent::Label(net) => {
                let view = sheet(Selected::Net(net.clone()));
                self.open_prompt(Ask::Label(view, net.clone()), window, cx);
            }
            CanvasEvent::ZoneNet(net) => self.open_prompt(Ask::ZoneNet(net.clone()), window, cx),
            CanvasEvent::Value(command) => self.open_prompt(Ask::Value(*command), window, cx),
            CanvasEvent::Say(text) => {
                let toast = Toast::new(Severity::Info, text.clone());
                self.toasts.update(cx, |t, cx| t.push(toast, cx));
            }
            CanvasEvent::Copper => {
                let (nets, pads) = self.session.read(cx).client().copper_names();
                self.open_palette_of(commands::copper(nets, pads), window, cx);
            }
            CanvasEvent::NoSource => self.no_source(cx),
            CanvasEvent::Source { at, beside } => {
                let home = if *canvas == self.board {
                    BOARD_TAB
                } else {
                    SCHEMATIC_TAB
                };
                self.show_source(home, at, *beside, window, cx);
            }
            CanvasEvent::Arranged => cx.emit(WorkspaceEvent::LayoutChanged),
        }
    }

    /// Runs the command another participant sent to this window, and says so.
    fn commanded(
        &mut self,
        by: &str,
        command: &str,
        args: &Args,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The server sends only these; a person's own hand does the rest.
        let Some(command) = CommandId::from_id(command).filter(|c| c.spec().invoke == Invoke::Screen) else {
            return;
        };
        let title = if command == CommandId::FocusSelection {
            let given = argument(args, "path").map(str::to_owned);
            let Some(focus) = given
                .or_else(|| self.selected_name(cx))
                .and_then(|name| self.point_at(&name, Some(by), cx))
            else {
                return;
            };
            t!("pointed", by = by, focus = focus_label(&focus))
        } else {
            let call = Call {
                args: args.clone(),
                ..Call::default()
            };
            self.run_call(command, &call, window, cx);
            t!("commanded", by = by, command = commands::title(command))
        };
        self.toasts
            .update(cx, |t, cx| t.push(Toast::new(Severity::Info, title), cx));
    }
    /// Opens "insert part", with `entry` chosen if given; its "Place" puts the part in the schematic canvas's
    /// hand.
    pub fn open_insert(
        &mut self,
        entry: Option<zap_protocol::op::CatalogEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_tab(SCHEMATIC_TAB, cx);
        let dialog = cx.new(|cx| InsertDialog::new(self.session.clone(), window, cx));
        if let Some(entry) = entry {
            dialog.update(cx, |d, cx| d.choose(entry, window, cx));
        }
        let subscription = cx.subscribe_in(&dialog, window, |this, _, event: &InsertEvent, window, cx| {
            if let InsertEvent::Place(draft) = event {
                let draft = draft.clone();
                this.session.update(cx, |s, cx| {
                    s.edit(cx, |c| {
                        c.begin_place(draft);
                        Ok(())
                    })
                });
            }
            this.insert = None;
            this.schematic.read(cx).focus_handle().focus(window, cx);
            cx.notify();
        });
        self.insert = Some((dialog, subscription));
        cx.notify();
    }

    /// Opens "find similar" for the selected part, or with `together` the edit of all that are selected.
    fn open_similar(&mut self, together: bool, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let start = match session.selected() {
            Some(Selected::Instance(_)) if together => Start::Parts(session.client().view.selection.clone()),
            Some(Selected::Instance(path)) => Start::Like(path.clone()),
            _ => {
                let toast =
                    Toast::new(Severity::Info, t!("similar-no-part")).body(t!("similar-no-part-hint"));
                self.toasts.update(cx, |t, cx| t.push(toast, cx));
                return;
            }
        };
        let dialog = cx.new(|cx| SimilarDialog::new(self.session.clone(), start, window, cx));
        let subscription = cx.subscribe_in(&dialog, window, |this, _, event: &SimilarEvent, window, cx| {
            if let SimilarEvent::Select(paths) = event {
                let paths = paths.clone();
                this.session.update(cx, |s, cx| {
                    s.client_mut().view.selection = paths;
                    s.sync_selection(cx);
                });
            }
            this.similar = None;
            this.focus_centre(window, cx);
            cx.notify();
        });
        self.similar = Some((dialog, subscription));
        cx.notify();
    }
    fn open_ordering<T>(&mut self, dialog: Entity<T>, window: &mut Window, cx: &mut Context<Self>)
    where
        T: Render + gpui::EventEmitter<Closed>,
    {
        let subscription = cx.subscribe_in(&dialog, window, |this, _, _: &Closed, window, cx| {
            this.ordering = None;
            this.focus_centre(window, cx);
            cx.notify();
        });
        self.ordering = Some((dialog.into(), subscription));
        cx.notify();
    }

    fn open_solve(&mut self, of: Solvable, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| SolveDialog::new(self.session.clone(), of, window, cx));
        self.open_ordering(dialog, window, cx);
    }

    /// Asks for the package of the part `path`, or of all that are selected.
    fn open_choose(&mut self, path: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let (path, others) = match (path, session.selected()) {
            (Some(path), _) => (path.to_owned(), Default::default()),
            (None, Some(Selected::Instance(path))) => (path.clone(), session.client().view.selection.clone()),
            (None, _) => {
                let toast =
                    Toast::new(Severity::Info, t!("similar-no-part")).body(t!("similar-no-part-hint"));
                self.toasts.update(cx, |t, cx| t.push(toast, cx));
                return;
            }
        };
        let dialog = cx.new(|cx| ChooseDialog::new(self.session.clone(), path, others, window, cx));
        self.open_ordering(dialog, window, cx);
    }
    /// Opens the panel that tries a STEP file on the selected part.
    fn open_fitting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tab(BOARD_TAB, cx);
        let Some(Selected::Instance(part)) = self.session.read(cx).selected().cloned() else {
            self.toasts.update(cx, |t, cx| {
                t.push(
                    Toast::new(Severity::Info, t!("fit-no-part")).body(t!("fit-no-part-hint")),
                    cx,
                )
            });
            return;
        };
        let panel = cx.new(|cx| FittingPanel::new(self.session.clone(), part, window, cx));
        let subscription = cx.subscribe_in(&panel, window, |this, _, event: &FittingEvent, window, cx| {
            match event {
                FittingEvent::Shown => this.board.update(cx, |c, cx| c.show_fit(cx)),
                FittingEvent::Close => {
                    this.fitting = None;
                    this.session.update(cx, |s, cx| s.set_fit(None, cx));
                    this.board.read(cx).focus_handle().focus(window, cx);
                }
            }
            cx.notify();
        });
        self.session.update(cx, |s, cx| s.set_fit(None, cx));
        self.fitting = Some((panel, subscription));
        cx.notify();
    }
    /// Opens "import drawing" (or takes the open one), which writes the statement of `design.import_drawing`.
    fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<ImportDialog> {
        if let Some((dialog, _)) = &self.import {
            return dialog.clone();
        }
        let dialog = cx.new(|cx| ImportDialog::new(self.session.clone(), window, cx));
        let subscription = cx.subscribe_in(&dialog, window, |this, _, event: &ImportEvent, window, cx| {
            let tab = match event {
                ImportEvent::PickFile => return cx.emit(WorkspaceEvent::PickDrawing),
                ImportEvent::Dropped(paths) => return cx.emit(WorkspaceEvent::Dropped(paths.clone())),
                ImportEvent::Imported { on_board: true } => Some(BOARD_TAB),
                ImportEvent::Imported { on_board: false } => Some(SCHEMATIC_TAB),
                ImportEvent::Close => None,
            };
            this.import = None;
            if let Some(tab) = tab {
                this.activate_tab(tab, cx);
            }
            this.focus_centre(window, cx);
            cx.notify();
        });
        self.import = Some((dialog.clone(), subscription));
        cx.notify();
        dialog
    }

    /// Has the session propose what a file from mechanical design changes: `data`, or the file `name` of the project.
    fn import_board(&mut self, name: &str, data: Option<Vec<u8>>, cx: &mut Context<Self>) {
        if data
            .as_ref()
            .is_some_and(|d| d.len() > crate::importing::MAX_FILE)
        {
            let most = crate::importing::MAX_FILE >> 20;
            return self.not_imported(format!("{name}: {}", t!("import-over", most = most)), cx);
        }
        self.exchanging = self.session.update(cx, |s, cx| s.exchange(name, data, cx));
    }

    fn not_imported(&mut self, why: String, cx: &mut Context<Self>) {
        self.toasts.update(cx, |t, cx| {
            t.push(
                Toast::new(Severity::Warning, t!("import-board-failed")).body(why),
                cx,
            )
        });
    }

    /// Imports a file of the project: a drawing in its dialog, a board as a proposal.
    fn import_own(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let command = match crate::importing::is_board(path) {
            true => CommandId::ImportBoard,
            false => CommandId::ImportDrawing,
        };
        if !command.allowed(self.session.read(cx).role()) {
            return self.run(command, window, cx);
        }
        if command == CommandId::ImportBoard {
            return self.import_board(path, None, cx);
        }
        let dialog = self.open_import(window, cx);
        dialog.update(cx, |d, cx| d.choose(path, cx));
    }

    /// Takes a file the person chose or dropped ([`WorkspaceEvent`]), or why it could not be read: a drawing into "import
    /// drawing", a board from mechanical design as a proposal.
    pub fn import_file(
        &mut self,
        name: &str,
        data: Result<Vec<u8>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !CommandId::ImportDrawing.allowed(self.session.read(cx).role()) {
            // Says that the window only views.
            return self.run(CommandId::ImportDrawing, window, cx);
        }
        // Somebody may drop a drawing after closing the file dialog without a choice.
        let was_picking = std::mem::take(&mut self.picking_board);
        if crate::importing::is_board(name) || was_picking && !crate::importing::is_drawing(name) {
            return match data {
                Ok(data) => self.import_board(name, Some(data), cx),
                Err(error) => self.not_imported(format!("{name}: {error}"), cx),
            };
        }
        let dialog = self.open_import(window, cx);
        dialog.update(cx, |d, cx| match data {
            Ok(data) => d.take(name, data, cx),
            Err(error) => d.fail(format!("{name}: {error}"), cx),
        });
    }

    fn open_prompt(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let (title, hint, initial) = match &ask {
            Ask::Rename(_, path) => (
                t!("prompt-rename", name = path),
                t!("prompt-rename-hint"),
                path.clone(),
            ),
            Ask::NameNet(_, net) if !net.contains(['.', '[']) => (
                t!("prompt-rename-net", net = net),
                t!("prompt-rename-hint"),
                net.clone(),
            ),
            Ask::Label(_, net) => (
                t!("prompt-label", net = net),
                t!("prompt-label-hint"),
                String::new(),
            ),
            Ask::NameNet(_, net) => (
                t!("prompt-name-net", pin = net),
                t!("prompt-name-net-hint"),
                String::new(),
            ),
            Ask::JoinNets(_, net, name, other) => (
                t!("prompt-join-nets", net = net, name = name),
                if name == other {
                    t!("prompt-join-nets-hint")
                } else {
                    t!("prompt-join-nets-hint-here")
                },
                name.clone(),
            ),
            Ask::ZoneNet(net) => (
                t!("prompt-zone"),
                t!("prompt-zone-hint"),
                net.clone().unwrap_or_else(|| "gnd".to_owned()),
            ),
            Ask::Outline => (t!("prompt-outline"), t!("prompt-outline-hint"), String::new()),
            Ask::Value(command) => (
                commands::short_title(*command),
                match command {
                    CommandId::ViaSize => t!("prompt-via-hint"),
                    CommandId::SaveLayerSet => t!("prompt-layer-set-hint"),
                    _ => t!("prompt-length-hint"),
                },
                String::new(),
            ),
        };
        let suggested = matches!(ask, Ask::ZoneNet(_) | Ask::Outline);
        let dialog = cx.new(|cx| {
            if let Ask::JoinNets(..) = &ask {
                return PromptDialog::question(
                    title,
                    hint,
                    &initial,
                    t!("prompt-join-nets-answer"),
                    window,
                    cx,
                );
            }
            let dialog = PromptDialog::new(title, hint, &initial, window, cx);
            if suggested { dialog.suggested() } else { dialog }
        });
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            move |this, _, event: &PromptEvent, window, cx| {
                if let PromptEvent::Submit(text) = event {
                    let text = text.clone();
                    let ask = ask.clone();
                    if let Ask::Value(command) = &ask {
                        this.prompt = None;
                        let name = command.spec().args.first().map_or("", |a| a.name);
                        let call = Call {
                            args: args([(name, text.trim())]),
                            ..Call::by_hand(None)
                        };
                        let canvas = this.canvas_for(*command, cx);
                        this.run_on_canvas(*command, &call, window, cx);
                        canvas.read(cx).focus_handle().focus(window, cx);
                        cx.notify();
                        return;
                    }
                    if let Ask::NameNet(view, net) = &ask {
                        let name = text.trim();
                        if let Some(other) = this.session.read(cx).client().joins(view, net, name) {
                            let join = Ask::JoinNets(view.clone(), net.clone(), name.to_owned(), other);
                            this.open_prompt(join, window, cx);
                            return;
                        }
                    }
                    this.session.update(cx, |s, cx| {
                        match &ask {
                            Ask::Rename(view, path) => s.edit(cx, |c| c.rename(view, path, &text)).flatten(),
                            Ask::NameNet(view, net) => s.edit(cx, |c| c.name_net(view, net, &text)).flatten(),
                            Ask::JoinNets(view, net, name, _) => {
                                s.edit(cx, |c| c.join_nets(view, net, name)).flatten()
                            }
                            Ask::Label(view, net) => s.edit(cx, |c| c.label(view, net, &text)).flatten(),
                            Ask::ZoneNet(_) => s.edit(cx, |c| c.zone_finish(text.trim())).flatten(),
                            Ask::Outline => {
                                s.perform(CommandId::SetOutline, &args([("size", text.trim())]), cx)
                            }
                            Ask::Value(_) => None,
                        };
                        s.sync_selection(cx);
                    });
                }
                this.prompt = None;
                let canvas = match &ask {
                    Ask::ZoneNet(_) | Ask::Outline | Ask::Value(_) => &this.board,
                    _ => &this.schematic,
                };
                canvas.read(cx).focus_handle().focus(window, cx);
                cx.notify();
            },
        );
        self.prompt = Some((dialog, subscription));
        cx.notify();
    }

    fn panel_event(
        &mut self,
        _: &Entity<impl Sized>,
        event: &PanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PanelEvent::Open(path) => {
                self.open_file(path, window, cx);
            }
            PanelEvent::Import(path) => self.import_own(path, window, cx),
            PanelEvent::Waves => self.open_waves(cx),
            PanelEvent::Write(files) => {
                let files = files.clone();
                self.session.update(cx, |s, cx| s.take_fix(files, cx));
            }
            PanelEvent::Run(command, args) => {
                let call = Call {
                    args: args.clone(),
                    ..Call::by_hand(None)
                };
                self.run_call(*command, &call, window, cx);
            }
            PanelEvent::Insert(entry) => {
                if CommandId::InsertPart.allowed(self.session.read(cx).role()) {
                    self.open_insert(Some((**entry).clone()), window, cx);
                }
            }
            PanelEvent::Place(draft) => {
                if CommandId::InsertPart.allowed(self.session.read(cx).role()) {
                    let draft = draft.clone();
                    self.session.update(cx, |s, cx| {
                        s.edit(cx, |c| {
                            c.begin_place(draft);
                            Ok(())
                        })
                    });
                    self.schematic.read(cx).focus_handle().focus(window, cx);
                }
            }
            PanelEvent::Reveal { file, line, column } => {
                self.open_code(file, *line, *column, window, cx);
            }
        }
    }

    /// Says what a check found, once the rules are done. The dry run it asks for answers only with what a change would
    /// add, so the counts are those of the session, as in the status bar.
    fn report_check(&mut self, cx: &mut Context<Self>) {
        let replica = self.session.read(cx).client().replica();
        if !self.check_waits || replica.checking {
            return;
        }
        let counts = findings::counts(&replica.findings);
        let severity = if counts.errors > 0 {
            Severity::Error
        } else if counts.warnings > 0 {
            Severity::Warning
        } else {
            Severity::Success
        };
        let body = t!(
            "check-counts",
            errors = severity_count(Severity::Error, counts.errors),
            warnings = severity_count(Severity::Warning, counts.warnings)
        );
        self.check_waits = false;
        let toast = Toast::new(severity, t!("check-finished")).body(body);
        self.toasts.update(cx, |t, cx| t.push(toast, cx));
    }

    fn session_event(
        &mut self,
        _: &Entity<Session>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SessionEvent::Replied {
            reply: Reply::Done { notes, .. } | Reply::Proposed { notes, .. },
            ..
        } = event
            && !notes.is_empty()
        {
            let said: Vec<&str> = notes.iter().map(|n| n.message.as_str()).collect();
            let title = match notes.iter().all(|n| n.code == "ops.moves_alone") {
                true => t!("moves-alone"),
                false => t!("similar-notes"),
            };
            let toast = Toast::new(Severity::Info, title).body(said.join("\n"));
            self.toasts.update(cx, |t, cx| t.push(toast, cx));
        }
        match event {
            SessionEvent::Synced => {
                self.tell_place(cx);
                self.ask_sheets(cx);
                if let Some(centre) = self.pending_centre.take() {
                    self.restore_centre(&centre, window, cx);
                }
                if let Some(script) = self.script.take() {
                    self.run_script(script, window, cx);
                }
            }
            SessionEvent::Replied { id, reply } if Some(*id) == self.checking => {
                self.checking = None;
                match reply {
                    Reply::Done { .. } => {
                        self.check_waits = true;
                        self.report_check(cx);
                    }
                    Reply::Failed { message, .. } => {
                        let toast = Toast::new(Severity::Error, t!("check-failed")).body(message.clone());
                        self.toasts.update(cx, |t, cx| t.push(toast, cx));
                    }
                    // A dry run proposes nothing.
                    Reply::Proposed { .. } => {}
                }
            }
            SessionEvent::Replied { id, reply } if Some(*id) == self.exchanging => {
                self.exchanging = None;
                let toast = match reply {
                    Reply::Proposed { .. } => {
                        self.show_dock_panel(PanelId::Session.id(), false, window, cx);
                        Toast::new(Severity::Info, t!("import-board-proposed"))
                            .body(t!("import-board-proposed-hint"))
                    }
                    Reply::Done { .. } => Toast::new(Severity::Info, t!("import-board-nothing")),
                    Reply::Failed { code, message, .. } => {
                        let why = headed(self.session.read(cx).headlines(), code, message);
                        return self.not_imported(why, cx);
                    }
                };
                self.toasts.update(cx, |t, cx| t.push(toast, cx));
            }
            SessionEvent::Replied {
                reply: Reply::Proposed { .. },
                ..
            } => {
                let body = t!("kept-hint");
                self.toasts.update(cx, |t, cx| {
                    t.push(Toast::new(Severity::Warning, t!("kept")).body(body), cx)
                });
            }
            SessionEvent::Replied { id, reply } if self.exporting == Some(*id) => {
                self.exporting = None;
                let (severity, title, body) = crate::model::findings::exported(reply);
                self.toasts
                    .update(cx, |t, cx| t.push(Toast::new(severity, title).body(body), cx));
                match reply {
                    Reply::Done { findings, .. } if findings.is_empty() => {}
                    Reply::Done { .. } => self.show_panel(PanelId::Findings.id(), cx),
                    // The verdict says all that is in the way and what to do; a part without a footprint is no finding
                    // of the session.
                    _ => self.show_panel(PanelId::Ready.id(), cx),
                }
            }
            SessionEvent::Replied {
                id,
                reply: Reply::Failed { code, message, .. },
            } if self.import.is_none() && !self.library.read(cx).has_told(*id) => {
                let headlines = self.session.read(cx).headlines();
                let body = headed(headlines, code, &format!("{code}: {message}"));
                self.toasts.update(cx, |t, cx| {
                    t.push(Toast::new(Severity::Warning, t!("refused")).body(body), cx)
                });
            }
            SessionEvent::Replied {
                id,
                reply: Reply::Done { .. },
            } if self.documenting.as_ref().is_some_and(|(asked, _)| asked == id) => {
                if let Some((_, path)) = self.documenting.take() {
                    self.open_file(&path, window, cx);
                }
            }
            SessionEvent::Changed { files, .. } => {
                self.report_check(cx);
                if !files.is_empty() {
                    self.ask_sheets(cx);
                }
            }
            SessionEvent::Opened { path } if self.opening.as_ref().is_some_and(|(p, _)| p == path) => {
                if let Some((path, renderer)) = self.opening.take() {
                    self.open_in(&path, renderer, window, cx);
                }
            }
            SessionEvent::OpenFailed { path, message } => {
                self.opening.take_if(|(p, _)| p == path);
                let body = message.clone();
                self.toasts.update(cx, |t, cx| {
                    t.push(Toast::new(Severity::Warning, t!("open-failed")).body(body), cx)
                });
            }

            SessionEvent::Answered { id, answer } if Some(*id) == self.sheets_query => {
                self.sheets_query = None;
                if let QueryResult::Instances(instances) = &answer.result {
                    self.set_sheets(crate::model::sheets(instances), cx);
                }
            }
            SessionEvent::Vcs => self.repository_changed(cx),
            SessionEvent::Contexts => {
                let alone = self.session.read(cx).client().replica().contexts.module.clone();
                // Another root under the same sheet: its camera says nothing about this one. The scene came before.
                if alone != self.alone {
                    self.alone = alone;
                    self.schematic.update(cx, |c, cx| c.fit(cx));
                }
                self.ask_sheets(cx);
            }
            SessionEvent::TechnicalNames => cx.emit(WorkspaceEvent::LayoutChanged),
            SessionEvent::Modules => self.modules_changed(cx),
            SessionEvent::Commanded { by, command, args } => self.commanded(by, command, args, window, cx),
            SessionEvent::Measured(_) => self.bench_step(cx),
            SessionEvent::Closed => {
                self.toasts.update(cx, |t, cx| {
                    t.push(Toast::new(Severity::Error, t!("disconnected-toast")).sticky(), cx)
                });
            }
            _ => {}
        }
        cx.notify();
    }

    /// Has the session build something else. Without a design of its own a module starts at its root sheet.
    fn show_build(&mut self, build: Shown, cx: &mut Context<Self>) {
        if matches!(build, Shown::Module(_)) {
            self.show_sheet(String::new(), cx);
        }
        self.session.update(cx, |s, cx| s.show_build(build, cx));
    }

    fn show_designators(&mut self, choice: DesignatorChoice, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.show_designators(choice, cx));
    }
    fn show_place(&mut self, place: Place, cx: &mut Context<Self>) {
        match place {
            Place::Instance(path) => self.show_sheet(path, cx),
            Place::Alone(module) => self.show_build(Shown::Module(module), cx),
        }
    }

    /// The sheet the schematic shows.
    fn sheet(&self, cx: &App) -> String {
        match self.schematic.read(cx).view() {
            ViewKey::Schematic { sheet } => sheet.clone(),
            ViewKey::Board | ViewKey::File { .. } | ViewKey::Diff { .. } => String::new(),
        }
    }

    /// The module whose code the active tab shows, if it shows any.
    fn module_in_hand(&self, cx: &App) -> Option<ModuleInfo> {
        let active = self.area.read(cx).active_pane().read(cx).active()?.id.clone();
        let (file, _) = from_tab_id(&active)?;
        let list = &self.session.read(cx).client().replica().contexts;
        contexts::of_file(list, file).cloned()
    }

    /// Brings the selectors of the status bar up to what the session builds and the window shows.
    fn refresh_selectors(&mut self, cx: &mut Context<Self>) {
        let list = self.session.read(cx).client().replica().contexts.clone();
        let named = |c: &String| list.contexts.iter().position(|n| n == c);
        let at = list.context.as_ref().and_then(named);
        if list.contexts != self.context_names || at != self.context_select.read(cx).selected() {
            let options = list.contexts.iter();
            let options = options.map(|c| SelectOption::new(c.clone(), c.clone())).collect();
            self.context_names.clone_from(&list.contexts);
            self.context_select
                .update(cx, |s, cx| s.set_options(options, at, cx));
        }

        let (numbers, at) = contexts::numbers(&list);
        if numbers != self.numbers || at != self.numbers_select.read(cx).selected() {
            let options = numbers.iter();
            let options = options
                .map(|n| SelectOption::new(n.label.clone(), n.label.clone()))
                .collect();
            self.numbers = numbers;
            self.numbers_select
                .update(cx, |s, cx| s.set_options(options, at, cx));
        }

        let sheet = self.sheet(cx);
        let module = self
            .module_in_hand(cx)
            .or_else(|| contexts::of_sheet(&list, &sheet).cloned());
        let (places, at) = module.map_or((Vec::new(), None), |m| contexts::choices(&list, &m, &sheet));
        if places != self.places || at != self.place_select.read(cx).selected() {
            let options = places.iter();
            let options = options
                .map(|p| SelectOption::new(p.label.clone(), p.label.clone()))
                .collect();
            self.places = places;
            self.place_select
                .update(cx, |s, cx| s.set_options(options, at, cx));
        }
    }
    /// Asks which instances there are, for the schematic's page selector.
    fn ask_sheets(&mut self, cx: &mut Context<Self>) {
        let query = Query::Instances { prefix: None };
        self.sheets_query = self.session.update(cx, |s, cx| s.query(query, cx));
    }

    /// Shows the editor in `language`.
    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        crate::i18n::set_language(language, cx);
        self.session.update(cx, |s, cx| s.language_changed(cx));
        cx.notify();
    }
    fn set_sheets(&mut self, sheets: Vec<String>, cx: &mut Context<Self>) {
        if sheets == self.sheets {
            return;
        }
        let gone = !sheets.contains(&self.sheet(cx));
        self.schematic
            .update(cx, |c, cx| c.set_sheets(sheets.clone(), cx));
        self.sheets = sheets;
        if gone {
            self.show_sheet(String::new(), cx);
        }
    }

    /// Shows the schematic sheet `sheet` (`""` the root) in the schematic canvas.
    fn show_sheet(&mut self, sheet: String, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.show_sheet(&sheet, cx));
        self.schematic
            .update(cx, |c, cx| c.set_view(ViewKey::Schematic { sheet }, cx));
        self.tell_place(cx);
        self.follow_canvas(cx);
        cx.notify();
    }
    /// The pane a file opens in: the active one when it shows code, else one that holds code, so that files
    /// opened beside a canvas stay beside it.
    fn code_pane(&self, cx: &App) -> Entity<TabPane> {
        let area = self.area.read(cx);
        let active = area.active_pane();
        let is_file = |t: &Tab| from_tab_id(&t.id).is_some();
        if active.read(cx).active().is_some_and(is_file) {
            return active.clone();
        }
        let holds = |p: &Entity<TabPane>| p.read(cx).tabs().iter().any(is_file);
        area.panes()
            .into_iter()
            .find(holds)
            .unwrap_or_else(|| active.clone())
    }
    /// Opens `path` in the renderer the project prefers for it (`[editor] open`), or the default of its kind.
    pub fn open_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_in(path, None, window, cx);
    }

    /// Opens the code of `path` at a zero-based line and column.
    pub fn open_code(
        &mut self,
        path: &str,
        line: u32,
        column: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_file(path, Renderer::Code, window, cx);
        if let Some(view) = self.file_view(path, Renderer::Code, cx) {
            view.update(cx, |v, cx| v.go_to(line, column, window, cx));
        }
    }

    /// Opens `path` in `renderer`, or in the preferred one. What a document is can take its text, so one that
    /// was not opened yet is shown when the text is there.
    pub fn open_in(
        &mut self,
        path: &str,
        renderer: Option<Renderer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.opening = None;
        let session = self.session.read(cx);
        let replica = session.client().replica();
        if !replica.files.contains_key(path) {
            // An unknown file is asked for too: the answer says that there is none.
            self.opening = Some((path.to_owned(), renderer));
            self.session.update(cx, |s, cx| s.open_document(path, cx));
            return;
        }
        let renderer = renderer
            .filter(|r| files::renderers(replica, session.root_file(), path).contains(r))
            .unwrap_or_else(|| files::preferred(replica, session.root_file(), path));
        self.show_file(path, renderer, window, cx);
    }

    /// Shows the tab of `path` in `renderer`, a new one when none is open.
    fn show_file(&mut self, path: &str, renderer: Renderer, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_canvas(renderer, cx) || self.activate_tab(&tab_id(path, renderer), cx) {
            return;
        }
        let tab = self.file_tab(path, renderer, window, cx);
        let pane = self.code_pane(cx);
        pane.update(cx, |pane, cx| {
            pane.add(tab, cx);
            pane.activate(pane.tabs().len() - 1, cx);
        });
    }

    /// Activates the centre tab `id`; `false` if there is none.
    fn activate_tab(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some((pane, index)) = self.area.read(cx).find(id, cx) else {
            return false;
        };
        pane.update(cx, |p, cx| p.activate(index, cx));
        true
    }

    /// The canvas shown in the centre, if a canvas is shown.
    fn active_canvas(&self, cx: &App) -> Option<Entity<CanvasView>> {
        self.canvas_in(self.area.read(cx).active_pane(), cx)
    }

    /// Tells the other participants what the centre shows.
    fn tell_place(&self, cx: &mut Context<Self>) {
        let view = self
            .active_canvas(cx)
            .map(|canvas| canvas.read(cx).view().clone());
        let tab = self.area.read(cx).active_pane().read(cx).active();
        let file = tab.and_then(|t| Some(from_tab_id(&t.id)?.0.to_owned()));
        let file = file.filter(|_| view.is_none());
        self.session.update(cx, |s, cx| s.look_at(view, file, cx));
    }

    /// The layers panel lists the layers of the canvas that is used; beside code those of the last one.
    fn follow_canvas(&self, cx: &mut Context<Self>) {
        let Some(canvas) = self.active_canvas(cx) else {
            return;
        };
        let view = canvas.read(cx).view().clone();
        self.session.update(cx, |s, cx| s.set_canvas(view, cx));
    }

    /// The canvases on screen, the active one first.
    fn canvases(&self, cx: &App) -> Vec<Entity<CanvasView>> {
        let panes = self.area.read(cx).panes();
        let shown = panes.iter().filter_map(|pane| self.canvas_in(pane, cx));
        self.active_canvas(cx).into_iter().chain(shown).collect()
    }

    /// The canvas the command `command` is for: the active one when it does something there, else one on screen, else
    /// the one of its scope.
    fn canvas_for(&self, command: CommandId, cx: &App) -> Entity<CanvasView> {
        let scope = command.spec().scope;
        if command == CommandId::Toggle3d || scope == Scope::Space {
            // 3D is the board's: the schematic has no bodies.
            return self.board.clone();
        }
        let shown = self.canvases(cx);
        let fits = |c: &Entity<CanvasView>| scope.covers(c.read(cx).tool_view());
        shown.into_iter().find(fits).unwrap_or_else(|| match scope {
            Scope::Board => self.board.clone(),
            _ => self.schematic.clone(),
        })
    }

    /// Brings `canvas` on screen when it is not.
    fn show(&mut self, canvas: &Entity<CanvasView>, cx: &mut Context<Self>) {
        if !self.canvases(cx).contains(canvas) {
            let tab = if *canvas == self.board {
                BOARD_TAB
            } else {
                SCHEMATIC_TAB
            };
            self.activate_tab(tab, cx);
        }
    }

    fn canvas_in(&self, pane: &Entity<TabPane>, cx: &App) -> Option<Entity<CanvasView>> {
        let id = pane.read(cx).active()?.id.clone();
        match id.as_ref() {
            SCHEMATIC_TAB => Some(self.schematic.clone()),
            BOARD_TAB => Some(self.board.clone()),
            COMPARE_TAB => Some(self.compared()?.read(cx).canvas().clone()),
            id => {
                let (path, renderer) = from_tab_id(id)?;
                self.file_view(path, renderer, cx)?.read(cx).canvas().cloned()
            }
        }
    }

    /// What takes the keyboard in `pane`: its active tab's canvas or editor, else its tab strip.
    fn pane_focus(&self, pane: &Entity<TabPane>, cx: &App) -> FocusHandle {
        let pane = pane.read(cx);
        let content = match pane.active().map(|t| t.id.as_ref()) {
            Some(SCHEMATIC_TAB) => Some(self.schematic.read(cx).focus_handle()),
            Some(BOARD_TAB) => Some(self.board.read(cx).focus_handle()),
            Some(FINDINGS_TAB) => Some(self.findings_table.read(cx).focus_handle(cx)),
            Some(CONFLICTS_TAB) => Some(self.conflicts.read(cx).focus_handle(cx)),
            Some(COMPARE_TAB) => self.compared().map(|v| v.read(cx).focus_handle(cx)),
            Some(MODULES_TAB) => Some(self.modules.read(cx).focus_handle(cx)),
            Some(WAVES_TAB) => Some(self.waves.read(cx).focus_handle(cx)),
            Some(id) => from_tab_id(id)
                .and_then(|(path, renderer)| self.file_view(path, renderer, cx))
                .map(|v| v.read(cx).focus_handle(cx)),
            None => None,
        };
        content.unwrap_or_else(|| pane.focus_handle(cx))
    }

    fn focus_centre(&self, window: &mut Window, cx: &mut App) {
        let pane = self.area.read(cx).active_pane().clone();
        self.pane_focus(&pane, cx).focus(window, cx);
    }

    /// After panes or tabs changed: the focus follows the active pane, unless it is in a dock or a dialog. A
    /// focused view that is gone would leave the workspace's keys dead.
    fn keep_focus(&self, window: &mut Window, cx: &mut App) {
        let dock = self.dock.read(cx);
        let elsewhere = DockSide::BOTH
            .into_iter()
            .any(|side| dock.contains_focus(side, window, cx))
            || self.insert.is_some()
            || self.similar.is_some()
            || self.ordering.is_some()
            || self.import.is_some()
            || self.prompt.is_some()
            || self.palette.is_some()
            || self.form.is_some();
        if !elsewhere {
            self.focus_centre(window, cx);
        }
    }

    /// Takes the focus out of a dock that closed.
    fn leave_closed_docks(&self, window: &mut Window, cx: &mut App) {
        let dock = self.dock.read(cx);
        let lost = DockSide::BOTH
            .into_iter()
            .any(|side| !dock.is_open(side, cx) && dock.contains_focus(side, window, cx));
        if lost {
            self.focus_centre(window, cx);
        }
    }

    /// Shows `panel` and gives it the keyboard; hides its side instead when `hide` says so for a panel that is
    /// on screen.
    fn show_dock_panel(&mut self, panel: &str, hide: bool, window: &mut Window, cx: &mut Context<Self>) {
        let dock = self.dock.read(cx);
        if hide && dock.is_showing(panel, cx) {
            if let Some(side) = dock.side_of(panel, cx) {
                self.dock.update(cx, |d, cx| d.set_open(side, false, cx));
            }
            return;
        }
        self.dock.update(cx, |d, cx| d.show(panel, cx));
        let shown = self
            .dock
            .read(cx)
            .side_of(panel, cx)
            .and_then(|side| self.dock.read(cx).active(side, cx));
        if let Some(shown) = shown.filter(|p| self.dock.read(cx).is_showing(&p.id, cx)) {
            shown.focus.focus(window, cx);
        }
    }

    /// The root file's code on the left of the canvas, in a pane of its own.
    fn code_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let canvas = match self.active_canvas(cx) {
            Some(canvas) if canvas == self.board => BOARD_TAB,
            _ => SCHEMATIC_TAB,
        };
        let root = self.session.read(cx).root_file().to_owned();
        let file = tab_id(&root, Renderer::Code);
        let Some((beside, _)) = self.area.read(cx).find(canvas, cx) else {
            return;
        };
        if let Some((pane, index)) = self.area.read(cx).find(&file, cx) {
            if pane != beside {
                self.activate_tab(canvas, cx);
                self.activate_tab(&file, cx);
                self.focus_centre(window, cx);
                return;
            }
            pane.update(cx, |p, cx| p.close(index, cx));
        }
        let tab = self.file_tab(&root, Renderer::Code, window, cx);
        self.activate_tab(canvas, cx);
        self.area
            .update(cx, |a, cx| a.split(&beside, tab, Edge::Left, cx));
    }

    /// Opens the source of the selection beside the canvas in use, or beside the one on screen.
    fn go_to_source(&mut self, cx: &mut Context<Self>) {
        let area = self.area.read(cx);
        let shown = |canvas: &Entity<CanvasView>, id: &str| {
            let on_screen = |p: &Entity<TabPane>| p.read(cx).active().is_some_and(|t| t.id.as_ref() == id);
            area.panes().iter().any(on_screen).then(|| canvas.clone())
        };
        let canvas = self
            .active_canvas(cx)
            .or_else(|| shown(&self.schematic, SCHEMATIC_TAB))
            .or_else(|| shown(&self.board, BOARD_TAB));
        match canvas {
            Some(canvas) => canvas.update(cx, |c, cx| c.go_to_source(cx)),
            None => self.no_source(cx),
        }
    }

    fn no_source(&mut self, cx: &mut Context<Self>) {
        let hint = t!("source-none-hint");
        self.toasts.update(cx, |t, cx| {
            t.push(Toast::new(Severity::Info, t!("source-none")).body(hint), cx)
        });
    }

    /// Puts the cursor of the code at the statement `at` of something drawn in the tab `tab`. With `beside` the
    /// code opens in a pane beside that tab and takes the keyboard; without, only a pane that shows code
    /// already follows, and the keyboard stays.
    fn show_source(
        &mut self,
        tab: &str,
        at: &Location,
        beside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.area.read(cx);
        let (Some(start), Some((home, _))) = (at.start, area.find(tab, cx)) else {
            return;
        };
        let is_code = |p: &Entity<TabPane>| {
            let pane = p.read(cx);
            let renderer = pane.active().and_then(|t| from_tab_id(&t.id)).map(|(_, r)| r);
            *p != home && renderer == Some(Renderer::Code)
        };
        let code = area.panes().into_iter().find(is_code);
        let open = area.find(&tab_id(&at.file, Renderer::Code), cx);
        let pane = match open {
            Some((pane, index)) if pane != home && (beside || is_code(&pane)) => {
                pane.update(cx, |p, cx| p.activate(index, cx));
                pane
            }
            _ if !beside && code.is_none() => return,
            // Behind the canvas, in its own pane, the code would hide it.
            open => {
                if let Some((pane, index)) = open {
                    pane.update(cx, |p, cx| p.close(index, cx));
                }
                let tab = self.file_tab(&at.file, Renderer::Code, window, cx);
                match code {
                    Some(pane) => {
                        pane.update(cx, |p, cx| p.add(tab, cx));
                        pane
                    }
                    None => {
                        self.area.update(cx, |a, cx| a.split(&home, tab, Edge::Left, cx));
                        self.area.read(cx).active_pane().clone()
                    }
                }
            }
        };
        let active = if beside { &pane } else { &home };
        self.area.update(cx, |a, cx| a.set_active(active, cx));
        if let Some(view) = self.file_view(&at.file, Renderer::Code, cx) {
            view.update(cx, |v, cx| {
                if beside {
                    v.go_to(start.line, start.column, window, cx);
                } else {
                    v.show(start.line, start.column, window, cx);
                }
            });
        }
    }

    /// The keyboard regions in order: the toolbar, the left dock, every pane of the centre, the right dock,
    /// the status bar.
    fn regions(&self, cx: &App) -> Vec<Region> {
        let dock = self.dock.read(cx);
        let side = |side| {
            dock.active(side, cx)
                .filter(|_| dock.is_open(side, cx))
                .map(|p| Region::Dock(side, p.focus))
        };
        let panes = self.area.read(cx).panes();
        let centre = panes.into_iter().map(|pane| {
            let focus = self.pane_focus(&pane, cx);
            Region::Pane(pane, focus)
        });
        std::iter::once(Region::Bar(self.toolbar_focus.clone()))
            .chain(side(DockSide::Left))
            .chain(centre)
            .chain(side(DockSide::Right))
            .chain([Region::Bar(self.status_focus.clone())])
            .collect()
    }

    /// Moves the keyboard focus `step` regions on (F6, shift-F6), from the region that has it.
    fn focus_region(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let regions = self.regions(cx);
        let n = regions.len() as isize;
        let current = regions
            .iter()
            .position(|region| match region {
                Region::Bar(focus) => focus.contains_focused(window, cx),
                Region::Dock(side, _) => self.dock.read(cx).contains_focus(*side, window, cx),
                Region::Pane(pane, _) => pane.read(cx).contains_focus(window, cx),
            })
            .map_or(-1, |i| i as isize);
        let next = if current < 0 && step < 0 {
            n - 1
        } else {
            (current + step).rem_euclid(n)
        };
        match regions.get(next as usize) {
            Some(Region::Bar(focus)) => {
                focus.focus(window, cx);
                window.focus_next(cx);
            }
            Some(Region::Dock(_, focus)) => focus.focus(window, cx),
            Some(Region::Pane(pane, focus)) => {
                self.area.update(cx, |a, cx| a.set_active(pane, cx));
                focus.focus(window, cx);
            }
            None => {}
        }
    }

    /// Gives the keyboard back to what had it before a palette or form opened.
    fn focus_before(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.before.take() {
            Some(before) => before.focus(window, cx),
            None => self.focus_centre(window, cx),
        }
    }
    fn selected_name(&self, cx: &App) -> Option<String> {
        let selected = self.session.read(cx).selected()?;
        selected.design_name().map(str::to_owned)
    }

    /// Puts the net or instance `name` in focus where the person sees it: on a canvas on screen that draws it, else on
    /// its sheet. `by` is who points at it, when it is not the person here.
    fn point_at(&mut self, name: &str, by: Option<&str>, cx: &mut Context<Self>) -> Option<FocusTarget> {
        let target = self.session.update(cx, |s, cx| {
            if !s.focus_on(name, cx) {
                return None;
            }
            let focus = &mut s.client_mut().view.focus;
            if let Some(by) = by {
                focus.set_by(by);
            }
            focus.sticky(Canvas::Board).cloned()
        });
        let Some(target) = target else {
            self.toasts.update(cx, |t, cx| {
                t.push(Toast::new(Severity::Info, t!("log-no-focus", target = name)), cx)
            });
            return None;
        };
        let (FocusTarget::Net(drawn) | FocusTarget::Wiring(drawn)) = &target;
        let on_screen = self
            .canvases(cx)
            .into_iter()
            .find(|c| c.read(cx).shows(drawn, cx));
        let canvas = match on_screen {
            Some(canvas) => canvas,
            None => {
                if !self.schematic.read(cx).shows(drawn, cx) {
                    let inside =
                        |sheet: &&String| !sheet.is_empty() && *sheet != drawn && within(drawn, sheet);
                    let owner = self.sheets.iter().filter(inside).max_by_key(|s| s.len());
                    self.show_sheet(owner.cloned().unwrap_or_default(), cx);
                }
                self.schematic.clone()
            }
        };
        self.show(&canvas, cx);
        canvas.update(cx, |c, cx| c.bring_into_sight(drawn, cx));
        Some(target)
    }

    /// The code tab in front: its file and view.
    fn active_code(&self, cx: &App) -> Option<(String, Entity<FileView>)> {
        let id = self.area.read(cx).active_pane().read(cx).active()?.id.clone();
        let (path, renderer) = from_tab_id(&id).filter(|(_, r)| *r == Renderer::Code)?;
        Some((path.to_owned(), self.file_view(path, renderer, cx)?))
    }

    /// Selects what the name at the cursor of the code stands for, and shows it.
    fn go_to_view(&mut self, cx: &mut Context<Self>) {
        let Some((_, view)) = self.active_code(cx) else {
            return;
        };
        let name = view.read(cx).code().and_then(|code| {
            let editor = code.read(cx).editor().read(cx);
            names::path_at(&editor.value(), editor.cursor()).map(str::to_owned)
        });
        let found = name.as_ref().and_then(|name| {
            let session = self.session.read(cx);
            names::find(session.client().replica(), name)
        });
        let Some(found) = found else {
            let title = match name {
                Some(name) => t!("go-to-view-nothing", name = name),
                None => t!("go-to-view-no-name"),
            };
            return self
                .toasts
                .update(cx, |t, cx| t.push(Toast::new(Severity::Info, title), cx));
        };
        let drawn = found.design_name().map(str::to_owned);
        self.select(Some(found), cx);
        if let Some(drawn) = drawn {
            self.point_at(&drawn, None, cx);
        }
    }

    /// Runs a command (palette, keys, toolbar).
    pub fn run(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        self.run_call(command, &Call::by_hand(None), window, cx);
    }

    /// Runs a command on the canvas it is for.
    fn run_on_canvas(
        &mut self,
        command: CommandId,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let canvas = self.canvas_for(command, cx);
        // What asks about the selection, asks where the person is.
        if !matches!(
            command,
            CommandId::Rename
                | CommandId::NameNet
                | CommandId::JoinNets
                | CommandId::LabelNet
                | CommandId::ExpandBlock
                | CommandId::EndFocus
        ) {
            self.show(&canvas, cx);
        }
        // An agent's tool lies ready; it does not take the keyboard from someone who types.
        if call.by_hand && (tools::mode(command).is_some() || tools::walks(command)) {
            canvas.read(cx).focus_handle().focus(window, cx);
        }
        canvas.update(cx, |c, cx| c.run(command, call, window, cx));
    }

    fn run_call(&mut self, command: CommandId, call: &Call, window: &mut Window, cx: &mut Context<Self>) {
        let role = self.session.read(cx).role();
        if !command.allowed(role) {
            self.toasts.update(cx, |t, cx| {
                t.push(
                    Toast::new(Severity::Info, t!("read-only")).body(t!("read-only-hint")),
                    cx,
                )
            });
            return;
        }
        match command {
            CommandId::OpenPalette => self.open_palette(false, window, cx),
            CommandId::OpenFile => match argument(&call.args, "path") {
                Some(path) => self.open_file(path, window, cx),
                None => self.open_palette(true, window, cx),
            },
            CommandId::Check => {
                self.checking = self.session.update(cx, |s, cx| s.check_design(cx));
            }
            CommandId::RunTests => {
                self.dock.update(cx, |d, cx| d.show(PanelId::Tests.id(), cx));
                self.tests.update(cx, |t, cx| t.run(cx));
            }
            CommandId::Probe => self.probe(call, cx),
            CommandId::ClearProbes => self.session.update(cx, |s, cx| s.clear_probes(cx)),
            CommandId::Waves => {
                let run = call.args.get("run").and_then(|v| v.as_i64());
                // A run that cannot be is none of the test's.
                let run = run.map(|run| usize::try_from(run).unwrap_or(0));
                let test = argument(&call.args, "test").map(str::to_owned);
                self.open_waves(cx);
                self.tests
                    .update(cx, |t, cx| t.show_run(test.as_deref(), run, cx));
            }
            CommandId::Undo => {
                self.session.update(cx, |s, cx| s.undo(cx));
            }
            CommandId::Redo => {
                self.session.update(cx, |s, cx| s.redo(cx));
            }

            CommandId::ShowSchematic => {
                let named = argument(&call.args, "sheet").map(str::to_owned);
                // From the code of a module to the sheet of that module.
                let module = self.module_in_hand(cx).filter(|_| named.is_none());
                if let Some(sheet) = named {
                    self.show_sheet(sheet, cx);
                }
                self.activate_tab(SCHEMATIC_TAB, cx);
                if let Some(module) = module {
                    let sheet = self.sheet(cx);
                    let list = &self.session.read(cx).client().replica().contexts;
                    let place = contexts::first_place(list, &module, &sheet);
                    if place != Place::Instance(sheet) {
                        self.show_place(place, cx);
                    }
                }
            }
            CommandId::ShowContext => {
                let list = &self.session.read(cx).client().replica().contexts;
                let named = argument(&call.args, "name").map(str::to_owned);
                if let Some(name) = named.or_else(|| contexts::next_context(list).cloned()) {
                    self.show_build(Shown::Context(name), cx);
                }
            }
            CommandId::ShowDesignators => {
                let list = &self.session.read(cx).client().replica().contexts;
                let given = |name| argument(&call.args, name);
                let choice = contexts::switched(list, given("role"), given("context"), given("place"));
                self.show_designators(choice, cx);
            }
            CommandId::ShowBoard => {
                // From its 3D view back to the plan; from elsewhere to the view it was left in.
                if self.active_canvas(cx).as_ref() == Some(&self.board) {
                    self.board.update(cx, |c, cx| c.set_mode(Mode::Plan, cx));
                }
                self.activate_tab(BOARD_TAB, cx);
            }
            CommandId::ShowCode => {
                let root = self.session.read(cx).root_file().to_owned();
                self.show_file(&root, Renderer::Code, window, cx);
            }
            CommandId::ToggleTheme => {
                let t = theme(cx);
                crate::kit::set_theme(cx, Theme::new(t.appearance.toggled(), t.density));
                let views: Vec<_> = self.files.iter().filter_map(gpui::WeakEntity::upgrade).collect();
                for view in views {
                    if let Some(code) = view.read(cx).code().cloned() {
                        code.update(cx, |v, cx| v.restyle(cx));
                    }
                }
            }
            CommandId::SwitchLanguage => cx.emit(WorkspaceEvent::LanguageChosen(language().next())),
            CommandId::ToggleLeft => self.dock.update(cx, |d, cx| d.toggle(DockSide::Left, cx)),
            CommandId::ToggleRight => self.dock.update(cx, |d, cx| d.toggle(DockSide::Right, cx)),
            CommandId::PanelProject
            | CommandId::PanelOutline
            | CommandId::PanelSearch
            | CommandId::PanelLibrary
            | CommandId::PanelInspector
            | CommandId::PanelFindings
            | CommandId::PanelLayers
            | CommandId::PanelSession
            | CommandId::PanelReady
            | CommandId::PanelCurrent
            | CommandId::PanelTests
            | CommandId::PanelQuote => {
                let Some(panel) = PanelId::ALL.into_iter().find(|p| p.command() == command) else {
                    return;
                };
                let dock = self.dock.read(cx);
                let focused = dock.contains_focus(panel.side(), window, cx);
                self.show_dock_panel(panel.id(), focused, window, cx);
            }
            CommandId::SplitRight | CommandId::SplitDown => {
                let edge = if command == CommandId::SplitRight {
                    Edge::Right
                } else {
                    Edge::Bottom
                };
                let pane = self.area.read(cx).active_pane().clone();
                if !pane.update(cx, |p, cx| p.split_active(edge, cx)) {
                    let hint = t!("split-one-hint");
                    self.toasts.update(cx, |t, cx| {
                        t.push(Toast::new(Severity::Info, t!("split-one")).body(hint), cx)
                    });
                }
            }
            CommandId::CloseTab => {
                let pane = self.area.read(cx).active_pane().clone();
                pane.update(cx, |p, cx| p.close_active(cx));
            }
            CommandId::CodeBeside => self.code_beside(window, cx),
            CommandId::SwitchRenderer => match self.next_renderer(cx) {
                Some((path, from, to)) => self.switch_renderer(&path, from, to, window, cx),
                None => self.no_renderer(cx),
            },
            CommandId::RendererBeside => self.renderer_beside(window, cx),
            CommandId::GoToSource => self.go_to_source(cx),
            CommandId::FindingsTable => self.open_findings_table(cx),
            CommandId::MergeConflicts => {
                self.open_conflicts(cx);
                self.focus_centre(window, cx);
            }
            CommandId::Compare => {
                let given = |name| argument(&call.args, name);
                let named = ["old", "new", "old_context", "new_context"].map(given);
                let [old, new, old_context, new_context] = named;
                let sides = Sides::of(old, new, old_context, new_context);
                // Without a word about the states the open comparison comes to the front as it is.
                self.open_comparison(named.iter().any(Option::is_some).then_some(sides), window, cx);
                self.focus_centre(window, cx);
            }
            CommandId::WasmModules => {
                self.open_modules(cx);
                self.focus_centre(window, cx);
            }
            CommandId::NextRegion => self.focus_region(1, window, cx),
            CommandId::PrevRegion => self.focus_region(-1, window, cx),
            // The insert dialog asks for the parameters too; the palette of `commands::parts` stays for
            // the parts it lists by name.
            CommandId::InsertPart => self.open_insert(None, window, cx),
            CommandId::ImportDrawing => {
                self.open_import(window, cx);
            }
            CommandId::ImportBoard => match argument(&call.args, "path").map(str::to_owned) {
                Some(path) => self.import_board(&path, None, cx),
                None => {
                    self.picking_board = true;
                    cx.emit(WorkspaceEvent::PickBoard);
                }
            },
            CommandId::GenerateDocumentation => match argument(&call.args, "template") {
                Some(template) => self.generate_document(template, window, cx),
                None => self.open_palette_of(commands::documents(), window, cx),
            },
            CommandId::FindSimilar => self.open_similar(false, window, cx),
            // With a value there is nothing left to ask.
            CommandId::EditParts if call.args.contains_key("value") => {
                self.session
                    .update(cx, |s, cx| s.perform(command, &call.args, cx));
            }
            CommandId::EditParts => self.open_similar(true, window, cx),
            CommandId::SetOrder if call.args.is_empty() => {
                let dialog = cx.new(|cx| OrderDialog::new(self.session.clone(), window, cx));
                self.open_ordering(dialog, window, cx);
            }
            CommandId::SetOrder | CommandId::FetchOffers => {
                self.session
                    .update(cx, |s, cx| s.perform(command, &call.args, cx));
            }
            CommandId::Solve => {
                let of = argument(&call.args, "of").and_then(Solvable::parse);
                self.open_solve(of.unwrap_or_default(), window, cx);
            }
            CommandId::ChoosePart => self.open_choose(argument(&call.args, "path"), window, cx),
            CommandId::SymbolStyle => match argument(&call.args, "style") {
                Some(style) => self.set_symbol_style(style, cx),
                None => self.open_palette_of(commands::symbol_styles(), window, cx),
            },
            CommandId::ExportFab => match argument(&call.args, "with_errors") {
                Some(with_errors) => self.export(with_errors == "true", cx),
                None => self.open_palette_of(commands::exports(), window, cx),
            },
            CommandId::AddPort => self.open_form(FormKind::Port { net: false }, window, cx),
            CommandId::AddNet => self.open_form(FormKind::Port { net: true }, window, cx),
            CommandId::AddCheck => self.open_form(FormKind::Check, window, cx),
            CommandId::SetModel => self.open_fitting(window, cx),
            CommandId::SetOutline => {
                self.activate_tab(BOARD_TAB, cx);
                self.open_prompt(Ask::Outline, window, cx);
            }
            CommandId::FocusSelection => {
                if let Some(name) = self.selected_name(cx) {
                    self.point_at(&name, None, cx);
                }
            }
            CommandId::FormatFile => {
                let root = || self.session.read(cx).root_file().to_owned();
                let path = self.active_code(cx).map_or_else(root, |(path, _)| path);
                let given = args([("path", &path)]);
                self.session.update(cx, |s, cx| s.perform(command, &given, cx));
            }
            CommandId::GoToView => self.go_to_view(cx),
            // The rest is a canvas's, which names every command it leaves to this match.
            _ => self.run_on_canvas(command, call, window, cx),
        }
        // Who goes to a view works in it next.
        let is_view = matches!(
            command,
            CommandId::ShowSchematic | CommandId::ShowBoard | CommandId::Toggle3d | CommandId::ShowCode
        );
        if is_view && call.by_hand {
            self.focus_centre(window, cx);
        }
        cx.notify();
    }

    /// Runs `script` once the first snapshot arrived (at once if it already did).
    pub fn set_script(&mut self, script: Script, window: &mut Window, cx: &mut Context<Self>) {
        let synced = !self.session.read(cx).client().replica().scenes.is_empty();
        if synced {
            self.run_script(script, window, cx);
        } else {
            self.script = Some(script);
        }
    }

    fn run_script(&mut self, script: Script, window: &mut Window, cx: &mut Context<Self>) {
        match &script.open {
            Some((file, Some(line))) => self.open_code(file, *line, 0, window, cx),
            Some((file, None)) => self.open_in(file, script.renderer, window, cx),
            None => {}
        }
        if let Some(command) = script.view {
            self.run(command, window, cx);
        }
        if script.select.is_some() {
            self.select(script.select.clone(), cx);
        }
        if let Some(command) = script.copper {
            self.run(command, window, cx);
        }
        if script.follow {
            for canvas in [&self.schematic, &self.board] {
                canvas.update(cx, |c, cx| c.follow(Some(true), cx));
            }
        }
        if let Some(target) = &script.focus {
            self.session.update(cx, |s, cx| s.focus_on(target, cx));
        }
        for panel in &script.panels {
            match panel.as_str() {
                "compare" => self.open_comparison(None, window, cx),
                panel => self.show_panel(panel, cx),
            }
        }
        if let Some((instance, count)) = &script.bench {
            self.bench = Some(Bench {
                instance: instance.clone(),
                left: *count,
                total: *count,
                step: 0,
            });
            self.bench_step(cx);
        }
        if let Some(query) = &script.palette {
            match query.strip_prefix("file:") {
                Some(rest) => self.palette_query(true, rest, window, cx),
                None => self.palette_query(false, query, window, cx),
            }
        }
    }
    /// Selects a design object by its row id or path (`r1`, `net:VCC`), as a click would.
    pub fn select(&mut self, selected: Option<Selected>, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.select(selected, cx));
    }

    /// Shows the panel `id` ([`PanelId::id`]), or a view of the centre: the table of findings (`findings-table`),
    /// the open merge (`conflicts`), the WebAssembly modules (`modules`), the curves of the tests (`waves`).
    pub fn show_panel(&mut self, id: &str, cx: &mut Context<Self>) {
        match id {
            "findings-table" => self.open_findings_table(cx),
            "conflicts" => self.open_conflicts(cx),
            "modules" => self.open_modules(cx),
            "waves" => self.open_waves(cx),
            _ => self.dock.update(cx, |d, cx| d.show(id, cx)),
        }
    }

    fn open_conflicts(&mut self, cx: &mut Context<Self>) {
        if !self.activate_tab(CONFLICTS_TAB, cx) {
            let pane = self.area.read(cx).active_pane().clone();
            pane.update(cx, |p, cx| {
                p.add(conflicts_tab(&self.conflicts), cx);
                p.activate(p.tabs().len() - 1, cx);
            });
        }
    }

    fn compared(&self) -> Option<Entity<CompareView>> {
        self.comparison.as_ref()?.upgrade()
    }

    /// The comparison of `sides`; without them the open one, or one of the last commit with the texts as they are now.
    fn comparison(
        &mut self,
        sides: Option<Sides>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<CompareView> {
        if let Some(view) = self.compared() {
            if let Some(sides) = sides {
                view.update(cx, |v, cx| v.compare(sides, cx));
            }
            return view;
        }
        let sides = sides.unwrap_or_else(|| Sides::of(None, None, None, None));
        let view = cx.new(|cx| CompareView::new(self.session.clone(), sides, cx));
        cx.subscribe_in(&view, window, |this, _, event: &CompareEvent, window, cx| {
            let CompareEvent::Run(command) = event;
            this.run(*command, window, cx);
        })
        .detach();
        self.comparison = Some(view.downgrade());
        view
    }

    fn open_comparison(&mut self, sides: Option<Sides>, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.comparison(sides, window, cx);
        if !self.activate_tab(COMPARE_TAB, cx) {
            let pane = self.area.read(cx).active_pane().clone();
            pane.update(cx, |p, cx| {
                p.add(compare_tab(&view), cx);
                p.activate(p.tabs().len() - 1, cx);
            });
        }
    }
    fn open_modules(&mut self, cx: &mut Context<Self>) {
        if !self.activate_tab(MODULES_TAB, cx) {
            let pane = self.area.read(cx).active_pane().clone();
            pane.update(cx, |p, cx| {
                p.add(modules_tab(&self.modules), cx);
                p.activate(p.tabs().len() - 1, cx);
            });
        }
    }

    /// Says that modules wait for trust, once until there are more.
    fn modules_changed(&mut self, cx: &mut Context<Self>) {
        let count = waiting(&self.session.read(cx).client().replica().modules);
        if count > self.untrusted {
            let body = t!("modules-waiting-hint");
            self.toasts.update(cx, |t, cx| {
                t.push(Toast::new(Severity::Warning, waiting_label(count)).body(body), cx)
            });
        }
        self.untrusted = count;
        cx.notify();
    }

    /// Says once that Git left a merge open.
    fn repository_changed(&mut self, cx: &mut Context<Self>) {
        let vcs = self.session.read(cx).client().replica().vcs.as_ref();
        let open = git_status(vcs).and_then(|g| g.conflicts);
        if let Some(count) = open.filter(|_| !self.merging) {
            let title = t!("merge-stopped", conflicts = conflicts_label(count));
            let body = t!("merge-stopped-hint");
            self.toasts.update(cx, |t, cx| {
                t.push(Toast::new(Severity::Warning, title).body(body), cx)
            });
        }
        self.merging = open.is_some();
    }

    fn open_waves(&mut self, cx: &mut Context<Self>) {
        if !self.activate_tab(WAVES_TAB, cx) {
            let pane = self.area.read(cx).active_pane().clone();
            pane.update(cx, |p, cx| {
                p.add(waves_tab(&self.waves), cx);
                p.activate(p.tabs().len() - 1, cx);
            });
        }
    }

    /// Puts a probe on the named or selected net or takes it off; one that is new shows its curve.
    fn probe(&mut self, call: &Call, cx: &mut Context<Self>) {
        let selected = match self.session.read(cx).selected() {
            Some(Selected::Net(net)) => Some(net.clone()),
            _ => None,
        };
        let Some(net) = argument(&call.args, "net").map(str::to_owned).or(selected) else {
            let toast = Toast::new(Severity::Info, t!("probe-no-net")).body(t!("probe-no-net-hint"));
            self.toasts.update(cx, |t, cx| t.push(toast, cx));
            return;
        };
        if self.session.update(cx, |s, cx| s.probe_net(&net, call.on(), cx)) {
            self.dock.update(cx, |d, cx| d.show(PanelId::Tests.id(), cx));
            self.tests.update(cx, |t, cx| t.run(cx));
        }
    }

    fn open_findings_table(&mut self, cx: &mut Context<Self>) {
        if !self.activate_tab(FINDINGS_TAB, cx) {
            let pane = self.area.read(cx).active_pane().clone();
            pane.update(cx, |p, cx| {
                p.add(findings_tab(&self.findings_table), cx);
                p.activate(p.tabs().len() - 1, cx);
            });
        }
    }

    /// The board canvas (for shells that script it).
    pub fn board(&self) -> &Entity<CanvasView> {
        &self.board
    }

    fn open_palette(&mut self, files: bool, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let entries = if files {
            let replica = session.client().replica();
            let paths: std::collections::BTreeSet<&String> =
                replica.files.keys().chain(replica.documents.keys()).collect();
            commands::files(paths.into_iter().map(String::as_str))
        } else {
            commands::palette(session.role())
        };
        self.open_palette_of(entries, window, cx);
    }

    fn open_palette_of(
        &mut self,
        entries: Vec<crate::kit::Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The palette takes the focus as it is made; from one palette into the next the first place counts.
        if self.palette.is_none() {
            self.before = window.focused(cx);
        }
        let palette = cx.new(|cx| CommandPalette::new(entries, window, cx));
        let subscription = cx.subscribe_in(&palette, window, |this, _, event: &PaletteEvent, window, cx| {
            this.palette = None;
            this.focus_before(window, cx);
            if let PaletteEvent::Run(id) = event {
                match commands::route(id) {
                    Some(Route::Command(command)) => this.run(command, window, cx),
                    Some(Route::Open(path)) => {
                        this.open_file(&path, window, cx);
                    }
                    Some(Route::Document(template)) => this.generate_document(&template, window, cx),
                    Some(Route::Export(with_errors)) => this.export(with_errors, cx),
                    Some(Route::SymbolStyle(style)) => this.set_symbol_style(style, cx),

                    Some(Route::Copper { kind, name }) => {
                        let call = Call {
                            args: args([(kind, name.as_str())]),
                            ..Call::by_hand(None)
                        };
                        this.run_call(CommandId::GoToCopper, &call, window, cx);
                    }
                    Some(Route::Insert(component)) => {
                        if let Some(part) = build::catalog_part(&component) {
                            this.open_form(FormKind::Part(part), window, cx);
                        }
                    }
                    None => {}
                }
            }
            cx.notify();
        });
        self.palette = Some((palette, subscription));
        cx.notify();
    }

    /// Makes a document from `template` for the context in force and opens it; one that is there already is opened as it is.
    fn generate_document(&mut self, template: &str, window: &mut Window, cx: &mut Context<Self>) {
        let args = args([("template", template)]);
        let asked = self
            .session
            .update(cx, |s, cx| s.perform(CommandId::GenerateDocumentation, &args, cx));
        let context = &self.session.read(cx).client().replica().contexts.context;
        let path = zap_protocol::document::path(template, context.as_deref());
        self.documenting = asked.map(|id| (id, path));
        // The button that asked must not keep the keyboard from the pages.
        self.focus_centre(window, cx);
    }

    fn set_symbol_style(&mut self, style: &str, cx: &mut Context<Self>) {
        let args = args([("style", style)]);
        self.session
            .update(cx, |s, cx| s.perform(CommandId::SymbolStyle, &args, cx));
    }
    /// Has the server make the fab folder of the design.
    fn export(&mut self, with_errors: bool, cx: &mut Context<Self>) {
        let args = args([("with_errors", if with_errors { "true" } else { "false" })]);
        self.exporting = self
            .session
            .update(cx, |s, cx| s.perform(CommandId::ExportFab, &args, cx));
    }
    /// What came of [`WorkspaceEvent::SaveFile`]: where the file is, or why it was not written.
    pub fn saved(&mut self, written: Result<String, String>, cx: &mut Context<Self>) {
        let toast = match written {
            Ok(place) => Toast::new(Severity::Success, t!("document-saved")).body(place),
            Err(why) => Toast::new(Severity::Error, t!("document-unsaved")).body(why),
        };
        self.toasts.update(cx, |t, cx| t.push(toast, cx));
    }

    /// The root file's text and the root component, for building operations.
    fn root(&self, cx: &App) -> (String, String) {
        let session = self.session.read(cx);
        let text = session
            .client()
            .replica()
            .text(session.root_file())
            .unwrap_or("")
            .to_owned();
        let component = session
            .info()
            .map(|i| i.root_component.clone())
            .unwrap_or_default();
        (text, component)
    }

    fn open_form(&mut self, kind: FormKind, window: &mut Window, cx: &mut Context<Self>) {
        let (text, _) = self.root(cx);
        self.before = window.focused(cx);
        let name = cx.new(|cx| {
            let label = match kind {
                FormKind::Part(_) | FormKind::Port { .. } => Text::of("form-name"),
                FormKind::Check => Text::of("add-check-condition"),
            };
            let mut input = TextInput::new(window, cx).label(label, cx);
            match kind {
                FormKind::Part(part) => input.set_text(build::free_name(&text, part.prefix), window, cx),
                FormKind::Port { .. } => {
                    input = input.placeholder(Text::of("add-port-name"), window, cx);
                }
                FormKind::Check => {
                    input = input.placeholder(Text::of("add-check-hint"), window, cx);
                }
            }
            input
        });
        let value = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder(Text::of("add-value-hint"), window, cx)
                .label(Text::of("add-value"), cx)
        });
        let focus = cx.focus_handle();
        name.read(cx).focus_handle(cx).focus(window, cx);
        let enter = [&name, &value]
            .into_iter()
            .map(|input| {
                let state = input.read(cx).input_state().clone();
                cx.subscribe_in(
                    &state,
                    window,
                    |this, _, event: &gpui_base::input::InputEvent, window, cx| {
                        if matches!(event, gpui_base::input::InputEvent::PressEnter { .. }) {
                            this.submit_form(window, cx);
                        }
                    },
                )
            })
            .collect();
        self.form = Some(Form {
            kind,
            name,
            value,
            focus,
            _enter: enter,
        });
        cx.notify();
    }

    fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.focus_before(window, cx);
        cx.notify();
    }

    /// Sends what the open form asks for.
    fn submit_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let name = form.name.read(cx).text(cx).to_string();
        let value = form.value.read(cx).text(cx).to_string();
        if name.trim().is_empty() {
            form.name
                .update(cx, |i, cx| i.set_error(Some(t!("required")), cx));
            return;
        }
        let (command, args) = match form.kind {
            FormKind::Part(part) => (
                CommandId::InsertPart,
                args([("component", part.import), ("name", &name), ("value", &value)]),
            ),
            FormKind::Port { net: false } => (CommandId::AddPort, args([("name", &name)])),
            FormKind::Port { net: true } => (CommandId::AddNet, args([("name", &name)])),
            FormKind::Check => (CommandId::AddCheck, args([("condition", &name)])),
        };
        self.session.update(cx, |s, cx| s.perform(command, &args, cx));
        self.close_form(window, cx);
    }

    fn form_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.form.as_ref()?;
        let (title, description) = match form.kind {
            FormKind::Part(part) => (
                t!("insert-named", name = part.component),
                t!("add-part-hint", name = part.component),
            ),
            FormKind::Port { net: false } => (t!("add-port"), t!("add-port-hint")),
            FormKind::Port { net: true } => (t!("add-net"), t!("add-net-hint")),
            FormKind::Check => (t!("add-check"), t!("add-check-about")),
        };
        let has_value = matches!(form.kind, FormKind::Part(part) if part.value.is_some());
        let cancel = cx.listener(|this, _: &ClickEvent, window, cx| this.close_form(window, cx));
        let ok = cx.listener(|this, _: &ClickEvent, window, cx| this.submit_form(window, cx));
        let on_close = cx.listener(|this, _: &(), window, cx| this.close_form(window, cx));
        let mut dialog = Dialog::new("design-form", title, &form.focus)
            .description(description)
            .body(form.name.clone());
        if has_value {
            dialog = dialog.body(form.value.clone());
        }
        Some(
            dialog
                .button(Button::new("form-cancel", t!("cancel")).on_click(cancel))
                .button(Button::new("form-ok", t!("add")).primary().on_click(ok))
                .on_close(move |window, cx| on_close(&(), window, cx))
                .into_any_element(),
        )
    }

    /// The next move of a running edit-to-screen measurement, or its report when done.
    fn bench_step(&mut self, cx: &mut Context<Self>) {
        let Some(bench) = self.bench.as_mut() else { return };
        if bench.left == 0 {
            let session = self.session.read(cx);
            let samples = session.samples();
            let taken = samples.len().saturating_sub(bench.total as usize);
            let last = samples.get(taken..).unwrap_or(&[]);
            if let Some((median, p95, max)) = crate::model::latency::summary(last) {
                let reply = {
                    let mut r: Vec<f64> = last.iter().map(|s| s.reply_ms).collect();
                    r.sort_by(f64::total_cmp);
                    r.get(r.len() / 2).copied().unwrap_or(0.0)
                };
                session.probe(&format!(
                    "{{\"bench\":{{\"instance\":{},\"moves\":{},\"median_ms\":{median:.2},\"p95_ms\":{p95:.2},\"max_ms\":{max:.2},\"reply_median_ms\":{reply:.2}}}}}",
                    crate::model::probe::json_string(&bench.instance),
                    last.len()
                ));
                // Untranslated: a line of a measurement, which tools/check_edit_to_screen.py reads.
                let line = format!(
                    "edit to screen over {} moves of {}: median {median:.1} ms, p95 {p95:.1} ms, max {max:.1} ms",
                    last.len(),
                    bench.instance
                );
                self.session.update(cx, |s, cx| s.push_log(Level::Info, line, cx));
            }
            self.bench = None;
            return;
        }
        bench.left -= 1;
        bench.step += 1;
        let step = bench.step;
        let instance = bench.instance.clone();
        let (_, root) = self.root(cx);
        let object = crate::model::inspector::placed(self.session.read(cx).client().replica(), &instance)
            .filter(|o| o.path == instance)
            .cloned();
        let Some(object) = object else {
            self.session.update(cx, |s, cx| {
                s.push_log(Level::Error, t!("log-bench", instance = instance), cx)
            });
            self.bench = None;
            return;
        };
        // Back and forth by 0.1 mm, so the design stays where it was.
        let dx = if step % 2 == 1 { 100_000 } else { -100_000 };
        let mut segments = vec![root];
        segments.extend(zap_protocol::op::ObjectPath::parse(&object.path).segments);
        let op = zap_protocol::op::Operation::SetPlacement {
            instance: zap_protocol::op::ObjectPath::new(segments),
            x_nm: object.at.x.0 + dx,
            y_nm: object.at.y.0,
            rot_udeg: object.rotation.0,
            side: if object.bottom {
                zap_protocol::op::Side::Bottom
            } else {
                zap_protocol::op::Side::Top
            },
            locked: object.locked,
        };
        self.session.update(cx, |s, cx| {
            s.apply(vec![op], cx);
        });
    }
    /// Types into the open palette (screenshots and scripted runs).
    pub fn palette_query(&mut self, files: bool, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(files, window, cx);
        if let Some((palette, _)) = &self.palette {
            palette.update(cx, |p, cx| p.set_query(query, window, cx));
        }
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let session = self.session.read(cx);
        let project = session
            .info()
            .map(|i| i.project.clone())
            .unwrap_or_else(|| "connecting…".to_owned());
        let writer = session.role() == Role::Writer;
        let active = self
            .area
            .read(cx)
            .active_pane()
            .read(cx)
            .active()
            .map(|t| t.id.clone());
        let board_3d = self.board.read(cx).mode() == Mode::Orbit;
        let command = |command: CommandId| {
            move |this: &mut Workspace, _: &ClickEvent, window: &mut Window, cx: &mut Context<Workspace>| {
                this.run(command, window, cx)
            }
        };
        let is = |id: &str| active.as_ref().is_some_and(|a| a.as_ref() == id);
        // The keys of a command, for its tooltip and for screen readers.
        let keys = |command: CommandId| command.keys().unwrap_or_default();
        Toolbar::new()
            .label(t!("tools"))
            .track_focus(&self.toolbar_focus)
            .group(
                ToolbarGroup::new()
                    .child(Icon::new(IconName::Zap).color(t.colors.accent_text))
                    .child(Label::new(project).id("project").size(LabelSize::Strong)),
            )
            .group(
                ToolbarGroup::new()
                    .label("view-tools", t!("tools-views"))
                    .child(
                        Button::new("tool-schematic", t!("schematic"))
                            .keys(keys(CommandId::ShowSchematic))
                            .ghost()
                            .selected(is(SCHEMATIC_TAB))
                            .on_click(cx.listener(command(CommandId::ShowSchematic))),
                    )
                    .child(
                        Button::new("tool-board", t!("board"))
                            .keys(keys(CommandId::ShowBoard))
                            .ghost()
                            .selected(is(BOARD_TAB) && !board_3d)
                            .on_click(cx.listener(command(CommandId::ShowBoard))),
                    )
                    .child(
                        Button::new("tool-3d", t!("board-3d"))
                            .name(t!("board-in-3d"))
                            .keys(keys(CommandId::Toggle3d))
                            .ghost()
                            .selected(is(BOARD_TAB) && board_3d)
                            .on_click(cx.listener(command(CommandId::Toggle3d))),
                    )
                    .child(
                        Button::new("tool-code", t!("code"))
                            .keys(keys(CommandId::ShowCode))
                            .ghost()
                            .icon(IconName::File)
                            .selected(
                                active.as_ref().is_some_and(|a| {
                                    from_tab_id(a).is_some_and(|(_, r)| r == Renderer::Code)
                                }),
                            )
                            .on_click(cx.listener(command(CommandId::ShowCode))),
                    ),
            )
            .group(
                ToolbarGroup::new()
                    .label("design-tools", t!("tools-design"))
                    .child(
                        IconButton::new("tool-undo", IconName::Undo, t!("undo"))
                            .keys(keys(CommandId::Undo))
                            .disabled(!writer)
                            .on_click(cx.listener(command(CommandId::Undo))),
                    )
                    .child(
                        IconButton::new("tool-redo", IconName::Redo, t!("redo"))
                            .keys(keys(CommandId::Redo))
                            .disabled(!writer)
                            .on_click(cx.listener(command(CommandId::Redo))),
                    )
                    .child(
                        Button::new("tool-check", t!("tool-check"))
                            .keys(keys(CommandId::Check))
                            .icon(IconName::Play)
                            .on_click(cx.listener(command(CommandId::Check))),
                    )
                    .child(
                        IconButton::new(
                            "tool-document",
                            IconName::FileText,
                            commands::short_title(CommandId::GenerateDocumentation),
                        )
                        .disabled(!writer)
                        .on_click(cx.listener(command(CommandId::GenerateDocumentation))),
                    )
                    .child(
                        IconButton::new(
                            "tool-order",
                            IconName::Settings,
                            commands::short_title(CommandId::SetOrder),
                        )
                        .disabled(!writer)
                        .on_click(cx.listener(command(CommandId::SetOrder))),
                    )
                    .child(
                        IconButton::new(
                            "tool-solve",
                            IconName::Lock,
                            commands::short_title(CommandId::Solve),
                        )
                        .disabled(!writer)
                        .on_click(cx.listener(command(CommandId::Solve))),
                    )
                    .child(
                        IconButton::new(
                            "tool-export",
                            IconName::Download,
                            commands::short_title(CommandId::ExportFab),
                        )
                        .disabled(!writer)
                        .on_click(cx.listener(command(CommandId::ExportFab))),
                    ),
            )
            .end(
                IconButton::new("tool-theme", IconName::Moon, t!("tool-theme"))
                    .keys(keys(CommandId::ToggleTheme))
                    .on_click(cx.listener(command(CommandId::ToggleTheme))),
            )
            .end(
                // The tags are in Latin letters: the browser has the Chinese font only once it is chosen.
                Button::new("tool-language", language().tag().to_uppercase())
                    .ghost()
                    .name(t!("tool-language"))
                    .tooltip(t!("tool-language"))
                    .on_click(cx.listener(command(CommandId::SwitchLanguage))),
            )
            .end(
                IconButton::new("tool-palette", IconName::Command, t!("palette"))
                    .keys(keys(CommandId::OpenPalette))
                    .on_click(cx.listener(command(CommandId::OpenPalette))),
            )
            .into_any_element()
    }

    fn status_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        self.refresh_selectors(cx);
        let this = cx.entity().downgrade();
        let session = self.session.read(cx);
        let s = status(session.client().replica(), session.info());
        let connection = match session.connection() {
            Connection::Connecting => {
                StatusItem::new("status-connection", t!("status-connecting")).icon(IconName::LoaderCircle)
            }
            Connection::Joined => {
                StatusItem::new("status-connection", t!("status-revision", revision = s.revision))
                    .icon(IconName::CircleCheck)
            }
            Connection::Closed(_) => {
                StatusItem::new("status-connection", t!("status-disconnected")).icon(IconName::CircleAlert)
            }
        };
        let strip = |side, cx: &App| {
            let this = this.clone();
            self.dock.read(cx).strip(
                side,
                move |id, window, cx| {
                    let _ = this.update(cx, |w, cx| w.show_dock_panel(id, true, window, cx));
                },
                cx,
            )
        };
        let counts = div()
            .id("status-findings")
            .role(gpui::Role::Button)
            .aria_label(t!(
                "status-findings",
                errors = severity_count(Severity::Error, s.counts.errors),
                warnings = severity_count(Severity::Warning, s.counts.warnings)
            ))
            .tab_index(0)
            .focus_ring(&t)
            .flex()
            .gap(px16(t.spacing.md))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.show_dock_panel(PanelId::Findings.id(), true, window, cx)
            }))
            .child(StatusItem::severity(
                "status-errors",
                Severity::Error,
                s.counts.errors,
                cx,
            ))
            .child(StatusItem::severity(
                "status-warnings",
                Severity::Warning,
                s.counts.warnings,
                cx,
            ));
        let mut bar = StatusBar::new()
            .track_focus(&self.status_focus)
            .start(strip(DockSide::Left, cx))
            .start(connection)
            .start(counts);
        if s.checking {
            bar = bar.start(
                StatusItem::new("status-checking", t!("status-checking")).icon(IconName::LoaderCircle),
            );
        }
        if !self.context_names.is_empty() {
            bar = bar.start(
                div()
                    .id("context-picker")
                    .w(gpui::px(130.))
                    .child(self.context_select.clone()),
            );
        }
        if !self.places.is_empty() {
            bar = bar.start(
                div()
                    .id("instance-picker")
                    .w(gpui::px(170.))
                    .child(self.place_select.clone()),
            );
        }
        // Code shows no designators.
        if !self.numbers.is_empty() && self.active_canvas(cx).is_some() {
            bar = bar.start(
                div()
                    .id("designator-picker")
                    .w(gpui::px(200.))
                    .child(self.numbers_select.clone()),
            );
        }
        if let Some(git) = &s.git {
            let text = match git.changed {
                0 => git.branch.clone().into(),
                n => t!("status-branch", branch = git.branch, count = n),
            };
            bar = bar.start(StatusItem::new("status-branch", text).icon(IconName::GitBranch));
        }
        if let Some(count) = s.git.as_ref().and_then(|g| g.conflicts) {
            let label = conflicts_label(count);
            let open = div()
                .id("status-conflicts")
                .role(gpui::Role::Button)
                .aria_label(t!("status-conflicts-show", conflicts = label))
                .tab_index(0)
                .focus_ring(&t)
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.run(CommandId::MergeConflicts, window, cx)
                }))
                .child(StatusItem::new("status-conflicts-count", label).icon(IconName::TriangleAlert));
            bar = bar.start(open);
        }
        if self.untrusted > 0 {
            let label = waiting_label(self.untrusted);
            let open = div()
                .id("status-modules")
                .role(gpui::Role::Button)
                .aria_label(t!("modules-waiting-show", modules = label))
                .tab_index(0)
                .focus_ring(&t)
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.run(CommandId::WasmModules, window, cx)
                }))
                .child(StatusItem::new("status-modules-count", label).icon(IconName::TriangleAlert));
            bar = bar.start(open);
        }
        if s.proposals > 0 {
            let item = StatusItem::new(
                "status-proposals-count",
                t!("status-proposals", count = s.proposals),
            )
            .icon(IconName::Info);
            bar = bar.start(
                div()
                    .id("status-proposals")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.show_dock_panel(PanelId::Session.id(), true, window, cx)
                    }))
                    .child(item),
            );
        }
        if let Some(selected) = session.selected() {
            let text = match selected {
                Selected::Instance(p) | Selected::Net(p) | Selected::File(p) => p.clone().into(),
                Selected::Track(name) => t!("status-track", name = name),
            };
            bar = bar.start(StatusItem::new("status-selection", text).icon(IconName::Search));
        }
        if let Some(board) = session
            .client()
            .replica()
            .scenes
            .get(&zap_protocol::ViewKey::Board)
        {
            let open = zap_client::layout::unrouted(board);
            bar = bar.start(
                StatusItem::new("status-unrouted", t!("status-unrouted", count = open)).icon(IconName::Cable),
            );
            let layout = &session.client().layout;
            if let Some(info) = &layout.info {
                let conflicts = info.statements.iter().filter(|s| s.conflict).count();
                if conflicts > 0 {
                    bar = bar.start(
                        StatusItem::new("status-layout", t!("status-layout-conflicts", count = conflicts))
                            .icon(IconName::CircleAlert),
                    );
                }
            }
            let tool = session.client().view.tool;
            if tool == Tool::Zone || zap_client::layout::routing::route_tool(tool).is_some() {
                bar = bar.start(StatusItem::new(
                    "status-layer",
                    t!("status-layer", layer = crate::model::copper_side(layout.layer)),
                ));
            }
        }
        if let Some(endpoint) = session.endpoint() {
            bar = bar.end(StatusItem::new("status-endpoint", endpoint.text()).icon(IconName::Cable));
        }
        let participants = div().flex().items_center().gap(px16(t.spacing.md)).children(
            s.participants.iter().enumerate().map(|(i, p)| {
                let swatch = ColorSwatch::new(crate::theme::Rgba {
                    r: p.color.r,
                    g: p.color.g,
                    b: p.color.b,
                    a: 255,
                });
                div()
                    .id(("participant", i))
                    .role(gpui::Role::Label)
                    .aria_value(participant_label(p))
                    .when_some(place_label(p), |d, place| d.tooltip(Tooltip::text(place)))
                    .child(swatch.size(10).label(participant_label(p)))
            }),
        );
        bar.end(participants)
            .end(strip(DockSide::Right, cx))
            .into_any_element()
    }
}

impl gpui::EventEmitter<WorkspaceEvent> for Workspace {}
impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let toolbar = self.toolbar(cx);
        let status = self.status_bar(cx);
        let form = self.form_dialog(cx);
        let closed = matches!(self.session.read(cx).connection(), Connection::Closed(_));
        let _ = window;
        div()
            .id("workspace")
            .role(gpui::Role::Group)
            .aria_label(t!("workspace"))
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, run: &RunCommand, w, cx| this.run(run.0, w, cx)))
            .on_drop(cx.listener(|_, paths: &gpui::ExternalPaths, _, cx| {
                cx.emit(WorkspaceEvent::Dropped(paths.paths().to_vec()));
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.background))
            .map(|d| crate::kit::app_font(d, &t))
            .text_color(color(t.colors.text))
            .child(toolbar)
            .when(closed, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px16(t.spacing.sm))
                        .px(px16(t.spacing.md))
                        .py(px16(t.spacing.xs))
                        .bg(color(t.colors.status.error.bg))
                        .child(SeverityBadge::new(Severity::Error).label(t!("disconnected")))
                        // The page comes back by itself then (`zap-web`): a hosted session was paused.
                        .child(Label::new(if cfg!(target_family = "wasm") {
                            t!("disconnected-hint-return")
                        } else {
                            t!("disconnected-hint")
                        })),
                )
            })
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .child(status)
            .child(self.toasts.clone())
            .when_some(self.palette.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(form, |d, f| d.child(f))
            .when_some(self.insert.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(self.similar.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(self.ordering.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(self.fitting.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(self.import.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(self.prompt.as_ref(), |d, (p, _)| d.child(p.clone()))
    }
}

/// What a prompt asks for; the renames, net names and labels with the schematic sheet they were asked on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    Rename(ViewKey, String),
    NameNet(ViewKey, String),
    /// Whether to join a net with the one that has the name typed on its label, and that net's name in the design.
    JoinNets(ViewKey, String, String, String),
    Label(ViewKey, String),
    ZoneNet(Option<String>),
    Outline,
    /// The value of a setting of the routing tools.
    Value(CommandId),
}
