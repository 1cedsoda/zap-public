//! "Find similar" and "edit together": which parts are alike in what the person ticks, where each has the chosen
//! parameter from, and one value for all of them. The server finds the parts and writes the value (`query.similar`,
//! `design.edit_parts`); this only asks.

use std::collections::BTreeSet;

use crate::editing::{CONTEXT, ConfirmDialog};
use crate::i18n::Text;
use crate::kit::{
    Button, CheckState, Checkbox, Dialog, InputEvent, Label, LabelSize, Select, SelectEvent, SelectOption,
    TextInput, px16, theme,
};
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div,
};
use zap_protocol::RequestId;
use zap_protocol::command::CommandId;
use zap_protocol::query::{Query, QueryResult, SimilarPart, WrittenBy};
use zap_protocol::registry::Args;

use crate::session::{Session, SessionEvent};

/// How many parts the dialog lists by name.
const SHOWN: usize = 10;

/// What the dialog starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// The parts that are like this one.
    Like(String),
    /// These parts.
    Parts(BTreeSet<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimilarEvent {
    /// Select these parts in the canvases.
    Select(BTreeSet<String>),
    Close,
}

/// In what parts can be alike, as `query.similar` calls it.
const KINDS: [&str; 5] = ["component", "value", "footprint", "meaning", "module"];

pub struct SimilarDialog {
    session: Entity<Session>,
    focus: FocusHandle,
    start: Start,
    same: BTreeSet<&'static str>,
    parts: Vec<SimilarPart>,
    asked: Option<RequestId>,
    /// The parameters all the parts have, in the order of the choice.
    params: Vec<String>,
    param: Entity<Select>,
    value: Entity<TextInput>,
    /// The parameter whose value the field was last filled with.
    filled: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SimilarEvent> for SimilarDialog {}

impl SimilarDialog {
    pub fn new(
        session: Entity<Session>,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SimilarDialog {
        let param = cx.new(|cx| Select::new(Vec::new(), None, cx).label(Text::of("similar-param")));
        let value = cx.new(|cx| TextInput::new(window, cx).label(Text::of("similar-value"), cx));
        let on_param = cx.subscribe(&param, |this, _, event: &SelectEvent, cx| {
            let SelectEvent::Changed(_) = event;
            this.ask(cx);
        });
        let on_value = cx.subscribe(&value, |_, _, event: &InputEvent, cx| {
            if *event == InputEvent::Changed {
                cx.notify();
            }
        });
        let on_session = cx.subscribe_in(&session, window, |this, _, event: &SessionEvent, window, cx| {
            if let SessionEvent::Answered { id, answer } = event
                && Some(*id) == this.asked
                && let QueryResult::Similar(parts) = &answer.result
            {
                this.asked = None;
                this.answered(parts, window, cx);
            }
        });
        let focus = cx.focus_handle();
        crate::kit::focus_when_shown(&value.read(cx).focus_handle(cx), window, cx);
        let mut dialog = SimilarDialog {
            session,
            focus,
            start,
            same: ["component", "value", "footprint"].into(),
            parts: Vec::new(),
            asked: None,
            params: Vec::new(),
            param,
            value,
            filled: None,
            _subscriptions: vec![on_param, on_value, on_session],
        };
        dialog.ask(cx);
        dialog
    }

    fn chosen(&self, cx: &gpui::App) -> Option<String> {
        self.params.get(self.param.read(cx).selected()?).cloned()
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let (like, same) = match &self.start {
            Start::Like(path) => {
                let same = self.same.iter().map(|s| (*s).to_owned()).collect();
                (Some(path.clone()), Some(same))
            }
            Start::Parts(_) => (None, None),
        };
        let query = Query::Similar {
            like,
            same,
            component: None,
            params: None,
            meaning: None,
            footprint: None,
            prefix: None,
            param: Some(self.chosen(cx).unwrap_or_else(|| "value".to_owned())),
        };
        self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
        cx.notify();
    }

    fn answered(&mut self, parts: &[SimilarPart], window: &mut Window, cx: &mut Context<Self>) {
        self.parts = parts.to_vec();
        if let Start::Parts(paths) = &self.start {
            self.parts.retain(|p| paths.contains(&p.path));
        }
        let before = self.chosen(cx);
        self.params = common(&self.parts);
        let wanted = before.clone().unwrap_or_else(|| "value".to_owned());
        let at = self.params.iter().position(|p| *p == wanted);
        let at = at.or(if self.params.is_empty() { None } else { Some(0) });
        let options = self
            .params
            .iter()
            .map(|p| SelectOption::new(p.clone(), p.clone()));
        let options = options.collect();
        self.param.update(cx, |s, cx| s.set_options(options, at, cx));
        let chosen = self.chosen(cx);
        // The value of the first part is where an edit starts; what was typed for this parameter stays.
        if chosen != self.filled {
            let first = self.parts.first();
            let text = chosen.as_ref().and_then(|p| first?.params.get(p));
            let text = text.cloned().unwrap_or_default();
            self.value.update(cx, |i, cx| i.set_text(text, window, cx));
            self.filled.clone_from(&chosen);
        }
        // The answer was about another parameter than the one the choice fell back to.
        if chosen.is_some_and(|c| c != wanted) {
            self.ask(cx);
        }
        cx.notify();
    }

    fn toggle(&mut self, kind: &'static str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.same.insert(kind);
        } else {
            self.same.remove(kind);
        }
        self.ask(cx);
    }

    fn paths(&self) -> BTreeSet<String> {
        self.parts.iter().map(|p| p.path.clone()).collect()
    }

    /// The parts whose value an edit writes.
    fn editable(&self) -> usize {
        let written = self.parts.iter().filter_map(|p| p.written.as_ref());
        written.filter(|w| w.by.is_editable()).count()
    }

    fn kept(&self, by: WrittenBy) -> usize {
        let written = self.parts.iter().filter_map(|p| p.written.as_ref());
        written.filter(|w| w.by == by).count()
    }

    fn can_edit(&self, cx: &gpui::App) -> bool {
        self.asked.is_none()
            && self.editable() > 0
            && CommandId::EditParts.allowed(self.session.read(cx).role())
            && !self.value.read(cx).text(cx).trim().is_empty()
    }

    /// Sends the value for every part of the list; the reply says what stays as it is.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(param) = self.chosen(cx).filter(|_| self.can_edit(cx)) else {
            return;
        };
        let value = self.value.read(cx).text(cx).trim().to_owned();
        let paths: Vec<String> = self.paths().into_iter().collect();
        let args: Args = [
            ("paths".to_owned(), paths.into()),
            ("param".to_owned(), param.into()),
            ("value".to_owned(), value.into()),
        ]
        .into();
        self.session
            .update(cx, |s, cx| s.perform(CommandId::EditParts, &args, cx));
        cx.emit(SimilarEvent::Close);
    }

    fn row(part: &SimilarPart, param: Option<&str>) -> SharedString {
        let value = param.and_then(|p| part.params.get(p)).map_or("", String::as_str);
        let row = format!("{}  ·  {}  ·  {value}", part.reference, part.path);
        match part.written.as_ref().map(|w| w.by) {
            Some(WrittenBy::Default) => format!("{row}  ·  {}", t!("similar-from-default")).into(),
            Some(WrittenBy::Computed) => format!("{row}  ·  {}", t!("similar-computed")).into(),
            _ => row.into(),
        }
    }
}

/// The parameters that every part has, `value` and `package` first.
fn common(parts: &[SimilarPart]) -> Vec<String> {
    let mut all = parts
        .iter()
        .map(|p| p.params.keys().cloned().collect::<BTreeSet<_>>());
    let first = all.next().unwrap_or_default();
    let both = all.fold(first, |a, b| a.intersection(&b).cloned().collect());
    let mut out: Vec<String> = both.into_iter().collect();
    let rank = |p: &String| match p.as_str() {
        "value" => 0,
        "package" => 1,
        _ => 2,
    };
    out.sort_by_key(rank);
    out
}

impl Render for SimilarDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let gap = px16(t.spacing.sm);
        let param = self.chosen(cx);
        let (title, help) = match &self.start {
            Start::Like(path) => (t!("similar-title"), t!("similar-help", name = path)),
            Start::Parts(_) => (t!("similar-title-parts"), t!("similar-help-parts")),
        };
        let kinds = matches!(self.start, Start::Like(_)).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px16(t.spacing.md))
                .children(KINDS.map(|kind| {
                    let this = cx.entity().downgrade();
                    let label = match kind {
                        "component" => t!("similar-same-component"),
                        "value" => t!("similar-same-value"),
                        "footprint" => t!("similar-same-footprint"),
                        "meaning" => t!("similar-same-meaning"),
                        _ => t!("similar-same-module"),
                    };
                    Checkbox::new(kind, self.same.contains(kind))
                        .label(label)
                        .on_change(move |state, _, cx| {
                            let on = *state == CheckState::Checked;
                            let _ = this.update(cx, |this, cx| this.toggle(kind, on, cx));
                        })
                }))
        });
        let mut rows: Vec<SharedString> = Vec::new();
        rows.extend(
            self.parts
                .iter()
                .take(SHOWN)
                .map(|p| Self::row(p, param.as_deref())),
        );
        if self.parts.len() > SHOWN {
            rows.push(t!("similar-more", count = self.parts.len() - SHOWN));
        }
        let list = div().flex().flex_col().gap(px16(t.spacing.xs)).children(
            rows.into_iter()
                .enumerate()
                .map(|(i, row)| Label::new(row).id(("similar", i)).size(LabelSize::Small)),
        );
        let (defaults, computed) = (self.kept(WrittenBy::Default), self.kept(WrittenBy::Computed));
        let stays = (defaults + computed > 0).then(|| {
            let text = t!("similar-stays", defaults = defaults, computed = computed);
            Label::new(text)
                .id("similar-stays")
                .size(LabelSize::Small)
                .muted()
        });
        let edit = div()
            .flex()
            .items_center()
            .gap(gap)
            .child(div().w(gpui::px(150.)).child(self.param.clone()))
            .child(div().flex_1().child(self.value.clone()));
        let count = match self.asked {
            Some(_) => t!("similar-asking"),
            None => t!("similar-count", count = self.parts.len()),
        };
        let this = cx.entity().downgrade();
        let (close, select) = (this.clone(), this.clone());
        let mut dialog = Dialog::new("similar", title, &self.focus)
            .width(580.0)
            .description(help);
        if let Some(kinds) = kinds {
            dialog = dialog.body(kinds);
        }
        dialog = dialog
            .body(Label::new(count).id("similar-count"))
            .body(list)
            .body(edit);
        if let Some(stays) = stays {
            dialog = dialog.body(stays);
        }
        let dialog = dialog
            .button(
                Button::new("similar-cancel", t!("cancel")).on_click(move |_, _, cx| {
                    let _ = close.update(cx, |_, cx| cx.emit(SimilarEvent::Close));
                }),
            )
            .button(
                Button::new("similar-select", t!("similar-select"))
                    .disabled(self.parts.is_empty())
                    .on_click(move |_, _, cx| {
                        let _ = select.update(cx, |this, cx| cx.emit(SimilarEvent::Select(this.paths())));
                    }),
            )
            .button(
                Button::new("similar-edit", t!("similar-edit", count = self.editable()))
                    .primary()
                    .disabled(!self.can_edit(cx))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            )
            .on_close(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(SimilarEvent::Close));
            });
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &ConfirmDialog, _, cx| this.confirm(cx)))
            .child(dialog)
    }
}
