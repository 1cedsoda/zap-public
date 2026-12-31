//! What stands between a design and its order, as forms: who makes the boards ([`OrderDialog`]), what solving would pin
//! ([`SolveDialog`]) and in which package a part is bought ([`ChooseDialog`]). The server does all of it
//! (`design.order`, `query.solve`, `design.solve`, `query.parts`); these only ask and show.

use std::collections::BTreeSet;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div,
};
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::order::{FABS, Fab, OrderInfo, Solvable, SolveReport};
use zap_protocol::parts::PartsAnswer;
use zap_protocol::registry::Args;
use zap_protocol::{CommandId, Query, QueryResult, Reply, RequestId};

use crate::editing::{CONTEXT, ConfirmDialog};
use crate::i18n::{Text, said};
use crate::kit::{
    Button, CheckState, Checkbox, Dialog, InputEvent, Label, LabelSize, ScrollArea, Select, SelectEvent,
    SelectOption, TextInput, px16, theme,
};
use crate::model::order;
use crate::session::{Session, SessionEvent};

/// How high a list in a form gets before it scrolls.
const LIST_HEIGHT: f32 = 320.0;

/// A form is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

fn args<const N: usize>(given: [(&str, serde_json::Value); N]) -> Args {
    given
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

fn cancel<T: EventEmitter<Closed>>(label: SharedString, cx: &Context<T>) -> Button {
    let this = cx.entity().downgrade();
    Button::new("order-cancel", label).on_click(move |_, _, cx| {
        let _ = this.update(cx, |_, cx| cx.emit(Closed));
    })
}

/// `body` with the keys of a form.
fn form<T: EventEmitter<Closed> + 'static>(
    dialog: Dialog,
    confirm: fn(&mut T, &mut Context<T>),
    cx: &Context<T>,
) -> impl IntoElement + use<T> {
    let this = cx.entity().downgrade();
    div()
        .key_context(CONTEXT)
        .on_action(cx.listener(move |this, _: &ConfirmDialog, _, cx| confirm(this, cx)))
        .child(dialog.on_close(move |_, cx| {
            let _ = this.update(cx, |_, cx| cx.emit(Closed));
        }))
}

/// Which fab, how many boards, and whether it puts the parts on.
pub struct OrderDialog {
    session: Entity<Session>,
    focus: FocusHandle,
    now: OrderInfo,
    /// The profiles of the choice; the first may be one of the project.
    fabs: Vec<String>,
    fab: Entity<Select>,
    quantity: Entity<TextInput>,
    assembled: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Closed> for OrderDialog {}

impl OrderDialog {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> OrderDialog {
        let now = session.read(cx).client().replica().contexts.order.clone();
        let own = now.fab.clone().filter(|name| Fab::find(name).is_none());
        let known = FABS.iter().map(|fab| fab.profile.to_owned());
        let fabs: Vec<String> = own.into_iter().chain(known).collect();
        let options = fabs
            .iter()
            .map(|name| SelectOption::new(name.clone(), order::fab(name)));
        let at = match &now.fab {
            Some(name) => fabs.iter().position(|f| f == name),
            None => Some(0),
        };
        let fab = cx.new(|cx| Select::new(options.collect(), at, cx).label(Text::of("order-fab")));
        let quantity = cx.new(|cx| TextInput::new(window, cx).label(Text::of("order-quantity"), cx));
        let numbers: Vec<String> = now.quantity.iter().map(u64::to_string).collect();
        let numbers = match numbers.is_empty() {
            true => "5".to_owned(),
            false => numbers.join(" | "),
        };
        quantity.update(cx, |i, cx| i.set_text(numbers, window, cx));
        let on_fab = cx.subscribe(&fab, |this, _, event: &SelectEvent, cx| {
            let SelectEvent::Changed(_) = event;
            this.assembled &= this.assembles(cx);
            cx.notify();
        });
        let on_quantity = cx.subscribe(&quantity, |_, _, event: &InputEvent, cx| {
            if *event == InputEvent::Changed {
                cx.notify();
            }
        });
        crate::kit::focus_when_shown(&quantity.read(cx).focus_handle(cx), window, cx);
        OrderDialog {
            session,
            focus: cx.focus_handle(),
            // Who has stated nothing yet starts from a finished board, not from a bare one.
            assembled: now.assembled || !now.staged,
            now,
            fabs,
            fab,
            quantity,
            _subscriptions: vec![on_fab, on_quantity],
        }
    }

    fn chosen(&self, cx: &App) -> Option<String> {
        self.fabs.get(self.fab.read(cx).selected()?).cloned()
    }

    fn assembles(&self, cx: &App) -> bool {
        let chosen = self.chosen(cx);
        chosen.is_some_and(|name| Fab::find(&name).is_none_or(|fab| fab.assembles))
    }

    fn change(&self, cx: &App) -> Result<Option<Operation>, SharedString> {
        let quantity =
            order::quantity(&self.quantity.read(cx).text(cx)).ok_or_else(|| t!("order-quantity-wrong"))?;
        let to = OrderInfo {
            fab: self.chosen(cx),
            quantity,
            assembled: self.assembled,
            ..self.now.clone()
        };
        self.now.becomes(&to).map_err(crate::model::no_order)
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Ok(change) = self.change(cx) {
            if let Some(op) = change {
                self.session.update(cx, |s, cx| s.apply(vec![op], cx));
            }
            cx.emit(Closed);
        }
    }
}

impl Render for OrderDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gap = px16(theme(cx).spacing.sm);
        let change = self.change(cx);
        let can = change.is_ok() && CommandId::SetOrder.allowed(self.session.read(cx).role());
        let row = |label: SharedString, field: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(gap)
                .child(div().w(gpui::px(120.)).child(Label::new(label)))
                .child(div().flex_1().child(field))
        };
        let this = cx.entity().downgrade();
        let assembled = Checkbox::new("order-assembled", self.assembled)
            .label(t!("order-assembled"))
            .disabled(!self.assembles(cx) || self.now.own_stages)
            .on_change(move |state, _, cx| {
                let on = *state == CheckState::Checked;
                let _ = this.update(cx, |this, cx| {
                    this.assembled = on;
                    cx.notify();
                });
            });
        let mut dialog = Dialog::new("order", t!("order-title"), &self.focus)
            .width(520.0)
            .description(t!("order-help"))
            .body(row(t!("order-fab"), self.fab.clone().into_any_element()))
            .body(row(
                t!("order-quantity"),
                self.quantity.clone().into_any_element(),
            ))
            .body(assembled);
        if self.assembled && !self.now.by_hand.is_empty() {
            let parts = self.now.by_hand.join(", ");
            dialog = dialog.body(Label::new(t!("order-by-hand", parts = parts)).size(LabelSize::Small));
        }
        if let Err(why) = change {
            dialog = dialog.body(Label::new(why).id("order-wrong").size(LabelSize::Small).muted());
        }
        let dialog = dialog.button(cancel(t!("cancel"), cx)).button(
            Button::new("order-set", t!("order-set"))
                .primary()
                .disabled(!can)
                .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
        );
        form(dialog, Self::confirm, cx)
    }
}

/// What solving would change, and the button that pins it.
pub struct SolveDialog {
    session: Entity<Session>,
    focus: FocusHandle,
    of: Solvable,
    fresh: bool,
    choice: Entity<Select>,
    report: Option<Result<SolveReport, SharedString>>,
    asked: Option<RequestId>,
    /// The design changed after it was asked.
    outdated: bool,
    /// Pins what is shown, or fetches offers: nothing else is asked until it is done.
    doing: Option<(RequestId, Doing)>,
    /// What came of the last such request.
    note: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Pin,
    Fetch,
}

impl EventEmitter<Closed> for SolveDialog {}

const SOLVABLE: [Solvable; 3] = [Solvable::Board, Solvable::Parts, Solvable::Sheets];

impl SolveDialog {
    pub fn new(
        session: Entity<Session>,
        of: Solvable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SolveDialog {
        let options = SOLVABLE
            .iter()
            .map(|of| SelectOption::new(of.name(), order::solvable(*of)));
        let at = SOLVABLE.iter().position(|s| *s == of);
        let choice = cx.new(|cx| Select::new(options.collect(), at, cx).label(Text::of("solve-what")));
        let on_choice = cx.subscribe(&choice, |this, choice, event: &SelectEvent, cx| {
            let SelectEvent::Changed(_) = event;
            let of = choice.read(cx).selected().and_then(|at| SOLVABLE.get(at));
            this.of = of.copied().unwrap_or_default();
            this.note = None;
            this.ask(cx);
        });
        let on_session = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| {
            this.heard(event, cx)
        });
        let focus = cx.focus_handle();
        crate::kit::focus_when_shown(&focus, window, cx);
        let mut dialog = SolveDialog {
            session,
            focus,
            of,
            fresh: false,
            choice,
            report: None,
            asked: None,
            outdated: false,
            doing: None,
            note: None,
            _subscriptions: vec![on_choice, on_session],
        };
        dialog.ask(cx);
        dialog
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let query = Query::Solve {
            of: Some(self.of),
            fresh: Some(self.fresh),
        };
        self.report = None;
        self.outdated = false;
        self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
        cx.notify();
    }

    fn heard(&mut self, event: &SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Answered { id, answer } if self.asked == Some(*id) => {
                self.asked = None;
                if self.outdated {
                    return self.ask(cx);
                }
                if let QueryResult::Solve(report) = &answer.result {
                    self.report = Some(Ok((**report).clone()));
                }
            }
            SessionEvent::Replied { id, reply } if self.asked == Some(*id) => {
                let Reply::Failed { message, .. } = reply else {
                    return;
                };
                self.asked = None;
                self.report = Some(Err(said(message)));
            }
            SessionEvent::Replied { id, reply } if self.doing.is_some_and(|(of, _)| of == *id) => {
                let doing = self.doing.take().map(|(_, doing)| doing);
                match reply {
                    Reply::Failed { message, .. } => self.note = Some(said(message)),
                    _ if doing == Some(Doing::Pin) => return cx.emit(Closed),
                    Reply::Done { notes, .. } | Reply::Proposed { notes, .. } => {
                        self.note = Some(match notes.first() {
                            Some(first) => first.message.clone().into(),
                            None => t!("solve-fetched"),
                        });
                    }
                }
                self.ask(cx);
            }
            SessionEvent::Changed { .. } | SessionEvent::Contexts if self.doing.is_none() => {
                if self.asked.is_some() {
                    self.outdated = true;
                } else {
                    self.ask(cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn can_pin(&self, cx: &App) -> bool {
        let Some(Ok(report)) = &self.report else {
            return false;
        };
        self.doing.is_none()
            && !report.files.is_empty()
            && report.refused.is_none()
            && CommandId::Solve.allowed(self.session.read(cx).role())
    }

    fn act(&mut self, doing: Doing, cx: &mut Context<Self>) {
        let (command, given) = match doing {
            Doing::Pin if !self.can_pin(cx) => return,
            Doing::Pin => (
                CommandId::Solve,
                args([("of", self.of.name().into()), ("fresh", self.fresh.into())]),
            ),
            Doing::Fetch => (CommandId::FetchOffers, Args::default()),
        };
        self.note = None;
        let id = self.session.update(cx, |s, cx| s.perform(command, &given, cx));
        self.doing = id.map(|id| (id, doing));
        cx.notify();
    }

    fn list(report: &SolveReport, cx: &App) -> AnyElement {
        let t = theme(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        for result in &report.results {
            let head = t!(
                "solve-result",
                what = order::solver(&result.solver),
                changed = result.changed.len(),
                items = result.items
            );
            rows.push(Label::new(head).size(LabelSize::Strong).into_any_element());
            let changed = result.changed.iter().map(order::change);
            let open = result
                .open
                .iter()
                .map(|open| t!("solve-open", item = open.item, why = said(&open.why)));
            let lines = changed.chain(open);
            rows.extend(lines.map(|line| Label::new(line).size(LabelSize::Small).into_any_element()));
        }
        div()
            .h(gpui::px(LIST_HEIGHT))
            .child(
                ScrollArea::new("solve-list")
                    .child(div().flex().flex_col().gap(px16(t.spacing.xs)).children(rows)),
            )
            .into_any_element()
    }
}

impl Render for SolveDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gap = px16(theme(cx).spacing.sm);
        let status: SharedString = match (&self.report, self.doing) {
            (_, Some((_, Doing::Fetch))) => t!("solve-fetching"),
            (None, _) => t!("solve-running"),
            (Some(Err(why)), _) => why.clone(),
            (Some(Ok(report)), _) => match (&report.refused, report.files.is_empty()) {
                (Some(why), _) => t!("solve-refused", why = said(why)),
                (None, true) => t!("solve-as-pinned"),
                (None, false) => t!("solve-ready"),
            },
        };
        let this = cx.entity().downgrade();
        let fresh = Checkbox::new("solve-fresh", self.fresh)
            .label(t!("solve-fresh"))
            .on_change(move |state, _, cx| {
                let on = *state == CheckState::Checked;
                let _ = this.update(cx, |this, cx| {
                    this.fresh = on;
                    this.ask(cx);
                });
            });
        let choice = div()
            .flex()
            .items_center()
            .gap(gap)
            .child(div().w(gpui::px(260.)).child(self.choice.clone()))
            .child(fresh);
        let mut dialog = Dialog::new("solve", t!("solve-title"), &self.focus)
            .width(640.0)
            .description(t!("solve-help"))
            .body(choice)
            .body(Label::new(status).id("solve-status"));
        if let Some(note) = &self.note {
            dialog = dialog.body(
                Label::new(note.clone())
                    .id("solve-note")
                    .size(LabelSize::Small)
                    .muted(),
            );
        }
        if let Some(Ok(report)) = &self.report {
            dialog = dialog.body(Self::list(report, cx));
        }
        dialog = dialog.button(cancel(t!("cancel"), cx));
        if self.of == Solvable::Parts {
            let can = self.doing.is_none() && CommandId::FetchOffers.allowed(self.session.read(cx).role());
            dialog = dialog.button(
                Button::new("solve-fetch", t!("solve-fetch"))
                    .disabled(!can)
                    .on_click(cx.listener(|this, _, _, cx| this.act(Doing::Fetch, cx))),
            );
        }
        let dialog = dialog.button(
            Button::new("solve-pin", t!("solve-pin"))
                .primary()
                .disabled(!self.can_pin(cx))
                .on_click(cx.listener(|this, _, _, cx| this.act(Doing::Pin, cx))),
        );
        form(dialog, |this: &mut Self, cx| this.act(Doing::Pin, cx), cx)
    }
}

/// The packages a part can be bought in, with what there is of them.
pub struct ChooseDialog {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The part the choice is made for, and the others that get the same.
    path: String,
    paths: BTreeSet<String>,
    found: Option<Result<PartsAnswer, SharedString>>,
    asked: Option<RequestId>,
    fetching: Option<RequestId>,
    note: Option<SharedString>,
    _subscription: Subscription,
}

impl EventEmitter<Closed> for ChooseDialog {}

impl ChooseDialog {
    pub fn new(
        session: Entity<Session>,
        path: String,
        mut paths: BTreeSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ChooseDialog {
        paths.insert(path.clone());
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| {
            match event {
                SessionEvent::Answered { id, answer } if this.asked == Some(*id) => {
                    this.asked = None;
                    if let QueryResult::Parts(found) = &answer.result {
                        this.found = Some(Ok(found.clone()));
                    }
                }
                SessionEvent::Replied {
                    id,
                    reply: Reply::Failed { message, .. },
                } if this.asked == Some(*id) => {
                    this.asked = None;
                    this.found = Some(Err(said(message)));
                }
                SessionEvent::Replied { id, reply } if this.fetching == Some(*id) => {
                    this.fetching = None;
                    if let Reply::Failed { message, .. } = reply {
                        this.note = Some(said(message));
                    }
                    this.ask(cx);
                }
                SessionEvent::Changed { .. } => this.ask(cx),
                _ => return,
            }
            cx.notify();
        });
        let focus = cx.focus_handle();
        crate::kit::focus_when_shown(&focus, window, cx);
        let mut dialog = ChooseDialog {
            session,
            focus,
            path,
            paths,
            found: None,
            asked: None,
            fetching: None,
            note: None,
            _subscription: subscription,
        };
        dialog.ask(cx);
        dialog
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let query = order::packages_of(&self.path);
        self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
    }

    /// Gives the parts `param` the value `text`.
    fn set(&mut self, given: &[(&str, String)], cx: &mut Context<Self>) {
        let instances: Vec<ObjectPath> = self.paths.iter().map(|p| ObjectPath::parse(p)).collect();
        let op = |(param, value): &(&str, String)| Operation::SetArguments {
            instances: instances.clone(),
            param: (*param).to_owned(),
            value_text: value.clone(),
        };
        let ops = given.iter().map(op).collect();
        self.session.update(cx, |s, cx| s.apply(ops, cx));
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        self.fetching = self.session.update(cx, |s, cx| {
            s.perform(CommandId::FetchOffers, &Args::default(), cx)
        });
        cx.notify();
    }
}

impl Render for ChooseDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let gap = px16(t.spacing.xs);
        let can = CommandId::ChoosePart.allowed(self.session.read(cx).role());
        let mut rows: Vec<AnyElement> = Vec::new();
        let status: SharedString = match (&self.found, self.fetching) {
            (_, Some(_)) => t!("solve-fetching"),
            (None, None) => t!("similar-asking"),
            (Some(Err(why)), None) => why.clone(),
            (Some(Ok(found)), None) => {
                let packages = order::packages(found);
                for (i, choice) in packages.iter().enumerate() {
                    let package = choice.package.clone();
                    let button = Button::new(("choose-package", i), order::package_line(choice))
                        .ghost()
                        .full_width()
                        .left()
                        .disabled(!can)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set(&[("package", package.clone())], cx);
                            cx.emit(Closed);
                        }));
                    rows.push(button.into_any_element());
                }
                for (i, value) in order::values(found).enumerate() {
                    let text = value.clone();
                    let button = Button::new(("choose-value", i), t!("choose-value", value = value))
                        .full_width()
                        .left()
                        .disabled(!can)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set(&[("value", text.clone())], cx);
                        }));
                    rows.push(button.into_any_element());
                }
                match (packages.is_empty(), rows.is_empty()) {
                    (false, _) => t!("choose-packages", count = packages.len()),
                    (true, false) => t!("choose-no-value"),
                    (true, true) => t!("choose-nothing"),
                }
            }
        };
        let wants = match &self.found {
            Some(Ok(PartsAnswer {
                asked: Some(asked), ..
            })) => asked.wants.join(", "),
            _ => String::new(),
        };
        let names: Vec<&str> = self.paths.iter().map(String::as_str).collect();
        let list = div()
            .max_h(gpui::px(LIST_HEIGHT))
            .child(ScrollArea::new("choose-list").child(div().flex().flex_col().gap(gap).children(rows)));
        let mut dialog = Dialog::new(
            "choose-part",
            t!("choose-title", names = names.join(", ")),
            &self.focus,
        )
        .width(640.0)
        .description(t!("choose-help"))
        .body(
            Label::new(wants)
                .id("choose-wants")
                .size(LabelSize::Small)
                .muted(),
        )
        .body(Label::new(status).id("choose-status"));
        if let Some(note) = &self.note {
            dialog = dialog.body(
                Label::new(note.clone())
                    .id("choose-note")
                    .size(LabelSize::Small)
                    .muted(),
            );
        }
        let dialog = dialog.body(list).button(cancel(t!("cancel"), cx)).button(
            Button::new("choose-fetch", t!("solve-fetch"))
                .disabled(!can || self.fetching.is_some())
                .on_click(cx.listener(|this, _, _, cx| this.fetch(cx))),
        );
        form(dialog, |_: &mut Self, _| {}, cx)
    }
}
