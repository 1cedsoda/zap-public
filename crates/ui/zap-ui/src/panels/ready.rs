//! The panel that says whether the context can be ordered: the verdict, what blocks it and what a person should look at. A
//! row shows the part or net it is about, and its place in the source.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div,
};
use zap_protocol::ready::{ReadyCause, ReadyReason, ReadyReport};
use zap_protocol::{Query, QueryResult, Reply, RequestId};

use super::PanelEvent;
use super::rows::{Fixable, RowCursor, RowPanel, with_rows};
use crate::i18n::{Language, language, said};
use crate::kit::{
    EmptyState, IconName, Label, LabelSize, LoadingState, ScrollArea, SeverityBadge, color, px16, theme,
};
use crate::model::Selected;
use crate::model::ready::{cause, todo, why};
use crate::session::{Session, SessionEvent};
use crate::theme::Severity;

pub struct ReadyPanel {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The last answer, or why there is none.
    report: Option<Result<ReadyReport, SharedString>>,
    /// Something changed since the last answer.
    outdated: bool,
    asked: Option<RequestId>,
    cursor: RowCursor,
    _subscription: Subscription,
}

impl EventEmitter<PanelEvent> for ReadyPanel {}

impl Focusable for ReadyPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ReadyPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> ReadyPanel {
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| {
            match event {
                SessionEvent::Joined
                | SessionEvent::Synced
                | SessionEvent::Changed { .. }
                | SessionEvent::Contexts
                | SessionEvent::Modules => this.outdated = true,
                SessionEvent::Answered { id, answer } if this.asked == Some(*id) => {
                    this.asked = None;
                    if let QueryResult::Ready(report) = &answer.result {
                        this.report = Some(Ok((**report).clone()));
                    }
                }
                SessionEvent::Replied {
                    id,
                    reply: Reply::Failed { message, .. },
                } if this.asked == Some(*id) => {
                    this.asked = None;
                    this.report = Some(Err(said(message)));
                }
                SessionEvent::Language | SessionEvent::Headlines | SessionEvent::Closed => {}
                _ => return,
            }
            cx.notify();
        });
        ReadyPanel {
            session,
            focus: cx.focus_handle().tab_stop(true),
            report: None,
            outdated: true,
            asked: None,
            cursor: RowCursor::default(),
            _subscription: subscription,
        }
    }

    /// Asks again. Only while the panel is seen.
    fn read(&mut self, cx: &mut Context<Self>) {
        if self.outdated && self.asked.is_none() {
            self.asked = self
                .session
                .update(cx, |s, cx| s.query(Query::Ready { context: None }, cx));
            self.outdated = self.asked.is_none();
        }
    }

    fn reason(&self, row: usize) -> Option<&ReadyReason> {
        let report = self.report.as_ref()?.as_ref().ok()?;
        report.blocks.iter().chain(&report.looks).nth(row)
    }

    fn head(report: &ReadyReport, cx: &App) -> AnyElement {
        let t = theme(cx);
        let (severity, verdict) = match (report.ready, report.checking) {
            (true, _) => (Severity::Success, t!("ready-yes")),
            (false, true) if report.blocks.is_empty() => (Severity::Info, t!("ready-checking")),
            (false, _) => (Severity::Error, t!("ready-no")),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px16(t.spacing.sm))
            .px(px16(t.spacing.md))
            .py(px16(t.spacing.sm))
            .child(Label::new(report.context.clone()).size(LabelSize::Strong))
            .child(SeverityBadge::new(severity).label(verdict))
            .into_any_element()
    }

    fn title(text: SharedString, cx: &App) -> AnyElement {
        let t = theme(cx);
        div()
            .px(px16(t.spacing.md))
            .pt(px16(t.spacing.md))
            .pb(px16(t.spacing.xs))
            .border_b_1()
            .border_color(color(t.colors.border))
            .child(Label::new(text).size(LabelSize::Small).muted())
            .into_any_element()
    }

    fn row(
        &self,
        row: usize,
        reason: &ReadyReason,
        (cursor, moved, count): (Option<usize>, bool, usize),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        let on_row = cursor == Some(row);
        let severity = match reason.cause {
            ReadyCause::Look => Severity::Warning,
            _ => Severity::Error,
        };
        // The messages are English; elsewhere the headline of the code says what they are about.
        let headline = match language() {
            Language::English => None,
            _ => self
                .session
                .read(cx)
                .headlines()
                .get(&reason.finding.code)
                .cloned(),
        };
        let title: SharedString = headline.map_or_else(|| cause(reason.cause), Into::into);
        let (why, todo) = (why(reason), todo(reason));
        let text = self.session.read(cx).text_fix(&reason.finding);
        let text = text.filter(|_| !self.outdated);
        div()
            .id(("ready-reason", row))
            .role(gpui::Role::ListBoxOption)
            .aria_label(format!("{}: {title}: {}", reason.what, reason.finding.message))
            .aria_description(format!("{why} {todo}"))
            .aria_selected(on_row)
            .aria_position_in_set(row + 1)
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
                    .child(SeverityBadge::new(severity).label(title))
                    .child(
                        Label::new(reason.finding.code.clone())
                            .size(LabelSize::Small)
                            .muted()
                            .truncate(),
                    ),
            )
            .child(Label::new(reason.what.clone()).size(LabelSize::Strong))
            .child(Label::new(reason.finding.message.clone()))
            .child(Label::new(why).size(LabelSize::Small).muted())
            .child(Label::new(t!("ready-do", todo = todo)).size(LabelSize::Small))
            .children(super::fixes(row, &reason.fixes, text.as_ref(), cx))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.act(row, window, cx)))
            .into_any_element()
    }

    fn list(&mut self, report: &ReadyReport, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let blocking = report.blocks.len();
        let count = blocking + report.looks.len();
        let (cursor, moved) = self.cursor.shown(count);
        let at = (cursor.filter(|_| self.focus.is_focused(window)), moved, count);
        let mut content = vec![Self::head(report, cx)];
        if count == 0 && report.ready {
            content.push(
                EmptyState::new(IconName::CircleCheck, t!("ready-yes"))
                    .hint(t!("ready-yes-hint"))
                    .into_any_element(),
            );
        }
        if blocking > 0 {
            content.push(Self::title(t!("ready-blocks", count = blocking), cx));
        }
        for (i, reason) in report.blocks.iter().enumerate() {
            content.push(self.row(i, reason, at, cx));
        }
        if !report.looks.is_empty() {
            content.push(Self::title(t!("ready-looks", count = report.looks.len()), cx));
        }
        for (i, reason) in report.looks.iter().enumerate() {
            content.push(self.row(blocking + i, reason, at, cx));
        }
        ScrollArea::new("ready-scroll")
            .track_scroll(&self.cursor.scroll)
            .children(content)
            .into_any_element()
    }
}

impl RowPanel for ReadyPanel {
    fn cursor(&mut self) -> &mut RowCursor {
        &mut self.cursor
    }

    fn count(&self, _: &App) -> usize {
        match &self.report {
            Some(Ok(report)) => report.blocks.len() + report.looks.len(),
            _ => 0,
        }
    }

    /// Selects what the reason is about and shows its place in the source.
    fn act(&mut self, row: usize, _: &mut Window, cx: &mut Context<Self>) {
        self.take(row, cx);
        let location = self.reason(row).and_then(|r| r.finding.location.clone());
        if let Some(location) = location {
            let (line, column) = location.start.map_or((0, 0), |s| (s.line, s.column));
            let file = location.file;
            cx.emit(PanelEvent::Reveal { file, line, column });
        }
    }
}

impl Fixable for ReadyPanel {
    fn take(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(reason) = self.reason(row) else { return };
        let is_net = reason.cause == ReadyCause::Open;
        let path = reason.finding.path.clone();
        self.cursor.take(row);
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            let selected = match is_net {
                true => Selected::Net(path),
                false => Selected::Instance(path),
            };
            self.session.update(cx, |s, cx| s.select(Some(selected), cx));
        }
        cx.notify();
    }
}

impl Render for ReadyPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.outdated && self.asked.is_none() {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.read(cx)));
        }
        let content = match self.report.clone() {
            None => LoadingState::new(t!("ready-checking")).into_any_element(),
            Some(Err(why)) => EmptyState::new(IconName::CircleAlert, t!("ready-none"))
                .hint(why)
                .into_any_element(),
            Some(Ok(report)) => self.list(&report, window, cx),
        };
        let panel = div()
            .id("ready")
            .role(gpui::Role::ListBox)
            .aria_label(t!("panel-ready"))
            .aria_description(t!("findings-help"));
        with_rows(self, panel, window, cx)
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(content))
    }
}
