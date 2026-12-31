//! A data file as a form: a row for every key its schema describes ([`zap_client::data::form`]). A changed field
//! writes the smallest edit into the file's text, through the session like typing does, so undo, saving and
//! other participants work the same.

use std::collections::{BTreeMap, VecDeque};

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use zap_client::data::form::{Control, Open, Row, parse, rows};
use zap_client::data::schema::Schema;
use zap_client::data::{Data, Format, Step, change, path_text, read, remove, set};
use zap_protocol::{Query, QueryResult, Reply, RequestId, Role};

use super::writable;
use crate::i18n::Text;
use crate::kit::{
    Button, ButtonSize, Combobox, EmptyState, FocusRing as _, Icon, IconButton, IconName, InputEvent, Label,
    LabelSize, LoadingState, ScrollArea, Select, SelectEvent, SelectOption, Switch, TextInput, color, px16,
    theme,
};
use crate::model::files::{self, SchemaSource};
use crate::model::{data_error, form_problem};
use crate::session::{Level, Session, SessionEvent};

/// The editing part of a row.
enum Editor {
    /// Drawn from the row alone.
    Plain,
    Input(Entity<TextInput>),
    Select(Entity<Select>),
    Search(Entity<Combobox>),
}

struct Field {
    row: Row,
    editor: Editor,
    _subscriptions: Vec<Subscription>,
}

/// A change of the file the user asked for: a value at a path, or none any more.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    path: Vec<Step>,
    value: Option<Data>,
}

pub(super) struct FormView {
    session: Entity<Session>,
    path: String,
    format: Format,
    schema: Option<Schema>,
    /// The request for the schema of `zap.toml`.
    asked: Option<RequestId>,
    open: Open,
    fields: Vec<Field>,
    /// Why there is no form.
    failed: Option<SharedString>,
    /// Edits not sent yet: each is made against the text the one before left.
    queue: VecDeque<Edit>,
    /// The edit in flight, and whether it may be sent again (once) when the text changed under it.
    sent: Option<(RequestId, Edit, bool)>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    _events: Subscription,
}

/// The table or list a row adds to.
fn added_to(row: &Row) -> String {
    match (&row.control, row.path.split_last()) {
        // Its path is that of the new item.
        (Control::AddItem { .. }, Some((_, list))) => path_text(list),
        _ => path_text(&row.path),
    }
}
/// What a row is called: its key, or what it does.
fn label_of(row: &Row) -> SharedString {
    match row.control {
        Control::AddKnown(_) | Control::AddNamed { .. } | Control::AddItem { .. } => t!("add"),
        _ => row.label.clone().into(),
    }
}

impl FormView {
    pub(super) fn new(
        session: Entity<Session>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FormView {
        let events = cx.subscribe_in(&session, window, |this, _, event: &SessionEvent, window, cx| {
            this.session_event(event, window, cx);
        });
        let kind = {
            let s = session.read(cx);
            files::kind(s.client().replica(), s.root_file(), &path)
        };
        let mut view = FormView {
            session,
            path,
            format: Format::of(kind).unwrap_or(Format::Json),
            schema: None,
            asked: None,
            open: Open::new(),
            fields: Vec::new(),
            failed: (!writable(kind)).then(|| t!("form-no-format")),
            queue: VecDeque::new(),
            sent: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _events: events,
        };
        view.load_schema(window, cx);
        view
    }

    fn source(&self, cx: &App) -> Option<SchemaSource> {
        let s = self.session.read(cx);
        files::schema_of(s.client().replica(), s.root_file(), &self.path)
    }

    fn load_schema(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.source(cx) {
            Some(SchemaSource::Manifest) => {
                if self.schema.is_none() && self.asked.is_none() {
                    self.asked = self
                        .session
                        .update(cx, |s, cx| s.query(Query::ManifestSchema, cx));
                }
            }
            Some(SchemaSource::File(path)) => {
                let text = self
                    .session
                    .read(cx)
                    .client()
                    .replica()
                    .text(&path)
                    .map(str::to_owned);
                match text {
                    Some(text) => self.set_schema(&text, window, cx),
                    None => self.session.update(cx, |s, cx| s.open_document(&path, cx)),
                }
            }
            None => self.failed = Some(t!("form-no-schema")),
        }
    }

    fn set_schema(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        match Schema::parse(text) {
            Ok(schema) => {
                self.schema = Some(schema);
                self.refresh(window, cx);
            }
            Err(e) => self.failed = Some(t!("form-schema-unreadable", error = data_error(&e))),
        }
        cx.notify();
    }

    fn session_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Answered { id, answer } if self.asked == Some(*id) => {
                self.asked = None;
                if let QueryResult::ManifestSchema(text) = &answer.result {
                    let text = text.clone();
                    self.set_schema(&text, window, cx);
                }
            }
            SessionEvent::Opened { path } | SessionEvent::OpenFailed { path, .. }
                if self.source(cx) == Some(SchemaSource::File(path.clone())) =>
            {
                if let SessionEvent::OpenFailed { message, .. } = event {
                    self.failed = Some(message.clone().into());
                    cx.notify();
                } else {
                    self.load_schema(window, cx);
                }
            }
            SessionEvent::Replied { id, reply } if self.sent.as_ref().is_some_and(|(s, ..)| s == id) => {
                let sent = self.sent.take();
                if let (Reply::Failed { code, .. }, Some((_, edit, true))) = (reply, sent)
                    && code == "session.stale"
                {
                    // Someone changed the file first; the edit is about a key, so it still holds.
                    self.send(edit, false, cx);
                }
                self.pump(cx);
                self.refresh(window, cx);
            }
            SessionEvent::Changed { files, .. } => {
                let schema_changed = match self.source(cx) {
                    Some(SchemaSource::File(path)) => files.contains(&path),
                    _ => false,
                };
                if schema_changed {
                    self.load_schema(window, cx);
                } else if files.contains(&self.path) {
                    self.refresh(window, cx);
                }
            }
            SessionEvent::Synced | SessionEvent::Joined | SessionEvent::Language => self.refresh(window, cx),
            _ => {}
        }
    }

    fn text(&self, cx: &App) -> Option<String> {
        self.session
            .read(cx)
            .client()
            .replica()
            .text(&self.path)
            .map(str::to_owned)
    }

    fn editable(&self, cx: &App) -> bool {
        let session = self.session.read(cx);
        session.role() == Role::Writer && !session.client().replica().is_read_only(&self.path)
    }

    /// Makes the rows anew, keeping the fields that are still the same (and with them the focus).
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(schema), Some(text)) = (&self.schema, self.text(cx)) else {
            return;
        };
        let data = match read(self.format, &text) {
            Ok(data) => data,
            Err(e) => {
                self.failed = Some(t!("form-file-unreadable", error = data_error(&e)));
                cx.notify();
                return;
            }
        };
        self.failed = None;
        let mut old: BTreeMap<String, Field> = std::mem::take(&mut self.fields)
            .into_iter()
            .map(|f| (key_of(&f.row), f))
            .collect();
        let rows = rows(schema, &data, &self.open);
        self.fields = rows
            .into_iter()
            .map(|row| match old.remove(&key_of(&row)) {
                Some(field) if field.row.control == row.control => keep(field, row, window, cx),
                _ => self.field(row, window, cx),
            })
            .collect();
        cx.notify();
    }

    fn field(&self, row: Row, window: &mut Window, cx: &mut Context<Self>) -> Field {
        let mut subscriptions = Vec::new();
        let at = key_of(&row);
        let label = label_of(&row);
        let hint = match &row.default {
            Some(default) if !default.shown().is_empty() => default.shown(),
            _ => t!("form-not-set").into(),
        };
        let editor = match &row.control {
            Control::Text | Control::Number { .. } => {
                let shown = row.value.as_ref().map(Data::shown).unwrap_or_default();
                let input = cx.new(|cx| {
                    let mut input = TextInput::new(window, cx)
                        .placeholder(hint, window, cx)
                        .label(label, cx);
                    input.set_text(shown, window, cx);
                    input
                });
                subscriptions.push(cx.subscribe_in(&input, window, move |this, _, event, _, cx| {
                    if *event == InputEvent::Committed {
                        this.commit_text(&at, cx);
                    }
                }));
                Editor::Input(input)
            }
            Control::AddNamed { .. } => {
                let input = cx.new(|cx| {
                    TextInput::new(window, cx)
                        .placeholder(t!("form-name"), window, cx)
                        .label(t!("form-name-of", label = label), cx)
                });
                let state = input.read(cx).input_state().clone();
                subscriptions.push(cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &gpui_base::input::InputEvent, window, cx| {
                        if matches!(event, gpui_base::input::InputEvent::PressEnter { .. }) {
                            this.add_named(&at, window, cx);
                        }
                    },
                ));
                Editor::Input(input)
            }
            Control::Choice(choices) => {
                let options = choices.iter().map(|c| SelectOption::from(c.shown())).collect();
                let selected = selected(&row);
                let select = cx.new(|cx| Select::new(options, selected, cx).placeholder(hint).label(label));
                let choices = choices.clone();
                let path = row.path.clone();
                subscriptions.push(cx.subscribe(&select, move |this, _, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(i) = event;
                    if let Some(choice) = choices.get(*i) {
                        this.change(path.clone(), Some(choice.clone()), cx);
                    }
                }));
                Editor::Select(select)
            }
            Control::Variants { titles, starts, .. } => {
                let options = titles.iter().map(|t| SelectOption::from(t.clone())).collect();
                let selected = selected(&row);
                let select = cx.new(|cx| Select::new(options, selected, cx).placeholder(hint).label(label));
                let starts = starts.clone();
                let path = row.path.clone();
                subscriptions.push(cx.subscribe(&select, move |this, _, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(i) = event;
                    let current = this.fields.iter().find(|f| f.row.path == path);
                    // The same shape again would throw away what it holds.
                    if current.is_some_and(|f| selected_of(&f.row.control) == Some(*i)) {
                        return;
                    }
                    if let Some(start) = starts.get(*i) {
                        this.change(path.clone(), Some(start.clone()), cx);
                    }
                }));
                Editor::Select(select)
            }
            Control::AddKnown(known) => {
                let options = known
                    .iter()
                    .map(|k| SelectOption::new(k.key.clone(), k.key.clone()))
                    .collect();
                let search = cx.new(|cx| {
                    Combobox::new(options, window, cx).placeholder(Text::of("form-find"), window, cx)
                });
                let known = known.clone();
                let path = row.path.clone();
                subscriptions.push(cx.subscribe(&search, move |this, _, event: &SelectEvent, cx| {
                    let SelectEvent::Changed(i) = event;
                    if let Some(known) = known.get(*i) {
                        let at = [path.as_slice(), &[Step::Key(known.key.clone())]].concat();
                        this.change(at, Some(known.start.clone()), cx);
                    }
                }));
                Editor::Search(search)
            }
            Control::Section { .. } | Control::Toggle | Control::AddItem { .. } | Control::Raw => {
                Editor::Plain
            }
        };
        Field {
            row,
            editor,
            _subscriptions: subscriptions,
        }
    }

    fn commit_text(&mut self, at: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|f| key_of(&f.row) == at) else {
            return;
        };
        let Editor::Input(input) = &field.editor else {
            return;
        };
        let text = input.read(cx).text(cx).to_string();
        let was = field.row.value.as_ref().map(Data::shown).unwrap_or_default();
        if text == was {
            input.update(cx, |i, cx| i.set_error(None, cx));
            return;
        }
        let path = field.row.path.clone();
        let is_entry = matches!(path.last(), Some(Step::Index(_)));
        if text.is_empty() && field.row.removable && !is_entry {
            self.change(path, None, cx);
            return;
        }
        match parse(&field.row.control, &text) {
            Ok(value) => {
                input.update(cx, |i, cx| i.set_error(None, cx));
                self.change(path, Some(value), cx);
            }
            Err(what) => {
                let message = form_problem(&what);
                input.update(cx, |i, cx| i.set_error(Some(message), cx));
            }
        }
    }

    fn add_named(&mut self, at: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|f| key_of(&f.row) == at) else {
            return;
        };
        let (Editor::Input(input), Control::AddNamed { start }) = (&field.editor, &field.row.control) else {
            return;
        };
        let name = input.read(cx).text(cx).trim().to_owned();
        let path = [field.row.path.as_slice(), &[Step::Key(name.clone())]].concat();
        let taken = self.fields.iter().any(|f| f.row.path == path);
        if name.is_empty() || taken {
            let message = if taken { t!("form-taken") } else { t!("required") };
            input.update(cx, |i, cx| i.set_error(Some(message), cx));
            return;
        }
        let start = start.clone();
        input.update(cx, |i, cx| {
            i.set_error(None, cx);
            i.set_text("", window, cx);
        });
        self.change(path, Some(start), cx);
    }

    /// Queues an edit; one at a time is on its way.
    fn change(&mut self, path: Vec<Step>, value: Option<Data>, cx: &mut Context<Self>) {
        self.queue.push_back(Edit { path, value });
        self.pump(cx);
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        while self.sent.is_none()
            && let Some(edit) = self.queue.pop_front()
        {
            self.send(edit, true, cx);
        }
    }

    fn send(&mut self, edit: Edit, again: bool, cx: &mut Context<Self>) {
        let Some(old) = self.text(cx) else { return };
        let new = match &edit.value {
            Some(value) => set(self.format, &old, &edit.path, value),
            None => remove(self.format, &old, &edit.path),
        };
        let path = self.path.clone();
        match new {
            Ok(new) => {
                if let Some(range) = change(&old, &new) {
                    let id = self.session.update(cx, |s, cx| s.edit_text(&path, range, cx));
                    self.sent = id.map(|id| (id, edit, again));
                }
            }
            Err(e) => {
                let line = t!(
                    "form-not-changed",
                    path = path,
                    field = path_text(&edit.path),
                    error = data_error(&e)
                );
                self.session
                    .update(cx, |s, cx| s.push_log(Level::Warning, line, cx));
            }
        }
    }

    fn toggle(&mut self, path: Vec<Step>, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open.insert(path, open);
        self.refresh(window, cx);
    }

    fn control(&self, index: usize, field: &Field, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let row = &field.row;
        let shown = || {
            let (text, set) = match (&row.value, &row.default) {
                (Some(value), _) => (value.shown(), true),
                (None, Some(default)) => (default.shown(), false),
                (None, None) => (t!("form-not-set").into(), false),
            };
            let label = Label::new(text).truncate();
            if set { label } else { label.muted() }.into_any_element()
        };
        if let Control::Toggle = row.control {
            let value = row.value.as_ref().or(row.default.as_ref());
            let path = row.path.clone();
            let listener = cx.listener(move |this, on: &bool, _, cx| {
                this.change(path.clone(), Some(Data::Bool(*on)), cx);
            });
            return Switch::new(("switch", index), value == Some(&Data::Bool(true)))
                .name(row.label.clone())
                .disabled(!editable)
                .on_change(listener)
                .into_any_element();
        }
        if !editable {
            return match row.control {
                Control::AddItem { .. } | Control::AddKnown(_) | Control::AddNamed { .. } => {
                    div().into_any_element()
                }
                _ => shown(),
            };
        }
        match (&field.editor, &row.control) {
            (Editor::Input(input), Control::AddNamed { .. }) => {
                let at = key_of(row);
                div()
                    .flex()
                    .gap(px16(theme(cx).spacing.xs))
                    .child(div().flex_1().child(input.clone()))
                    .child(
                        Button::new(("add", index), t!("add"))
                            .name(t!("form-add-to", label = added_to(row)))
                            .icon(IconName::Plus)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.add_named(&at, window, cx);
                            })),
                    )
                    .into_any_element()
            }
            (Editor::Input(input), _) => input.clone().into_any_element(),
            (Editor::Select(select), _) => select.clone().into_any_element(),
            (Editor::Search(search), _) => search.clone().into_any_element(),
            (Editor::Plain, Control::AddItem { start }) => {
                let (path, start) = (row.path.clone(), start.clone());
                div()
                    .flex()
                    .child(
                        Button::new(("add", index), t!("add"))
                            .name(t!("form-add-to", label = added_to(row)))
                            .icon(IconName::Plus)
                            .size(ButtonSize::Small)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.change(path.clone(), Some(start.clone()), cx);
                            })),
                    )
                    .into_any_element()
            }
            (Editor::Plain, _) => shown(),
        }
    }

    fn row(&self, index: usize, field: &Field, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let row = &field.row;
        let depth = u16::try_from(row.depth).unwrap_or(u16::MAX);
        let indent = px(f32::from(depth) * 16.0);
        let reset = (editable && row.removable && row.value.is_some()).then(|| {
            let path = row.path.clone();
            let tip = if row.default.is_some() {
                t!("form-default")
            } else {
                t!("form-remove")
            };
            IconButton::new(("reset", index), IconName::X, tip.clone())
                .name(format!("{tip}: {}", row.label))
                .size(ButtonSize::Small)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.change(path.clone(), None, cx);
                }))
        });
        let problem = row.problem.as_ref().map(|p| {
            Label::new(form_problem(p))
                .size(LabelSize::Small)
                .color(t.colors.status.error.fg)
        });
        if let Control::Section { open } = row.control {
            let path = row.path.clone();
            let detail = match &row.value {
                None => t!("form-section-unset"),
                Some(Data::List(items)) => t!("form-section-entries", count = items.len()),
                Some(value) => t!("form-section-set", count = value.entries().len()),
            };
            return div()
                .id(("section", index))
                .role(gpui::Role::Button)
                .aria_label(format!("{}, {detail}", row.label))
                .aria_description(row.description.clone())
                .aria_expanded(open)
                .tab_index(0)
                .focus_ring(&t)
                .flex()
                .items_center()
                .gap(px16(t.spacing.sm))
                .pl(indent)
                .pt(px16(if row.depth == 0 {
                    t.spacing.lg
                } else {
                    t.spacing.sm
                }))
                .pb(px16(t.spacing.xs))
                .when(row.depth == 0, |d| {
                    d.border_b_1().border_color(color(t.colors.border))
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.toggle(path.clone(), !open, window, cx);
                }))
                .child(
                    Icon::new(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(12)
                    .muted(),
                )
                .child(Label::new(row.label.clone()).size(LabelSize::Strong))
                .child(Label::new(detail).size(LabelSize::Small).muted())
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(row.description.clone())
                            .size(LabelSize::Small)
                            .muted()
                            .truncate(),
                    ),
                )
                .children(reset)
                .into_any_element();
        }
        div()
            .flex()
            .items_start()
            .gap(px16(t.spacing.md))
            .pl(indent + px(20.))
            .py(px16(t.spacing.xs))
            .child(
                div()
                    .w(px(320.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(Label::new(label_of(row)))
                    .when(!row.description.is_empty(), |d| {
                        d.child(Label::new(row.description.clone()).size(LabelSize::Small).muted())
                    }),
            )
            .child(
                div()
                    .w(px(320.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px16(t.spacing.xxs))
                    .child(self.control(index, field, editable, cx))
                    .children(problem),
            )
            .children(reset)
            .into_any_element()
    }
}

/// What identifies a row across changes: its place and whether it is the value or an "add" below it.
fn key_of(row: &Row) -> String {
    let part = match row.control {
        Control::AddKnown(_) => "+known",
        Control::AddNamed { .. } => "+named",
        Control::AddItem { .. } => "+item",
        Control::Variants { .. } => "?",
        _ => "",
    };
    format!("{}{part}", path_text(&row.path))
}

fn selected_of(control: &Control) -> Option<usize> {
    match control {
        Control::Variants { selected, .. } => *selected,
        _ => None,
    }
}

/// The option of a select row that holds now.
fn selected(row: &Row) -> Option<usize> {
    match &row.control {
        Control::Choice(choices) => choices.iter().position(|c| Some(c) == row.value.as_ref()),
        control => selected_of(control),
    }
}

/// The field with the values of `row`, which has the same control.
fn keep(mut field: Field, row: Row, window: &mut Window, cx: &mut Context<FormView>) -> Field {
    let chosen = selected(&row);
    match &field.editor {
        Editor::Input(input) if field.row.value != row.value => {
            let shown = row.value.as_ref().map(Data::shown).unwrap_or_default();
            input.update(cx, |i, cx| {
                if i.text(cx).as_ref() != shown {
                    i.set_text(shown, window, cx);
                }
                i.set_error(None, cx);
            });
        }
        Editor::Select(select) => select.update(cx, |s, cx| {
            // Also when the value stayed: a refused edit leaves the select on what was chosen.
            if s.selected() != chosen {
                s.set_selected(chosen, cx);
            }
        }),
        _ => {}
    }
    field.row = row;
    field
}

impl Focusable for FormView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let centred = |child: AnyElement| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(child)
                .into_any_element()
        };
        let body = if let Some(why) = &self.failed {
            centred(
                EmptyState::new(IconName::CircleAlert, t!("form-none"))
                    .hint(why.clone())
                    .into_any_element(),
            )
        } else if self.schema.is_none() {
            centred(LoadingState::new(t!("form-reading")).into_any_element())
        } else {
            let editable = self.editable(cx);
            let rows: Vec<AnyElement> = self
                .fields
                .iter()
                .enumerate()
                .map(|(i, field)| self.row(i, field, editable, cx))
                .collect();
            ScrollArea::new("form-scroll")
                .track_scroll(&self.scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .max_w(px(820.))
                        .px(px16(t.spacing.xl))
                        .pb(px16(t.spacing.xl))
                        .children(rows),
                )
                .into_any_element()
        };
        div()
            .id("form")
            .role(gpui::Role::Form)
            .aria_label(self.path.clone())
            .aria_description(t!("form-help"))
            .track_focus(&self.focus)
            .size_full()
            .child(body)
    }
}
