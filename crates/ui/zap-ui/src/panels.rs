//! The dock panels ([`crate::model::workbench::PanelId`]) and the findings table of the centre. Each rebuilds
//! from the session's replica when a [`SessionEvent`] says what it shows changed, and reports what the user
//! picks as a [`PanelEvent`]. The dock draws their titles.

use std::collections::{BTreeMap, BTreeSet};
mod compare;
mod conflicts;
mod current;
mod layers;
mod library;
mod modules;
mod quote;
mod ready;
mod rows;
mod search;
mod session;
mod testing;
mod waves;

use crate::kit::{
    Button, ButtonSize, Cell, Column, ContextMenu, EmptyState, IconButton, IconName, Label, LabelSize,
    MenuItem, Property, PropertyGrid, PropertyGroup, QuantityField, QuantityFieldEvent, QuantitySpec,
    ScrollArea, SeverityBadge, TableEvent, TableModel, TableView, TreeEvent, TreeModel, TreeView, color,
    px16, theme,
};
use crate::theme::Severity;
pub use compare::{CompareEvent, CompareView};
pub use conflicts::ConflictsView;
pub use current::CurrentPanel;
use gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, prelude::FluentBuilder as _,
};
pub use layers::LayersPanel;
pub use library::LibraryPanel;
pub use modules::ModulesView;
pub use quote::QuotePanel;
pub use ready::ReadyPanel;
pub(crate) use rows::bind_keys;
pub use search::SearchPanel;
pub use session::SessionPanel;
pub(crate) use session::participant_label;
pub use testing::TestsPanel;
pub use waves::WaveView;
use zap_base::num::{Angle, Nm};
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::query::Inspection;
use zap_protocol::ready::ReadyFix;
use zap_protocol::{Answer, CommandId, Query, QueryResult, RequestId, Revision, TextRange};

use crate::i18n::{Language, Text, language};
use crate::importing;
use crate::model::findings::{FindingRow, TextFix, rows};
use crate::model::inspector::{
    Edit, Inspector, Line, PlaceField, Row, Section, Value, add_inspection, derivation, inspect,
};
use crate::model::{Selected, tree, vcs};
use crate::session::{Session, SessionEvent};
use rows::{Fixable, RowCursor, RowPanel, with_rows};

/// What a panel asks the workspace to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelEvent {
    /// Open a file in a code view.
    Open(String),
    /// Open a file at a zero-based line and column.
    Reveal { file: String, line: u32, column: u32 },
    /// Import this file of the project: a drawing, or changes from mechanical design.
    Import(String),
    /// Insert this component into the shown sheet.
    Insert(Box<zap_protocol::op::CatalogEntry>),
    /// Run this command with these arguments, as its button would: what a finding offers against itself.
    Run(CommandId, zap_protocol::registry::Args),
    /// Write the change that a finding brings along.
    Write(Vec<zap_protocol::FileChange>),
    /// Show the curves of the chosen test run larger.
    Waves,
    /// Take this part into the hand, to be put down on the shown sheet.
    Place(zap_client::edit::PlaceDraft),
}

/// The project's files.
pub struct FilesPanel {
    session: Entity<Session>,
    tree: Entity<TreeView>,
    /// The tree with what can be done with a file.
    menu: Entity<ContextMenu>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for FilesPanel {}

impl gpui::Focusable for FilesPanel {
    fn focus_handle(&self, cx: &gpui::App) -> gpui::FocusHandle {
        self.tree.read(cx).focus_handle(cx)
    }
}

impl gpui::Focusable for DesignPanel {
    fn focus_handle(&self, cx: &gpui::App) -> gpui::FocusHandle {
        self.tree.read(cx).focus_handle(cx)
    }
}

impl FilesPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> FilesPanel {
        let tree = cx.new(|cx| TreeView::new(TreeModel::new(Vec::new()), cx).label(Text::of("files-tree")));
        let picked = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| {
            // Moving over the files by keyboard only selects: each would open a tab otherwise.
            let (id, open) = match event {
                TreeEvent::Selected(id) => (id, false),
                TreeEvent::Clicked(id) | TreeEvent::Activated(id) => (id, true),
            };
            if let Some(Selected::File(path)) = Selected::from_row_id(id) {
                this.session
                    .update(cx, |s, cx| s.select(Some(Selected::File(path.clone())), cx));
                // A deleted file is only listed: there is nothing to show.
                let replica = this.session.read(cx).client().replica();
                let there = replica.files.contains_key(&path) || replica.documents.contains_key(&path);
                if open && there {
                    cx.emit(PanelEvent::Open(path));
                }
            }
        });
        let events = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Synced
            | SessionEvent::Changed { .. }
            | SessionEvent::Documents
            | SessionEvent::Language
            | SessionEvent::Vcs => this.refresh(cx),
            _ => {}
        });
        let (rows, panel) = (tree.clone(), cx.entity().downgrade());
        let menu = cx.new(|_| {
            ContextMenu::new(tree.clone().into(), move |_, cx| {
                let selected = rows.read(cx).selected().and_then(|id| Selected::from_row_id(id));
                match selected {
                    Some(Selected::File(path)) => file_menu(&path, &panel),
                    _ => Vec::new(),
                }
            })
        });
        let mut panel = FilesPanel {
            session,
            tree,
            menu,
            _subscriptions: vec![picked, events],
        };
        panel.refresh(cx);
        panel
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let replica = session.client().replica();
        let own = |path: &&String| !replica.dependencies.contains_key(*path);
        let mut roots = tree::file_tree(
            replica
                .files
                .keys()
                .chain(replica.documents.keys())
                .filter(own)
                .map(String::as_str)
                .chain(vcs::deleted(replica.vcs.as_ref())),
            &vcs::states(replica.vcs.as_ref()),
        );
        let dependencies = tree::dependency_tree(&replica.dependencies);
        self.tree.update(cx, |t, cx| {
            // The files of others stay folded until somebody asks for them.
            if t.model().roots().is_empty() {
                t.set_roots(roots.clone(), cx);
                t.expand_all(cx);
            }
            roots.extend(dependencies);
            t.set_roots(roots, cx);
        });
    }
}

impl Render for FilesPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.menu.clone())
    }
}

/// What the menu of a file offers.
fn file_menu(path: &str, panel: &gpui::WeakEntity<FilesPanel>) -> Vec<MenuItem> {
    let item = |label: SharedString, event: PanelEvent| {
        let panel = panel.clone();
        MenuItem::action(label, move |_, cx| {
            let _ = panel.update(cx, |_, cx| cx.emit(event.clone()));
        })
    };
    let mut items = vec![item(t!("file-menu-open"), PanelEvent::Open(path.to_owned()))];
    let import = match path {
        p if importing::is_drawing(p) => Some(t!("file-menu-import-drawing")),
        p if importing::is_board(p) => Some(t!("file-menu-import-board")),
        _ => None,
    };
    items.extend(import.map(|label| item(label, PanelEvent::Import(path.to_owned()))));
    items
}

/// The design: instances by hierarchy, and nets. Kept in step with the session's selection.
pub struct DesignPanel {
    session: Entity<Session>,
    tree: Entity<TreeView>,
    _subscriptions: Vec<Subscription>,
}

impl DesignPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> DesignPanel {
        let tree = cx.new(|cx| TreeView::new(TreeModel::new(Vec::new()), cx).label(Text::of("outline-tree")));
        let picked = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| {
            let TreeEvent::Selected(id) = event else { return };
            if let Some(selected) = Selected::from_row_id(id) {
                this.session.update(cx, |s, cx| s.select(Some(selected), cx));
            }
        });
        let events = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Synced | SessionEvent::Language | SessionEvent::Changed { scenes: true, .. } => {
                this.refresh(cx)
            }
            SessionEvent::Selection => this.reveal(cx),
            _ => {}
        });
        let mut panel = DesignPanel {
            session,
            tree,
            _subscriptions: vec![picked, events],
        };
        panel.refresh(cx);
        panel
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let roots = tree::design_tree(self.session.read(cx).client().replica());
        self.tree.update(cx, |t, cx| {
            let first = t.model().roots().iter().all(|r| r.children.is_empty());
            t.set_roots(roots, cx);
            if first {
                t.expand_all(cx);
            }
        });
        self.reveal(cx);
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.session.read(cx).selected().cloned() else {
            return;
        };
        if matches!(selected, Selected::File(_)) {
            return;
        }
        let id = selected.row_id();
        self.tree.update(cx, |t, cx| {
            if t.selected().map(|s| s.as_ref()) != Some(id.as_str()) {
                t.select(&id, cx);
            }
        });
    }
}

impl Render for DesignPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.tree.clone())
    }
}

/// An editable quantity of the inspector, with what its committed value changes.
struct Field {
    /// The id of its row.
    row: String,
    field: Entity<QuantityField>,
    edit: Edit,
    /// The canonical text it started with; committing the same value changes nothing.
    initial: SharedString,
    _subscription: Subscription,
}

/// The inspector: the selection as a tree of objects and values, quantities as quantity fields.
pub struct InspectorPanel {
    session: Entity<Session>,
    focus: gpui::FocusHandle,
    model: Option<Inspector>,
    fields: Vec<Field>,
    /// The open rows by id, which other parts share: `ports/a` stays open from one resistor to the next.
    open: BTreeSet<String>,
    /// What the design says of the selection (`Query::Inspect`), by the path it was asked for.
    design: Option<(String, Inspection)>,
    /// The derivation asked for (`Query::Explain`) as rows, with the field's path; shown until the selection moves
    /// elsewhere.
    why: Option<(String, Vec<Row>)>,
    /// The outstanding or answered query: its id, the path, the revision and the language.
    asked: Option<(RequestId, String, Revision, Language)>,
    explaining: Option<RequestId>,
    cursor: RowCursor,
    _subscriptions: Vec<Subscription>,
}

impl InspectorPanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> InspectorPanel {
        let events = cx.subscribe_in(
            &session,
            window,
            |this, _, event: &SessionEvent, window, cx| match event {
                SessionEvent::Language => {
                    // Its rows are in the language it was asked in.
                    this.why = None;
                    this.refresh(window, cx)
                }
                // Another build, or other designators, at the same revision.
                SessionEvent::Contexts => {
                    this.asked = None;
                    this.refresh(window, cx)
                }
                SessionEvent::Synced
                | SessionEvent::Changed { .. }
                | SessionEvent::Selection
                | SessionEvent::Headlines
                | SessionEvent::TechnicalNames => this.refresh(window, cx),
                SessionEvent::Answered { id, answer } => this.answered(*id, answer, window, cx),
                _ => {}
            },
        );
        let mut panel = InspectorPanel {
            session,
            focus: cx.focus_handle().tab_stop(true),
            model: None,
            fields: Vec::new(),
            open: BTreeSet::new(),
            design: None,
            why: None,
            asked: None,
            explaining: None,
            cursor: RowCursor::default(),
            _subscriptions: vec![events],
        };
        panel.refresh(window, cx);
        panel
    }

    /// Asks what the design says of the selected instance or net when it, the revision or the language changed, and
    /// forgets an answer and a derivation that belong to something else.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let revision = session.client().replica().revision;
        let Some(Selected::Instance(path) | Selected::Net(path)) = session.selected().cloned() else {
            self.design = None;
            self.why = None;
            self.asked = None;
            return;
        };
        if self.design.as_ref().is_some_and(|(p, _)| *p != path) {
            self.design = None;
        }
        if self
            .why
            .as_ref()
            .is_some_and(|(p, _)| !crate::model::within(p, &path))
        {
            self.why = None;
        }
        let now = language();
        let fresh = self
            .asked
            .as_ref()
            .is_some_and(|(_, p, r, l)| *p == path && *r == revision && *l == now);
        if fresh {
            return;
        }
        let query = Query::Inspect {
            path: path.clone(),
            language: Some(now.tag().to_owned()),
        };
        let id = self.session.update(cx, |s, cx| s.query(query, cx));
        self.asked = id.map(|id| (id, path, revision, now));
    }

    fn answered(&mut self, id: RequestId, answer: &Answer, window: &mut Window, cx: &mut Context<Self>) {
        match &answer.result {
            QueryResult::Inspect(of) if self.asked.as_ref().is_some_and(|(a, ..)| *a == id) => {
                if let Some((_, path, ..)) = &self.asked {
                    self.design = Some((path.clone(), (**of).clone()));
                }
                self.refresh(window, cx);
            }
            QueryResult::Explain(explanation) if self.explaining == Some(id) => {
                self.explaining = None;
                self.why = Some((explanation.path.clone(), derivation(explanation)));
                cx.notify();
            }
            _ => {}
        }
    }

    /// The rows as drawn, by section.
    fn lines(&self) -> Vec<(Section, Vec<Line<'_>>)> {
        let why = self
            .why
            .as_ref()
            .map(|(path, rows)| (path.as_str(), rows.as_slice()));
        self.model
            .as_ref()
            .map_or_else(Vec::new, |m| m.lines(&self.open, why))
    }

    fn line(&self, row: usize) -> Option<Line<'_>> {
        self.lines().into_iter().flat_map(|(_, lines)| lines).nth(row)
    }

    /// Asks how the field `path` got its value; the derivation shows under it. A second time hides it again.
    fn explain(&mut self, path: String, cx: &mut Context<Self>) {
        if self.why.as_ref().is_some_and(|(p, _)| *p == path) {
            self.why = None;
            cx.notify();
            return;
        }
        self.explaining = self
            .session
            .update(cx, |s, cx| s.query(Query::Explain { path }, cx));
    }

    /// Opens or closes the row `id`.
    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        cx.notify();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(cx);
        let session = self.session.read(cx);
        let model = session.selected().map(|selected| {
            let client = session.client();
            let mut model = inspect(
                client.replica(),
                session.root_file(),
                selected,
                client.layout.info.as_ref(),
                session.headlines(),
            );
            if let Some((_, design)) = &self.design {
                add_inspection(&mut model, design, session.technical_names());
            }
            model
        });
        if model == self.model {
            return;
        }
        let title = |m: &Option<Inspector>| m.as_ref().map(|m| m.title.clone());
        if title(&model) != title(&self.model) {
            self.cursor = RowCursor::default();
        }
        // The fields are made anew: the one with the keyboard hands it on, or typing would go nowhere.
        let editing = self
            .fields
            .iter()
            .find(|f| f.field.read(cx).focus_handle(cx).contains_focused(window, cx))
            .map(|f| f.row.clone());
        self.fields.clear();
        // Editable values are on the first level.
        for row in model.iter().flat_map(|m| &m.groups).flat_map(|g| &g.rows) {
            let Value::Quantity {
                text,
                dim,
                unit,
                edit,
                ..
            } = &row.value
            else {
                continue;
            };
            let spec = match dim {
                Some(dim) => QuantitySpec::of(*dim, unit),
                None => QuantitySpec::any(),
            };
            let of = model.as_ref().map(|m| m.title.as_str()).unwrap_or_default();
            let label = t!("value-of", name = row.said(), of = of);
            let field = cx.new(|cx| QuantityField::new(spec, text, window, cx).label(label, cx));
            let initial = field.read(cx).text(cx);
            let edit = edit.clone();
            let subscription = cx.subscribe(&field, {
                let edit = edit.clone();
                move |this, field, event: &QuantityFieldEvent, cx| {
                    let QuantityFieldEvent::Committed(parsed) = event;
                    let text = field.read(cx).text(cx);
                    this.commit(&edit, &text, parsed, cx);
                }
            });
            self.fields.push(Field {
                row: row.id.clone(),
                field,
                edit,
                initial,
                _subscription: subscription,
            });
        }
        self.model = model;
        if let Some(row) = editing {
            match self.fields.iter().find(|f| f.row == row) {
                Some(field) => field.field.read(cx).focus_handle(cx).focus(window, cx),
                None => self.focus.focus(window, cx),
            }
        }
        cx.notify();
    }

    fn commit(
        &mut self,
        edit: &Edit,
        text: &SharedString,
        parsed: &crate::kit::ParsedQuantity,
        cx: &mut Context<Self>,
    ) {
        if self.fields.iter().any(|f| f.edit == *edit && f.initial == *text) {
            return;
        }
        match edit {
            Edit::None => {}
            Edit::Statement { statement } => {
                let middle = parsed.quantity.si.middle();
                let Some((Nm(nm), _)) = middle.and_then(|m| Nm::round_metres(&m)) else {
                    return;
                };
                let statement = statement.clone();
                self.session.update(cx, |s, cx| {
                    s.edit(cx, |c| c.set_statement_length(&statement, nm));
                });
            }
            Edit::Source { file, start, end } => {
                let range = TextRange {
                    start: *start,
                    end: *end,
                    insert: text.to_string(),
                };
                let file = file.clone();
                self.session.update(cx, |s, cx| {
                    s.edit_text(&file, range, cx);
                });
            }
            Edit::Argument { instance, param } => {
                // In the component that declares the instance: a block's for an instance on a block's sheet.
                self.session.update(cx, |s, cx| {
                    s.edit(cx, |c| c.set_argument(instance, param, text));
                });
            }
            Edit::Place { object, field } => {
                let Some(value) = parsed.quantity.si.middle() else {
                    return;
                };
                let length = Nm::round_metres(&value).map(|(Nm(nm), _)| nm);
                let angle = Angle::round_degrees(&value).map(|(Angle(micro), _)| micro);
                let session = self.session.read(cx);
                let root = session
                    .info()
                    .map(|i| i.root_component.clone())
                    .unwrap_or_default();
                let (mut x, mut y, mut rot) = (object.at.x.0, object.at.y.0, object.rotation.0);
                match field {
                    PlaceField::X => x = length.unwrap_or(x),
                    PlaceField::Y => y = length.unwrap_or(y),
                    PlaceField::Rotation => rot = angle.unwrap_or(rot),
                }
                let mut segments = vec![root];
                segments.extend(ObjectPath::parse(&object.path).segments);
                let op = Operation::SetPlacement {
                    instance: ObjectPath::new(segments),
                    x_nm: x,
                    y_nm: y,
                    rot_udeg: rot,
                    side: if object.bottom { Side::Bottom } else { Side::Top },
                    locked: object.locked,
                };
                self.session.update(cx, |s, cx| {
                    s.apply(vec![op], cx);
                });
            }
        }
    }
}

impl RowPanel for InspectorPanel {
    fn cursor(&mut self) -> &mut RowCursor {
        &mut self.cursor
    }

    fn count(&self, _: &gpui::App) -> usize {
        self.lines().iter().map(|(_, lines)| lines.len()).sum()
    }

    /// Edits a quantity, shows how an evaluated value came to be or hides that again, opens or closes an object.
    fn act(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.line(row) else { return };
        let (id, is_object) = (line.row.id.clone(), line.open.is_some());
        let path = line.row.value.field().map(str::to_owned);
        if let Some(field) = self.fields.iter().find(|f| f.row == id) {
            field.field.read(cx).focus_handle(cx).focus(window, cx);
        } else if let Some(path) = path {
            self.explain(path, cx);
        } else if is_object {
            self.toggle(&id, cx);
        }
    }

    fn open(&mut self, row: usize, open: bool, _: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.line(row) else { return };
        let (id, depth, is_open) = (line.row.id.clone(), line.depth, line.open);
        match (open, is_open) {
            (true, Some(false)) | (false, Some(true)) => self.toggle(&id, cx),
            (true, Some(true)) => {
                self.cursor.reveal(row + 1);
                cx.notify();
            }
            // Left on a row inside: to the object it is part of.
            (false, _) if depth > 0 => {
                let above = {
                    let lines: Vec<Line<'_>> = self.lines().into_iter().flat_map(|(_, l)| l).collect();
                    lines.iter().take(row).rposition(|l| l.depth < depth)
                };
                if let Some(above) = above {
                    self.cursor.reveal(above);
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    /// Escape puts back what was typed and not committed.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self
            .fields
            .iter()
            .find(|f| f.field.read(cx).focus_handle(cx).contains_focused(window, cx));
        if let Some(field) = editing {
            let initial = field.initial.clone();
            field.field.update(cx, |f, cx| f.set_text(&initial, window, cx));
        }
    }
}

impl InspectorPanel {
    /// A value with the button that shows how it came to be.
    fn explained(&self, value: AnyElement, path: &str, cx: &mut Context<Self>) -> gpui::Div {
        let t = theme(cx);
        let shown = self.why.as_ref().is_some_and(|(p, _)| p == path);
        let tip = if shown { t!("why-hide") } else { t!("why-show") };
        let of = path.to_owned();
        let button = IconButton::new(
            gpui::ElementId::Name(format!("why-{path}").into()),
            IconName::Info,
            tip,
        )
        .name(t!("why-named", path = path))
        // Enter on the row does the same.
        .skip_tab()
        .selected(shown)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.explain(of.clone(), cx)));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px16(t.spacing.xs))
            .child(div().flex_1().min_w_0().child(value))
            .child(button)
    }

    fn property(&self, line: &Line<'_>, cx: &mut Context<Self>) -> Property {
        let row = line.row;
        let label = row.label.clone().unwrap_or_default();
        let property = match &row.value {
            Value::Nothing => Property::object(label),
            Value::Text(text) => Property::text(label, text.clone()),
            Value::Field { text, path, empty } => {
                let value = Label::new(text.clone()).truncate();
                let (value, said, hint) = if *empty {
                    (
                        value.color(theme(cx).colors.status.error.fg),
                        t!("value-contradictory", value = text),
                        t!("value-empty"),
                    )
                } else {
                    (value, text.clone().into(), t!("value-help"))
                };
                Property::new(label, self.explained(value.into_any_element(), path, cx))
                    .said(said)
                    .hint(hint)
            }
            Value::Quantity { edit, text, path, .. } => match self.fields.iter().find(|f| f.row == row.id) {
                Some(field) => {
                    let editor = field.field.clone().into_any_element();
                    let editor = match path {
                        Some(path) => self.explained(editor, path, cx),
                        None => div().child(editor),
                    };
                    let hint = match edit {
                        Edit::None => t!("edit-locked"),
                        Edit::Place { .. } => t!("edit-place"),
                        Edit::Source { .. } => t!("edit-source"),
                        Edit::Argument { .. } => t!("edit-argument"),
                        Edit::Statement { .. } => t!("edit-statement"),
                    };
                    Property::new(label, editor).said(text.clone()).hint(hint)
                }
                None => Property::text(label, String::new()),
            },
        };
        let property = property
            .id(row.id.clone())
            .technical(row.name.clone().map(SharedString::from))
            .level(line.depth, line.open);
        match line.open {
            Some(_) => {
                let id = row.id.clone();
                property.on_toggle(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle(&id, cx)))
            }
            None => property,
        }
    }
}

impl Render for InspectorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let count = self.count(cx);
        let (row, moved) = self.cursor.shown(count);
        let row = row.filter(|_| self.focus.is_focused(window));
        let technical = self.session.read(cx).technical_names();
        let content =
            match &self.model {
                None => EmptyState::new(IconName::Search, t!("inspector-none"))
                    .hint(t!("inspector-none-hint"))
                    .into_any_element(),
                Some(model) => {
                    let mut grid = PropertyGrid::new().tree().name_width(150.0).cursor(row);
                    if moved {
                        grid = grid.reveal(&self.cursor.scroll);
                    }
                    for (section, lines) in self.lines() {
                        let mut group = PropertyGroup::new(section.title());
                        for line in &lines {
                            group = group.property(self.property(line, cx));
                        }
                        grid = grid.group(group);
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap(px16(t.spacing.sm))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px16(t.spacing.sm))
                                .px(px16(t.spacing.md))
                                .pt(px16(t.spacing.sm))
                                .child(Label::new(model.kind.title()).size(LabelSize::Small).muted())
                                .child(div().flex_1().min_w_0().child(
                                    Label::new(model.title.clone()).size(LabelSize::Strong).truncate(),
                                ))
                                .child(
                                    Button::new("inspector-technical", "a.b")
                                        .ghost()
                                        .size(ButtonSize::Small)
                                        .name(t!("inspector-technical"))
                                        .tooltip(t!("inspector-technical"))
                                        .selected(technical)
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.session
                                                .update(cx, |s, cx| s.set_technical_names(!technical, cx));
                                        })),
                                ),
                        )
                        .child(grid)
                        .into_any_element()
                }
            };
        let name = match &self.model {
            Some(model) => t!("inspector-named", kind = model.kind.title(), name = model.title),
            None => t!("panel-inspector"),
        };
        let panel = div()
            .id("inspector")
            .role(gpui::Role::Tree)
            .aria_label(name)
            .aria_description(t!("inspector-help"));
        with_rows(self, panel, window, cx)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    ScrollArea::new("inspector-scroll")
                        .track_scroll(&self.cursor.scroll)
                        .child(content),
                ),
            )
    }
}

/// The findings as a list with severity badges.
pub struct FindingsPanel {
    session: Entity<Session>,
    focus: gpui::FocusHandle,
    rows: Vec<FindingRow>,
    cursor: RowCursor,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for FindingsPanel {}

impl gpui::Focusable for FindingsPanel {
    fn focus_handle(&self, _: &gpui::App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl gpui::Focusable for InspectorPanel {
    fn focus_handle(&self, _: &gpui::App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl FindingsPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> FindingsPanel {
        let events = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Synced
            | SessionEvent::Language
            | SessionEvent::Headlines
            | SessionEvent::Changed { findings: true, .. } => this.refresh(cx),
            _ => {}
        });
        let mut panel = FindingsPanel {
            session,
            focus: cx.focus_handle().tab_stop(true),
            rows: Vec::new(),
            cursor: RowCursor::default(),
            _subscriptions: vec![events],
        };
        panel.refresh(cx);
        panel
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        self.rows = rows(&session.client().replica().findings, session.headlines());
        cx.notify();
    }
}

impl RowPanel for FindingsPanel {
    fn cursor(&mut self) -> &mut RowCursor {
        &mut self.cursor
    }

    fn count(&self, _: &gpui::App) -> usize {
        self.rows.len()
    }

    /// Selects the part a finding is about and shows its place in the source.
    fn act(&mut self, row: usize, _: &mut Window, cx: &mut Context<Self>) {
        self.take(row, cx);
        let target = self.rows.get(row).and_then(|finding| finding.target.clone());
        if let Some((file, line, column)) = target {
            cx.emit(PanelEvent::Reveal { file, line, column });
        }
    }
}

impl Fixable for FindingsPanel {
    fn take(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(finding) = self.rows.get(row) else { return };
        let path = finding.path.clone();
        self.cursor.take(row);
        if let Some(path) = path {
            self.session
                .update(cx, |s, cx| s.select(Some(Selected::Instance(path)), cx));
        }
    }
}

impl Render for FindingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let count = self.rows.len();
        let (cursor, moved) = self.cursor.shown(count);
        let cursor = cursor.filter(|_| self.focus.is_focused(window));
        let texts: BTreeMap<usize, TextFix> = {
            let session = self.session.read(cx);
            let findings = &session.client().replica().findings;
            let fix = |row: &FindingRow| Some((row.index, session.text_fix(findings.get(row.index)?)?));
            self.rows.iter().filter_map(fix).collect()
        };
        let list = self.rows.iter().enumerate().map(|(i, row)| {
            let on_row = cursor == Some(i);
            div()
                .id(("finding", row.index))
                .role(gpui::Role::ListBoxOption)
                .aria_label(match &row.headline {
                    Some(headline) => format!("{}: {headline}: {}", row.severity.label(), row.message),
                    None => format!("{}: {}", row.severity.label(), row.message),
                })
                .aria_description(format!("{} {}", row.code, row.location))
                .aria_selected(on_row)
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .relative()
                .when(on_row, |d| {
                    d.aria_active_descendant().bg(color(t.colors.selection))
                })
                .when(on_row && moved, |d| {
                    d.child(crate::kit::reveal(self.cursor.scroll.clone()))
                })
                .flex()
                .flex_col()
                .gap(px16(t.spacing.xxs))
                .px(px16(t.spacing.md))
                .py(px16(t.spacing.sm))
                .border_b_1()
                .border_color(color(t.colors.border))
                .hover(|d| d.bg(color(t.colors.hover)))
                .cursor_pointer()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px16(t.spacing.sm))
                        .child(SeverityBadge::new(row.severity))
                        .child(
                            Label::new(row.code.clone())
                                .size(LabelSize::Small)
                                .muted()
                                .truncate(),
                        ),
                )
                .children(
                    row.headline
                        .clone()
                        .map(|h| Label::new(h).size(LabelSize::Strong)),
                )
                .child(Label::new(row.message.clone()))
                .when(!row.location.is_empty(), |d| {
                    d.child(Label::new(row.location.clone()).size(LabelSize::Small).muted())
                })
                .children(fixes(
                    i,
                    ReadyFix::of(&row.code, row.path.as_deref()).as_slice(),
                    texts.get(&row.index),
                    cx,
                ))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.act(i, window, cx)))
        });
        let waiting = self.session.read(cx).client().replica().scenes.is_empty();
        let body = if waiting {
            div().into_any_element()
        } else if self.rows.is_empty() {
            EmptyState::new(IconName::CircleCheck, t!("findings-none"))
                .hint(t!("findings-none-hint"))
                .into_any_element()
        } else {
            ScrollArea::new("findings-scroll")
                .track_scroll(&self.cursor.scroll)
                .children(list)
                .into_any_element()
        };
        let panel = div()
            .id("findings")
            .role(gpui::Role::ListBox)
            .aria_label(t!("panel-findings"))
            .aria_description(t!("findings-help"));
        with_rows(self, panel, window, cx)
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// The buttons of what helps against the thing in the row `row`; each takes the row first, for a command that is about what
/// is selected.
fn fixes<T: Fixable + EventEmitter<PanelEvent>>(
    row: usize,
    fixes: &[ReadyFix],
    text: Option<&TextFix>,
    cx: &Context<T>,
) -> Option<gpui::AnyElement> {
    let write = text.map(|fix| {
        let files = fix.files.clone();
        Button::new(SharedString::from(format!("fix-{row}-text")), fix.label.clone()).on_click(cx.listener(
            move |_, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                cx.emit(PanelEvent::Write(files.clone()));
            },
        ))
    });
    let runs = fixes
        .iter()
        .filter_map(|fix| Some((crate::model::ready::fix(fix)?, fix.args.clone())))
        .enumerate()
        .map(|(i, ((command, label), args))| {
            Button::new(SharedString::from(format!("fix-{row}-{i}")), label).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.take(row, cx);
                    cx.emit(PanelEvent::Run(command, args.clone()));
                },
            ))
        });
    let buttons: Vec<Button> = write.into_iter().chain(runs).collect();
    let gap = px16(theme(cx).spacing.xs);
    (!buttons.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(gap)
            .children(buttons)
            .into_any_element()
    })
}
/// The findings as a sortable table.
pub struct FindingsTable {
    session: Entity<Session>,
    table: Entity<TableView>,
    rows: Vec<FindingRow>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for FindingsTable {}

impl gpui::Focusable for FindingsTable {
    fn focus_handle(&self, cx: &gpui::App) -> gpui::FocusHandle {
        self.table.read(cx).focus_handle(cx)
    }
}

fn severity_rank(severity: Severity) -> f64 {
    match severity {
        Severity::Error => 0.0,
        Severity::Warning => 1.0,
        Severity::Info => 2.0,
        Severity::Hint => 3.0,
        Severity::Success => 4.0,
    }
}

impl FindingsTable {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> FindingsTable {
        let columns = vec![
            Column::new(Text::of("findings-severity"), 90.0),
            Column::new(Text::of("findings-code"), 170.0),
            Column::new(Text::of("findings-message"), 420.0).min_width(120.0),
            Column::new(Text::of("findings-location"), 180.0),
            Column::new(Text::of("findings-path"), 140.0),
        ];
        let table = cx.new(|cx| {
            TableView::new(TableModel::new(columns, Vec::new()), cx).label(Text::of("panel-findings"))
        });
        let activated = cx.subscribe(&table, |this, _, event: &TableEvent, cx| {
            let TableEvent::Activated(index) = event else {
                return;
            };
            let Some(row) = this.rows.get(*index) else { return };
            if let Some((file, line, column)) = row.target.clone() {
                cx.emit(PanelEvent::Reveal { file, line, column });
            }
        });
        let events = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Synced
            | SessionEvent::Language
            | SessionEvent::Headlines
            | SessionEvent::Changed { findings: true, .. } => this.refresh(cx),
            _ => {}
        });
        let mut panel = FindingsTable {
            session,
            table,
            rows: Vec::new(),
            _subscriptions: vec![activated, events],
        };
        panel.refresh(cx);
        panel
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        self.rows = rows(&session.client().replica().findings, session.headlines());
        let cells: Vec<Vec<Cell>> = self
            .rows
            .iter()
            .map(|r| {
                vec![
                    Cell::number(r.severity.label(), severity_rank(r.severity)),
                    Cell::text(r.code.clone()),
                    Cell::text(match &r.headline {
                        Some(headline) => t!("finding-text", headline = headline, message = r.message),
                        None => r.message.clone().into(),
                    }),
                    Cell::text(r.location.clone()),
                    Cell::text(r.path.clone().unwrap_or_default()),
                ]
            })
            .collect();
        self.table.update(cx, |t, cx| t.model_mut(cx).set_rows(cells));
    }
}

impl Render for FindingsTable {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.table.clone())
    }
}
