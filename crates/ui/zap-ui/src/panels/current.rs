//! The currents panel: of each net the current the design states, what is lost on the way to the pins and which copper
//! gets warmest. Its buttons color the copper of the board by drop or by density.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
};
use zap_protocol::current::{CurrentPiece, CurrentReport, NetCurrentInfo};
use zap_protocol::{Query, QueryResult, Reply, RequestId};

use crate::i18n::{Text, said};
use crate::kit::{
    Button, ButtonSize, EmptyState, IconName, Label, LabelSize, LoadingState, ScrollArea, SeverityBadge,
    color, px16, theme,
};
use crate::model::Selected;
use crate::model::current::{CurrentMap, Measure, amperes, conductor, volts, worst};
use crate::session::{Session, SessionEvent};
use crate::theme::Severity;

/// Conductors listed of the net that is open.
const LISTED: usize = 8;

pub struct CurrentPanel {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The last answer, or why there is none.
    report: Option<Result<CurrentReport, SharedString>>,
    pieces: Rc<Vec<CurrentPiece>>,
    /// The net whose pins and copper are listed, and which alone is colored.
    net: Option<String>,
    measure: Option<Measure>,
    /// Something changed since the last answer.
    outdated: bool,
    /// The answer is about an earlier design: the copper is still being looked at.
    behind: bool,
    asked: Option<RequestId>,
    _subscription: Subscription,
}

impl Focusable for CurrentPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CurrentPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> CurrentPanel {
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
                if let QueryResult::Currents(report) = &answer.result {
                    let mut report = (**report).clone();
                    this.behind = !answer.current;
                    this.pieces = Rc::new(std::mem::take(&mut report.map));
                    this.report = Some(Ok(report));
                    this.draw(cx);
                }
                cx.notify();
            }
            SessionEvent::Replied { id, reply } if this.asked == Some(*id) => {
                this.asked = None;
                if let Reply::Failed { message, .. } = reply {
                    this.report = Some(Err(said(message)));
                }
                cx.notify();
            }
            SessionEvent::Language | SessionEvent::Closed => cx.notify(),
            _ => {}
        });
        CurrentPanel {
            session,
            focus: cx.focus_handle().tab_stop(true),
            report: None,
            pieces: Rc::default(),
            net: None,
            measure: None,
            outdated: true,
            behind: false,
            asked: None,
            _subscription: subscription,
        }
    }

    /// Asks again. Only while the panel is seen.
    fn read(&mut self, cx: &mut Context<Self>) {
        if self.outdated && self.asked.is_none() {
            let map = Some(self.measure.is_some());
            let query = Query::Currents { net: None, map };
            self.asked = self.session.update(cx, |s, cx| s.query(query, cx));
            self.outdated = self.asked.is_none();
        }
    }

    /// Colors the board as the buttons and the open net say.
    fn draw(&mut self, cx: &mut Context<Self>) {
        let map = self.measure.map(|measure| {
            let pieces = match &self.net {
                None => Rc::clone(&self.pieces),
                Some(net) => Rc::new(self.pieces.iter().filter(|p| p.net == *net).cloned().collect()),
            };
            CurrentMap::new(measure, pieces)
        });
        self.session.update(cx, |s, cx| s.set_currents(map, cx));
    }

    fn color_by(&mut self, measure: Option<Measure>, cx: &mut Context<Self>) {
        self.measure = measure;
        // The pieces are asked for with the first look at them.
        self.outdated |= measure.is_some() && self.pieces.is_empty();
        self.draw(cx);
        cx.notify();
    }

    fn open(&mut self, net: &str, cx: &mut Context<Self>) {
        self.net = (self.net.as_deref() != Some(net)).then(|| net.to_owned());
        let selected = self.net.clone().map(Selected::Net);
        self.session.update(cx, |s, cx| s.select(selected, cx));
        self.draw(cx);
        cx.notify();
    }

    fn head(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let choices = [
            ("current-off", t!("current-off"), None),
            ("current-by-drop", t!("current-drop"), Some(Measure::Drop)),
            (
                "current-by-density",
                t!("current-density"),
                Some(Measure::Density),
            ),
        ];
        let buttons = choices.map(|(id, title, measure)| {
            Button::new(id, title)
                .size(ButtonSize::Small)
                .selected(self.measure == measure)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.color_by(measure, cx)))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px16(t.spacing.xs))
            .child(Label::new(t!("current-show")).size(LabelSize::Small).muted())
            .children(buttons)
            .when(self.behind, |d| {
                d.child(Label::new(t!("current-behind")).size(LabelSize::Small).muted())
            })
            .into_any_element()
    }

    fn pair(
        &self,
        name: impl Into<SharedString>,
        value: SharedString,
        severity: Option<Severity>,
        cx: &App,
    ) -> AnyElement {
        let t = theme(cx);
        let value = Label::new(value).size(LabelSize::Small);
        div()
            .flex()
            .justify_between()
            .gap(px16(t.spacing.sm))
            .child(
                div()
                    .min_w_0()
                    .child(Label::new(name.into()).size(LabelSize::Small).muted()),
            )
            .child(div().flex_none().child(match severity {
                Some(severity) => value.color(t.severity(severity).fg),
                None => value,
            }))
            .into_any_element()
    }

    fn net(&self, index: usize, net: &NetCurrentInfo, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let is_open = self.net.as_deref() == Some(net.net.as_str());
        let name = net.net.clone();
        let total = net.total_ua.map_or_else(|| t!("current-unstated"), amperes);
        let mut rows = Vec::new();
        if let Some(load) = worst(net) {
            let drop = load.drop_uv.map_or_else(|| t!("current-no-copper"), volts);
            let severity = load.drop_uv.is_none().then_some(Severity::Warning);
            rows.push(self.pair(t!("current-to", pin = load.pin.clone()), drop, severity, cx));
        }
        if net.too_warm > 0 {
            let count = i64::from(net.too_warm);
            rows.push(
                SeverityBadge::new(Severity::Warning)
                    .label(t!("current-too-warm", count = count))
                    .into_any_element(),
            );
        }
        if !net.unstated.is_empty() {
            let pins = net.unstated.join(", ");
            rows.push(
                Label::new(t!("current-silent", pins = pins))
                    .size(LabelSize::Small)
                    .muted()
                    .into_any_element(),
            );
        }
        if is_open {
            for load in net.loads.iter().skip(1) {
                let drop = load.drop_uv.map_or_else(|| t!("current-no-copper"), volts);
                let text = format!("{} · {drop}", amperes(load.current_ua)).into();
                rows.push(self.pair(load.pin.clone(), text, None, cx));
            }
            let told = net.conductors.iter().take(LISTED);
            rows.extend(told.map(|c| Label::new(conductor(c)).size(LabelSize::Small).into_any_element()));
        }
        div()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xxs))
            .pt(px16(t.spacing.xs))
            .border_t_1()
            .border_color(color(t.colors.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px16(t.spacing.sm))
                    .child(
                        Button::new(("current-net", index), net.net.clone())
                            .size(ButtonSize::Small)
                            .selected(is_open)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open(&name, cx))),
                    )
                    .child(Label::new(total).size(LabelSize::Small)),
            )
            .children(rows)
            .into_any_element()
    }

    fn report(&self, report: &CurrentReport, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let mut content = vec![self.head(cx)];
        if report.nets.is_empty() {
            let (title, hint) = match self.behind {
                true => (t!("current-reading"), None),
                false => (t!("current-none"), Some(t!("current-none-hint"))),
            };
            let empty = EmptyState::new(IconName::Lightbulb, title);
            content.push(match hint {
                Some(hint) => empty.hint(hint).into_any_element(),
                None => empty.into_any_element(),
            });
        }
        let nets = report.nets.iter().enumerate();
        content.extend(nets.map(|(i, net)| self.net(i, net, cx)));
        ScrollArea::new("current-scroll")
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

impl Render for CurrentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.outdated && self.asked.is_none() {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.read(cx)));
        }
        let content = match self.report.clone() {
            None => LoadingState::new(t!("current-reading")).into_any_element(),
            Some(Err(why)) => EmptyState::new(IconName::Lightbulb, t!("current-none"))
                .hint(why)
                .into_any_element(),
            Some(Ok(report)) => self.report(&report, cx),
        };
        div()
            .id("current")
            .role(gpui::Role::Group)
            .aria_label(Text::of("panel-current").shown())
            .track_focus(&self.focus)
            .size_full()
            .child(content)
    }
}
