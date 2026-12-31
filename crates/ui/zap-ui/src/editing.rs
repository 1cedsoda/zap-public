//! The dialogs of schematic editing: "insert part" (search the catalog, fill the parameters, then put the
//! part down on the sheet) and a one-line prompt (rename an instance or net, name a net). They only collect
//! input; the workspace turns their events into client gestures.

use crate::i18n::Text;
use crate::kit::{
    Button, Dialog, InputEvent, Label, LabelSize, QuantityField, QuantitySpec, TextInput, px16, theme,
};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, SharedString, Styled, Subscription, Window, actions, div,
};
use zap_base::units::{DisplayOptions, UnitTable};
use zap_client::edit::{PlaceDraft, name_prefix};
use zap_protocol::op::CatalogEntry;
use zap_protocol::parts::PartsAnswer;
use zap_protocol::query::QueryResult;
use zap_protocol::{Reply, RequestId};

use crate::model::{insert, order};

use crate::model::insert::{Field, FieldKind};
use crate::session::{Session, SessionEvent};

actions!(zap_ui_edit, [ConfirmDialog]);

/// The key context of the editing dialogs: ctrl-enter confirms from any field.
pub const CONTEXT: &str = "ZapEditDialog";
/// The key context of a question, which enter answers.
const QUESTION: &str = "ZapQuestion";

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-enter", ConfirmDialog, Some(CONTEXT)),
        KeyBinding::new("cmd-enter", ConfirmDialog, Some(CONTEXT)),
        KeyBinding::new("enter", ConfirmDialog, Some(QUESTION)),
    ]);
}

/// What the insert dialog asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InsertEvent {
    /// Put this part down with the next click on the sheet.
    Place(PlaceDraft),
    Close,
}

enum Input {
    Quantity(Entity<QuantityField>),
    Text(Entity<TextInput>),
}

/// The packages the part of the form is made in, once somebody asked.
#[derive(Default)]
struct Packages {
    asked: Option<RequestId>,
    found: Option<PartsAnswer>,
}
/// t!("insert-part"): a search over std's components, the chosen one's parameters, and t!("insert-place").
pub struct InsertDialog {
    session: Entity<Session>,
    focus: FocusHandle,
    search: Entity<TextInput>,
    catalog: Vec<CatalogEntry>,
    asked: Option<RequestId>,
    chosen: Option<CatalogEntry>,
    form: Vec<(Field, Input)>,
    packages: Packages,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<InsertEvent> for InsertDialog {}

impl InsertDialog {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> InsertDialog {
        let search = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder(Text::of("insert-search-hint"), window, cx)
                .leading_icon(crate::kit::IconName::Search)
                .label(Text::of("insert-search"), cx)
        });
        let on_search = cx.subscribe_in(&search, window, |this, _, event: &InputEvent, window, cx| {
            match event {
                InputEvent::Changed => cx.notify(),
                // Enter takes the best match (focus leaving does too, unless one is chosen).
                InputEvent::Committed => {
                    if this.chosen.is_none() {
                        this.choose_first(window, cx);
                    }
                }
            }
        });
        let on_session = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| {
            let packages = this.packages.asked;
            match event {
                SessionEvent::Answered { id, answer } if Some(*id) == this.asked => {
                    if let QueryResult::Parts(found) = &answer.result {
                        this.catalog = insert::catalog(found);
                    }
                }
                SessionEvent::Answered { id, answer } if Some(*id) == packages => {
                    this.packages.asked = None;
                    if let QueryResult::Parts(found) = &answer.result {
                        this.packages.found = Some(found.clone());
                    }
                }
                SessionEvent::Replied {
                    id,
                    reply: Reply::Failed { .. },
                } if Some(*id) == packages => {
                    this.packages.asked = None;
                    this.packages.found = Some(PartsAnswer::default());
                }
                _ => return,
            }
            cx.notify();
        });
        let asked = session.update(cx, |s, cx| s.query(insert::question(), cx));
        let focus = cx.focus_handle();
        search.read(cx).focus_handle(cx).focus(window, cx);
        InsertDialog {
            session,
            focus,
            search,
            catalog: Vec::new(),
            asked,
            chosen: None,
            form: Vec::new(),
            packages: Packages::default(),
            _subscriptions: vec![on_search, on_session],
        }
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).text(cx).to_string()
    }

    fn choose_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if let Some(entry) = insert::matches(&self.catalog, &query)
            .first()
            .map(|e| (*e).clone())
        {
            self.choose(entry, window, cx);
        }
    }

    /// Takes `entry` and shows its parameters; the first one gets the focus.
    pub fn choose(&mut self, entry: CatalogEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.form = insert::fields(&entry)
            .into_iter()
            .map(|field| {
                let label = format!("{}: {}", field.name, field.ty);
                let input = match &field.kind {
                    FieldKind::Quantity { dim, unit } => {
                        let spec = QuantitySpec::of(*dim, unit);
                        Input::Quantity(
                            cx.new(|cx| QuantityField::new(spec, "", window, cx).label(label, cx)),
                        )
                    }
                    FieldKind::Text => {
                        let hint = field.default.clone().unwrap_or_else(|| field.ty.clone());
                        Input::Text(cx.new(|cx| {
                            TextInput::new(window, cx)
                                .placeholder(hint, window, cx)
                                .label(label, cx)
                        }))
                    }
                };
                (field, input)
            })
            .collect();
        match self.form.first() {
            Some((_, Input::Quantity(f))) => f.read(cx).focus_handle(cx).focus(window, cx),
            Some((_, Input::Text(t))) => t.read(cx).focus_handle(cx).focus(window, cx),
            None => {}
        }
        self.chosen = Some(entry);
        self.packages = Packages::default();
        cx.notify();
    }

    /// The arguments as the form has them.
    fn args(&self, cx: &App) -> Vec<(String, String)> {
        let fields: Vec<Field> = self.form.iter().map(|(f, _)| f.clone()).collect();
        insert::args(&fields, &self.texts(cx))
    }

    /// Asks in which packages the part is made with what the form says so far.
    fn ask_packages(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = &self.chosen else { return };
        let given: Vec<String> = self
            .args(cx)
            .into_iter()
            .filter(|(name, _)| name != "package")
            .map(|(name, value)| format!("{name}: {value}"))
            .collect();
        let part = format!("{}({})", entry.name, given.join(", "));
        self.packages = Packages::default();
        self.packages.asked = self
            .session
            .update(cx, |s, cx| s.query(order::packages_like(&part), cx));
        cx.notify();
    }

    /// Writes `text` into the field `name`.
    fn fill(&mut self, name: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.form.iter().find(|(field, _)| field.name == name);
        match field {
            Some((_, Input::Text(input))) => {
                input.update(cx, |i, cx| i.set_text(text.to_owned(), window, cx));
                // The row that was clicked goes away, and the keys of the form with its focus.
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            Some((_, Input::Quantity(input))) => {
                input.update(cx, |i, cx| i.set_text(text, window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            None => {}
        }
    }

    /// The packages to choose from, or the nearest values where nobody makes this one.
    fn package_choices(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        if self.packages.asked.is_some() {
            return vec![
                Label::new(t!("similar-asking"))
                    .size(LabelSize::Small)
                    .into_any_element(),
            ];
        }
        let Some(found) = &self.packages.found else {
            return Vec::new();
        };
        let choice = |id: (&'static str, usize), label: SharedString, name: &'static str, text: String| {
            let click = cx.listener(move |this, _, window, cx| {
                this.fill(name, &text, window, cx);
                match name {
                    "package" => this.packages = Packages::default(),
                    _ => this.ask_packages(cx),
                }
                cx.notify();
            });
            Button::new(id, label)
                .ghost()
                .full_width()
                .left()
                .on_click(click)
                .into_any_element()
        };
        let packages = order::packages(found);
        let mut rows: Vec<gpui::AnyElement> = packages
            .iter()
            .take(insert::SHOWN)
            .enumerate()
            .map(|(i, p)| {
                choice(
                    ("package", i),
                    order::package_line(p),
                    "package",
                    p.package.clone(),
                )
            })
            .collect();
        if rows.is_empty() {
            let values = order::values(found).enumerate();
            rows.extend(values.map(|(i, value)| {
                let label = t!("choose-value", value = value);
                choice(("value", i), label, "value", value.clone())
            }));
            let head = match rows.is_empty() {
                true => t!("choose-nothing"),
                false => t!("choose-no-value"),
            };
            rows.insert(0, Label::new(head).size(LabelSize::Small).into_any_element());
        }
        rows
    }

    /// The texts of the form; quantities in their canonical form when they parse.
    fn texts(&self, cx: &App) -> Vec<String> {
        let table = UnitTable::standard();
        self.form
            .iter()
            .map(|(field, input)| match input {
                Input::Text(t) => t.read(cx).text(cx).to_string(),
                Input::Quantity(q) => {
                    let text = q.read(cx).text(cx).to_string();
                    let FieldKind::Quantity { dim, unit } = &field.kind else {
                        return text;
                    };
                    crate::kit::parse_quantity(&text, &table, &QuantitySpec::of(*dim, unit))
                        .map(|p| p.display(&table, &DisplayOptions::default()))
                        .unwrap_or(text)
                }
            })
            .collect()
    }

    /// Hands the chosen part with its arguments to the workspace.
    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen.is_none() {
            self.choose_first(window, cx);
        }
        let Some(entry) = &self.chosen else { return };
        let args = self.args(cx);
        let prefix = name_prefix(&entry.path);
        let name = self.session.read(cx).client().next_name(&prefix);
        cx.emit(InsertEvent::Place(PlaceDraft {
            component: entry.path.clone(),
            name,
            args,
        }));
    }
}

impl Render for InsertDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let query = self.query(cx);
        let matches: Vec<CatalogEntry> = insert::matches(&self.catalog, &query)
            .into_iter()
            .take(insert::SHOWN)
            .cloned()
            .collect();
        let chosen = self.chosen.as_ref().map(|c| c.path.clone());
        let list =
            div()
                .flex()
                .flex_col()
                .gap(px16(t.spacing.xs))
                .children(matches.into_iter().enumerate().map(|(i, entry)| {
                    let selected = chosen.as_deref() == Some(entry.path.as_str());
                    let about = if entry.doc.is_empty() {
                        &entry.path
                    } else {
                        &entry.doc
                    };
                    let label = format!("{}  ·  {}", entry.name, about.replace('\n', " "));
                    Button::new(("part", i), label)
                        .ghost()
                        .full_width()
                        .left()
                        .selected(selected)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose(entry.clone(), window, cx);
                        }))
                }));
        let form =
            div()
                .flex()
                .flex_col()
                .gap(px16(t.spacing.sm))
                .children(self.form.iter().map(|(field, input)| {
                    let control = match input {
                        Input::Quantity(q) => q.clone().into_any_element(),
                        Input::Text(t) => t.clone().into_any_element(),
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px16(t.spacing.sm))
                        .child(div().w(gpui::px(120.)).child(
                            Label::new(format!("{}: {}", field.name, field.ty)).size(LabelSize::Small),
                        ))
                        .child(div().flex_1().child(control))
                        .when(field.name == "package", |d| {
                            d.child(
                                Button::new("insert-packages", t!("insert-packages"))
                                    .on_click(cx.listener(|this, _, _, cx| this.ask_packages(cx))),
                            )
                        })
                }));
        let packages = self.package_choices(cx);
        let doc = self.chosen.as_ref().map(|c| c.doc.clone()).unwrap_or_default();
        let this = cx.entity().downgrade();
        let close = this.clone();
        let dialog = Dialog::new("insert-part", t!("insert-part"), &self.focus)
            .width(560.0)
            .description(t!("insert-help"))
            .body(self.search.clone())
            .body(list)
            .body(Label::new(doc).id("doc").size(LabelSize::Small).muted())
            .body(form)
            .body(div().flex().flex_col().children(packages))
            .button(
                Button::new("insert-cancel", t!("cancel")).on_click(move |_, _, cx| {
                    let _ = close.update(cx, |_, cx| cx.emit(InsertEvent::Close));
                }),
            )
            .button(
                Button::new("insert-place", t!("insert-place"))
                    .primary()
                    .disabled(self.chosen.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            )
            .on_close(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(InsertEvent::Close));
            });
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &ConfirmDialog, window, cx| this.confirm(window, cx)))
            .child(dialog)
    }
}

/// What a prompt was answered with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptEvent {
    Submit(String),
    Close,
}

/// A one-line prompt ("Rename r1", "Name the net r1.b"): Enter submits a new, non-empty text.
pub struct PromptDialog {
    focus: FocusHandle,
    title: SharedString,
    hint: SharedString,
    input: Entity<TextInput>,
    initial: String,
    /// The initial text is a suggestion that may be submitted as it is (not a name to change).
    suggestion: bool,
    /// The word on the button of a question, which has no text to type.
    question: Option<SharedString>,
    _subscription: Subscription,
}

impl EventEmitter<PromptEvent> for PromptDialog {}

impl PromptDialog {
    pub fn new(
        title: impl Into<SharedString>,
        hint: impl Into<SharedString>,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PromptDialog {
        let (title, hint) = (title.into(), hint.into());
        let input = cx.new(|cx| TextInput::new(window, cx).label(title.clone(), cx));
        input.update(cx, |i, cx| i.set_text(initial.to_owned(), window, cx));
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if *event == InputEvent::Committed {
                this.submit(cx);
            }
        });
        crate::kit::focus_when_shown(&input.read(cx).focus_handle(cx), window, cx);
        PromptDialog {
            focus: cx.focus_handle(),
            title,
            hint,
            input,
            initial: initial.to_owned(),
            suggestion: false,
            question: None,
            _subscription: subscription,
        }
    }

    /// Asks whether to do something: no text to type, `answer` on the button; Enter answers with `text`, Escape
    /// closes.
    pub fn question(
        title: impl Into<SharedString>,
        hint: impl Into<SharedString>,
        text: &str,
        answer: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PromptDialog {
        let mut dialog = PromptDialog::new(title, hint, text, window, cx).suggested();
        dialog.question = Some(answer.into());
        crate::kit::focus_when_shown(&dialog.focus, window, cx);
        dialog
    }
    /// Lets Enter submit the initial text unchanged (a suggested value rather than a name being renamed).
    pub fn suggested(mut self) -> PromptDialog {
        self.suggestion = true;
        self
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text(cx).trim().to_owned();
        if !text.is_empty() && (self.suggestion || text != self.initial) {
            cx.emit(PromptEvent::Submit(text));
        }
    }
}

impl Render for PromptDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let close = this.clone();
        let dialog = Dialog::new("prompt", self.title.clone(), &self.focus).description(self.hint.clone());
        let (dialog, context, answer) = match &self.question {
            Some(answer) => (dialog, QUESTION, answer.clone()),
            None => (dialog.body(self.input.clone()), CONTEXT, t!("ok")),
        };
        let dialog = dialog
            .button(
                Button::new("prompt-cancel", t!("cancel")).on_click(move |_, _, cx| {
                    let _ = close.update(cx, |_, cx| cx.emit(PromptEvent::Close));
                }),
            )
            .button(
                Button::new("prompt-ok", answer)
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
            .on_close(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(PromptEvent::Close));
            });
        div()
            .key_context(context)
            .on_action(cx.listener(|this, _: &ConfirmDialog, _, cx| this.submit(cx)))
            .child(dialog)
    }
}
