//! The quote panel: what the boards of the context cost for each number of them, what makes them expensive, and where
//! every price is from. Asking for a new quote is a button: nothing else makes one.

use crate::i18n::said;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
    relative,
};
use zap_protocol::quote::{QuoteInfo, QuoteLineInfo, QuoteReport, QuoteState};
use zap_protocol::{CommandId, Query, QueryResult, RequestId, Role};

use crate::i18n::Text;
use crate::kit::{
    Button, ButtonSize, EmptyState, IconName, Label, LabelSize, LoadingState, ScrollArea, SeverityBadge,
    color, px16, theme,
};
use crate::model::quote::{compared, expensive, how, price, share, sum};
use crate::session::{Session, SessionEvent};
use crate::theme::Severity;

pub struct QuotePanel {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The last answer, or why there is none.
    report: Option<Result<QuoteReport, SharedString>>,
    /// The number of boards whose lines are shown.
    boards: Option<u64>,
    /// The design changed since the last answer.
    outdated: bool,
    asked: Option<RequestId>,
    /// A new quote is being made.
    making: Option<RequestId>,
    _subscription: Subscription,
}

impl gpui::EventEmitter<super::PanelEvent> for QuotePanel {}

impl Focusable for QuotePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl QuotePanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> QuotePanel {
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Joined
            | SessionEvent::Synced
            | SessionEvent::Changed { .. }
            | SessionEvent::Contexts => {
                this.outdated = true;
                cx.notify();
            }
            SessionEvent::Answered { id, answer } if this.asked == Some(*id) => {
                this.asked = None;
                if let QueryResult::Quote(report) = &answer.result {
                    this.report = Some(Ok((**report).clone()));
                }
                cx.notify();
            }
            SessionEvent::Replied { id, reply } => this.replied(*id, reply, cx),
            SessionEvent::Language | SessionEvent::Closed => cx.notify(),
            _ => {}
        });
        QuotePanel {
            session,
            focus: cx.focus_handle().tab_stop(true),
            report: None,
            boards: None,
            outdated: true,
            asked: None,
            making: None,
            _subscription: subscription,
        }
    }

    fn replied(&mut self, id: RequestId, reply: &zap_protocol::Reply, cx: &mut Context<Self>) {
        let failed = match reply {
            zap_protocol::Reply::Failed { message, .. } => Some(said(message)),
            _ => None,
        };
        if self.making == Some(id) {
            self.making = None;
            self.outdated = true;
        } else if self.asked == Some(id) {
            self.asked = None;
        } else {
            return;
        }
        if let Some(why) = failed {
            self.report = Some(Err(why));
            self.outdated = false;
        }
        cx.notify();
    }

    /// Reads the quote again. Only while the panel is seen: the server has to look at the whole board for it.
    fn read(&mut self, cx: &mut Context<Self>) {
        if self.outdated && self.asked.is_none() {
            self.asked = self.session.update(cx, |s, cx| s.query(Query::Quote, cx));
            self.outdated = self.asked.is_none();
        }
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        if self.making.is_none() {
            self.making = self.session.update(cx, |s, cx| s.quote(cx));
            cx.notify();
        }
    }

    fn head(&self, report: &QuoteReport, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let (severity, state) = match (report.state, report.expired) {
            (QuoteState::Current, false) => (Severity::Success, t!("quote-current")),
            (QuoteState::Current, true) => (Severity::Warning, t!("quote-expired")),
            (QuoteState::Stale, _) => (Severity::Warning, t!("quote-stale")),
            (QuoteState::Provisional, _) => (Severity::Info, t!("quote-provisional")),
        };
        let may = self.session.read(cx).role() == Role::Writer && self.making.is_none();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px16(t.spacing.sm))
            .child(Label::new(report.context.clone()).size(LabelSize::Strong))
            .child(SeverityBadge::new(severity).label(state))
            .child(div().flex_1())
            .child(
                Button::new("quote-ask", t!("quote-ask"))
                    .size(ButtonSize::Small)
                    .when(
                        report.state != QuoteState::Current || report.expired,
                        Button::primary,
                    )
                    .disabled(!may)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.make(cx))),
            )
            .into_any_element()
    }

    /// The contexts side by side, by number of boards.
    fn contexts(&self, report: &QuoteReport, cx: &App) -> AnyElement {
        let t = theme(cx);
        let (counts, rows) = compared(report);
        let mut lines = Vec::new();
        for (at, boards) in counts.iter().enumerate() {
            let cells = rows.iter().filter_map(|row| {
                let text = row.cells.get(at)?.clone()?;
                let name = Label::new(row.context.clone()).size(LabelSize::Small);
                Some(
                    div()
                        .flex()
                        .justify_between()
                        .gap(px16(t.spacing.sm))
                        .child(if row.own { name } else { name.muted() })
                        .child(Label::new(text).size(LabelSize::Small)),
                )
            });
            lines.push(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        Label::new(t!("quote-boards", count = *boards))
                            .size(LabelSize::Small)
                            .muted(),
                    )
                    .children(cells),
            );
        }
        self.section(t!("quote-compare"), cx)
            .children(lines)
            .into_any_element()
    }

    fn section(&self, title: SharedString, cx: &App) -> gpui::Div {
        let t = theme(cx);
        div()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xs))
            .pt(px16(t.spacing.sm))
            .border_t_1()
            .border_color(color(t.colors.border))
            .child(Label::new(title).size(LabelSize::Small).muted())
    }

    fn line(&self, line: &QuoteLineInfo, cx: &App) -> AnyElement {
        let t = theme(cx);
        let amount = line.price.map_or_else(|| t!("quote-no-price"), price);
        let item = match &line.unverified {
            Some(_) => format!("{} *", said(&line.item)).into(),
            None => said(&line.item),
        };
        let how = how(line);
        let amount = Label::new(amount).size(LabelSize::Small);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px16(t.spacing.sm))
                    .child(div().min_w_0().child(Label::new(item).size(LabelSize::Small)))
                    .child(div().flex_none().child(match line.missing.is_some() {
                        true => amount.color(t.severity(Severity::Error).fg),
                        false => amount,
                    })),
            )
            .when(!how.is_empty(), |d| {
                d.child(Label::new(how).size(LabelSize::Small).muted())
            })
            .into_any_element()
    }

    fn quote(&self, quote: &QuoteInfo, cx: &App) -> Vec<AnyElement> {
        let t = theme(cx);
        let mut out = vec![
            div()
                .flex()
                .flex_col()
                .child(Label::new(sum(quote.total, quote.unpriced)).size(LabelSize::Strong))
                .child(
                    Label::new(match quote.on_panel {
                        None => t!("quote-per-board", price = price(quote.per_board)),
                        Some(n) => t!("quote-per-panel", price = price(quote.per_board), count = n),
                    })
                    .size(LabelSize::Small)
                    .muted(),
                )
                .into_any_element(),
        ];
        let dear = expensive(quote);
        if !dear.is_empty() {
            let rows = dear.into_iter().map(|line| {
                let advice = said(line.advice.as_deref().unwrap_or_default());
                let amount = line.price.map_or_else(|| t!("quote-no-price"), price);
                div()
                    .flex()
                    .flex_col()
                    .child(Label::new(format!("{}: {amount}", said(&line.item))).size(LabelSize::Small))
                    .child(Label::new(advice).size(LabelSize::Small).muted())
            });
            out.push(
                self.section(t!("quote-expensive"), cx)
                    .children(rows)
                    .into_any_element(),
            );
        }
        for stage in &quote.stages {
            let own = quote.lines.iter().filter(|l| l.stage == stage.stage);
            let bar = div().h(px16(4)).w_full().bg(color(t.colors.sunken)).child(
                div()
                    .h_full()
                    .w(relative(share(stage.price, quote.total)))
                    .bg(color(t.colors.accent)),
            );
            out.push(
                self.section(format!("{} · {}", stage.stage, stage.by).into(), cx)
                    .child(Label::new(price(stage.price)))
                    .child(bar)
                    .children(own.map(|line| self.line(line, cx)))
                    .into_any_element(),
            );
        }
        let small = |text: String| Label::new(text).size(LabelSize::Small);
        let mut notes: Vec<Label> = quote
            .assumptions
            .iter()
            .map(|a| small(said(a).to_string()))
            .collect();
        let mut told: Vec<&str> = Vec::new();
        for why in quote.lines.iter().filter_map(|l| l.unverified.as_deref()) {
            if !told.contains(&why) {
                told.push(why);
                notes.push(small(format!("* {}", said(why))));
            }
        }
        if !notes.is_empty() {
            out.push(
                self.section(t!("quote-assumed"), cx)
                    .children(notes)
                    .into_any_element(),
            );
        }
        let mut sources: Vec<&str> = Vec::new();
        for source in quote
            .lines
            .iter()
            .map(|l| l.source.as_str())
            .filter(|s| s.contains("://"))
        {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
        let until = quote
            .valid_until
            .as_ref()
            .map(|day| Label::new(t!("quote-valid", day = day)).size(LabelSize::Small));
        if !sources.is_empty() || until.is_some() {
            out.push(
                self.section(t!("quote-sources"), cx)
                    .children(sources.into_iter().map(|s| small(s.to_owned()).muted()))
                    .children(until)
                    .into_any_element(),
            );
        }
        out
    }

    fn report(&self, report: &QuoteReport, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let mut content = vec![self.head(report, cx)];
        if report.quotes.is_empty() {
            content.push(
                EmptyState::new(IconName::Tag, t!("quote-no-stages"))
                    .hint(t!("quote-no-stages-hint"))
                    .action(
                        Button::new(
                            "quote-order",
                            crate::model::commands::menu_title(CommandId::SetOrder),
                        )
                        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                            cx.emit(super::PanelEvent::Run(CommandId::SetOrder, Default::default()));
                        })),
                    )
                    .into_any_element(),
            );
        }
        let shown = report.quotes.iter().find(|q| Some(q.boards) == self.boards);
        if let Some(quote) = shown.or(report.quotes.first()) {
            let choices = report.quotes.iter().map(|q| {
                let boards = q.boards;
                Button::new(("quote-boards", boards), t!("quote-boards", count = boards))
                    .size(ButtonSize::Small)
                    .selected(boards == quote.boards)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.boards = Some(boards);
                        cx.notify();
                    }))
            });
            content.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px16(t.spacing.xs))
                    .children(choices.collect::<Vec<_>>())
                    .into_any_element(),
            );
            content.extend(self.quote(quote, cx));
        }
        if !report.others.is_empty() {
            content.push(self.contexts(report, cx));
        }
        ScrollArea::new("quote-scroll")
            .children(content.into_iter().map(|part| {
                div()
                    .px(px16(t.spacing.md))
                    .py(px16(t.spacing.xs))
                    .child(part)
                    .into_any_element()
            }))
            .into_any_element()
    }
}

impl Render for QuotePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.outdated && self.asked.is_none() {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.read(cx)));
        }
        let content = match self.report.clone() {
            None => LoadingState::new(t!("quote-reading")).into_any_element(),
            Some(Err(why)) => EmptyState::new(IconName::Tag, t!("quote-none"))
                .hint(why)
                .into_any_element(),
            Some(Ok(report)) => self.report(&report, cx),
        };
        div()
            .id("quote")
            .role(gpui::Role::Group)
            .aria_label(Text::of("panel-quote").shown())
            .track_focus(&self.focus)
            .size_full()
            .child(content)
    }
}
