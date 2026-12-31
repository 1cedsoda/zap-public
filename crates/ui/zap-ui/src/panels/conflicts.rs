//! The conflict view of the centre: the merge Git left open, statement by statement, with the choice for each. What
//! is settled is written and staged by the session; the commit is made with Git.

use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_base::input::{InputAccessibility, InputEvent, Textarea, TextareaState};
use zap_protocol::{MergeChoice, MergeConflict, Reply, RequestId, Role};

use super::rows::{RowCursor, RowPanel, with_rows};
use crate::kit::{
    Button, ButtonSize, EmptyState, IconName, Label, LabelSize, ScrollArea, SeverityBadge, color, px16,
    reveal, text_style, theme,
};
use crate::model::vcs::{Settling, conflicts_label, place};
use crate::session::{Session, SessionEvent};
use crate::theme::Severity;

/// Around the text of a conflict that is edited: escape goes back to the rows (`rows::bind_keys`).
pub(super) const TEXT_CONTEXT: &str = "ZapMergeText";
/// The most lines an edited text shows without scrolling.
const TEXT_LINES: usize = 12;

pub struct ConflictsView {
    session: Entity<Session>,
    focus: FocusHandle,
    cursor: RowCursor,
    settling: Settling,
    /// The texts being edited, by conflict.
    texts: BTreeMap<usize, (Entity<TextareaState>, Subscription)>,
    /// The request that settles the merge, while it is under way.
    asked: Option<RequestId>,
    /// The last merge was settled here.
    settled: bool,
    _subscription: Subscription,
}

impl Focusable for ConflictsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ConflictsView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> ConflictsView {
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Vcs => this.refresh(cx),
            SessionEvent::Joined | SessionEvent::Closed => cx.notify(),
            SessionEvent::Replied { id, reply } if this.asked == Some(*id) => {
                this.asked = None;
                this.settled = matches!(reply, Reply::Done { .. });
                cx.notify();
            }
            _ => {}
        });
        let mut view = ConflictsView {
            session,
            focus: cx.focus_handle().tab_stop(true),
            cursor: RowCursor::default(),
            settling: Settling::default(),
            texts: BTreeMap::new(),
            asked: None,
            settled: false,
            _subscription: subscription,
        };
        view.refresh(cx);
        view
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let vcs = self.session.read(cx).client().replica().vcs.as_ref();
        let merge = vcs.and_then(|v| v.merge.as_ref());
        if self.settling.follow(merge) {
            // The numbers mean other conflicts now; the texts themselves stay as choices.
            self.texts.clear();
            if self.settling.merge().is_some() {
                self.settled = false;
            }
        }
        cx.notify();
    }

    fn choose(&mut self, at: usize, choice: MergeChoice, cx: &mut Context<Self>) {
        self.cursor.take(at);
        self.texts.remove(&at);
        self.settling.choose(at, choice);
        cx.notify();
    }

    /// Opens the text of the conflict for editing, starting from what is chosen.
    fn edit(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conflict) = self.settling.conflicts().get(at) else {
            return;
        };
        self.cursor.take(at);
        let name = t!("merge-text-for", what = place(conflict).0);
        let draft = self.settling.draft(at);
        self.settling
            .choose(at, MergeChoice::Text { text: draft.clone() });
        let text = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).default_value(draft);
            state.set_accessibility(
                InputAccessibility::new(Some(gpui::Role::MultilineTextInput)).with_label(Some(name)),
            );
            state
        });
        let changed = cx.subscribe(&text, move |this, text, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = text.read(cx).value().to_string();
                this.settling.choose(at, MergeChoice::Text { text });
                cx.notify();
            }
        });
        text.read(cx).focus_handle(cx).focus(window, cx);
        self.texts.insert(at, (text, changed));
        cx.notify();
    }

    fn resolve(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_some() || !self.may_write(cx) {
            return;
        }
        if let Some((merge, choices)) = self.settling.answer() {
            self.asked = self.session.update(cx, |s, cx| s.resolve(merge, choices, cx));
            cx.notify();
        }
    }

    fn may_write(&self, cx: &App) -> bool {
        self.session.read(cx).role() == Role::Writer
    }

    /// The letters of the choices, while the rows have the keyboard.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if !self.focus.is_focused(window) || key.modifiers.modified() || !self.may_write(cx) {
            return;
        }
        let (Some(row), _) = self.cursor.shown(self.settling.conflicts().len()) else {
            return;
        };
        match key.key.as_str() {
            "o" => self.choose(row, MergeChoice::Ours, cx),
            "t" => self.choose(row, MergeChoice::Theirs, cx),
            "b" => self.choose(row, MergeChoice::Both, cx),
            "e" => {
                // The key itself must not be typed into the text that has the focus now.
                window.prevent_default();
                self.edit(row, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// One version of a conflict; the chosen one is framed.
    fn version(&self, title: SharedString, text: Option<&str>, chosen: bool, cx: &App) -> AnyElement {
        let t = theme(cx);
        let shown = text.map(|text| text.trim_end_matches('\n').to_owned());
        let missing = shown.is_none();
        let frame = if chosen { t.colors.accent } else { t.colors.border };
        div()
            .flex_1()
            .min_w(px(140.))
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xxs))
            .child(Label::new(title).size(LabelSize::Small).muted())
            .child(
                text_style(div(), t.text.mono)
                    .px(px16(t.spacing.sm))
                    .py(px16(t.spacing.xs))
                    .rounded(px16(t.radii.md))
                    .border_1()
                    .border_color(color(frame))
                    .bg(color(t.colors.sunken))
                    .when(!missing, |d| d.font_family(t.text.mono_family))
                    .text_color(color(if missing {
                        t.colors.text_muted
                    } else {
                        t.colors.text
                    }))
                    .child(shown.unwrap_or_else(|| t!("merge-absent").into())),
            )
            .into_any_element()
    }

    fn row(
        &self,
        at: usize,
        conflict: &MergeConflict,
        cursor: Option<usize>,
        moved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        let choice = self.settling.choice(at);
        let (what, file) = place(conflict);
        let on_row = cursor == Some(at);
        let writes = self.may_write(cx) && self.asked.is_none();
        let button = |id: &'static str, label: SharedString, keys: &'static str, chosen: bool| {
            Button::new((id, at), label.clone())
                .size(ButtonSize::Small)
                .name(format!("{label}: {what}"))
                .keys(keys)
                .selected(chosen)
                .disabled(!writes)
                // The letters on the row do the same.
                .skip_tab()
        };
        let chosen = match choice {
            None => t!("merge-undecided"),
            Some(MergeChoice::Ours) => t!("merge-chosen-ours"),
            Some(MergeChoice::Theirs) => t!("merge-chosen-theirs"),
            Some(MergeChoice::Both) => t!("merge-chosen-both"),
            Some(MergeChoice::Text { .. }) => t!("merge-chosen-text"),
        };
        let is = |c: &MergeChoice| choice == Some(c);
        let (ours, theirs) = (is(&MergeChoice::Ours), is(&MergeChoice::Theirs));
        let both = is(&MergeChoice::Both);
        let edited = matches!(choice, Some(MergeChoice::Text { .. }));
        let text = self.texts.get(&at).map(|(text, _)| {
            let lines = text.read(cx).value().lines().count().clamp(2, TEXT_LINES) as f32;
            let height = f32::from(t.text.mono.line_height) * (lines + 1.);
            text_style(div(), t.text.mono)
                .key_context(TEXT_CONTEXT)
                .h(px(height))
                .px(px16(t.spacing.sm))
                .py(px16(t.spacing.xs))
                .rounded(px16(t.radii.md))
                .border_1()
                .border_color(color(t.colors.border_strong))
                .bg(color(t.colors.sunken))
                .font_family(t.text.mono_family)
                .child(Textarea::new(text))
        });
        div()
            .id(("conflict", at))
            .role(gpui::Role::ListBoxOption)
            .aria_label(t!("merge-row", what = what, file = file, chosen = chosen))
            .aria_selected(on_row)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.settling.conflicts().len())
            .relative()
            .when(on_row, |d| d.aria_active_descendant().bg(color(t.colors.hover)))
            .when(on_row && moved, |d| d.child(reveal(self.cursor.scroll.clone())))
            .flex()
            .flex_col()
            .gap(px16(t.spacing.sm))
            .px(px16(t.spacing.lg))
            .py(px16(t.spacing.md))
            .border_b_1()
            .border_color(color(t.colors.border))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .child(Label::new(what.clone()))
                    .child(Label::new(file).size(LabelSize::Small).muted())
                    .child(div().flex_1())
                    .child(button("ours", t!("merge-ours"), "o", ours).on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.choose(at, MergeChoice::Ours, cx)
                        }),
                    ))
                    .child(
                        button("theirs", t!("merge-theirs"), "t", theirs).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| this.choose(at, MergeChoice::Theirs, cx),
                        )),
                    )
                    .when(conflict.both, |d| {
                        d.child(button("both", t!("merge-both"), "b", both).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| this.choose(at, MergeChoice::Both, cx),
                        )))
                    })
                    .child(button("edit", t!("merge-edit"), "e", edited).on_click(
                        cx.listener(move |this, _: &ClickEvent, window, cx| this.edit(at, window, cx)),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px16(t.spacing.md))
                    .child(self.version(t!("merge-before"), conflict.base.as_deref(), false, cx))
                    .child(self.version(t!("merge-ours"), conflict.ours.as_deref(), ours || both, cx))
                    .child(self.version(t!("merge-theirs"), conflict.theirs.as_deref(), theirs || both, cx)),
            )
            .children(text)
            .into_any_element()
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let total = self.settling.conflicts().len();
        let decided = self.settling.decided();
        let progress = match total {
            0 => t!("merge-nothing"),
            _ => t!("merge-progress", decided = decided, total = total),
        };
        let ready = self.settling.answer().is_some() && self.asked.is_none() && self.may_write(cx);
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px16(t.spacing.md))
            .px(px16(t.spacing.lg))
            .py(px16(t.spacing.sm))
            .border_b_1()
            .border_color(color(t.colors.border))
            .child(SeverityBadge::new(Severity::Error).label(conflicts_label(total)))
            .child(Label::new(progress).muted())
            .child(div().flex_1())
            .child(
                Button::new(
                    "resolve",
                    if self.asked.is_some() {
                        t!("merge-staging")
                    } else {
                        t!("merge-resolve")
                    },
                )
                .primary()
                .disabled(!ready)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.resolve(cx))),
            )
            .into_any_element()
    }
}

impl RowPanel for ConflictsView {
    fn cursor(&mut self) -> &mut RowCursor {
        &mut self.cursor
    }

    fn count(&self, _: &App) -> usize {
        self.settling.conflicts().len()
    }

    /// Enter goes from ours to theirs and back.
    fn act(&mut self, row: usize, _: &mut Window, cx: &mut Context<Self>) {
        if self.may_write(cx) && self.asked.is_none() {
            let next = match self.settling.choice(row) {
                Some(MergeChoice::Ours) => MergeChoice::Theirs,
                _ => MergeChoice::Ours,
            };
            self.choose(row, next, cx);
        }
    }
}

impl Render for ConflictsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let count = self.settling.conflicts().len();
        let (cursor, moved) = self.cursor.shown(count);
        let cursor = cursor.filter(|_| self.focus.is_focused(window));
        let others = self
            .settling
            .merge()
            .map(|m| m.others.clone())
            .unwrap_or_default();
        let content = if self.settling.merge().is_none() {
            let hint = if self.settled {
                t!("merge-settled")
            } else {
                t!("merge-none-hint")
            };
            EmptyState::new(IconName::CircleCheck, t!("merge-none"))
                .hint(hint)
                .into_any_element()
        } else {
            let conflicts = self.settling.conflicts().to_vec();
            let rows: Vec<AnyElement> = conflicts
                .iter()
                .enumerate()
                .map(|(at, conflict)| self.row(at, conflict, cursor, moved, cx))
                .collect();
            let others = (!others.is_empty()).then(|| {
                div()
                    .px(px16(t.spacing.lg))
                    .py(px16(t.spacing.md))
                    .flex()
                    .flex_col()
                    .gap(px16(t.spacing.xs))
                    .child(Label::new(t!("merge-others")).muted())
                    .children(others.into_iter().map(Label::new))
            });
            ScrollArea::new("conflicts-scroll")
                .track_scroll(&self.cursor.scroll)
                .children(rows)
                .children(others)
                .into_any_element()
        };
        let header = self.settling.merge().is_some().then(|| self.header(cx));
        let panel = div()
            .id("conflicts")
            .role(gpui::Role::ListBox)
            .aria_label(t!("merge-conflicts"))
            .aria_description(t!("merge-help"))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.key(event, window, cx)));
        with_rows(self, panel, window, cx)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.surface))
            .children(header)
            .child(div().flex_1().min_h_0().child(content))
    }
}
