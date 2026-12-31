//! The session panel: who takes part, the proposals that wait for a decision, and the log of what happened, newest
//! first.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    Window, div, relative,
};
use zap_protocol::{Level as Right, Role};

use crate::i18n::Text;
use crate::kit::{
    Button, ButtonSize, ColorSwatch, IconName, Label, LabelSize, ListItem, VirtualList, px16, theme,
};
use crate::model::proposals::{ProposalRow, proposals};
use crate::model::status::{ParticipantRow, place_label, status};
use crate::session::{Level, Session, SessionEvent};

pub struct SessionPanel {
    session: Entity<Session>,
    log: Entity<VirtualList>,
    _subscription: Subscription,
}

impl Focusable for SessionPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.log.read(cx).focus_handle(cx)
    }
}

impl SessionPanel {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> SessionPanel {
        let log = cx.new(|cx| VirtualList::new("log", Vec::new(), cx).label(Text::of("session-log-list")));
        let subscription = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::Logged => this.refresh(cx),
            SessionEvent::Joined
            | SessionEvent::Synced
            | SessionEvent::Participants
            | SessionEvent::Proposals => cx.notify(),
            _ => {}
        });
        let mut panel = SessionPanel {
            session,
            log,
            _subscription: subscription,
        };
        panel.refresh(cx);
        panel
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let items: Vec<ListItem> = self
            .session
            .read(cx)
            .log()
            .iter()
            .enumerate()
            .rev()
            .map(|(i, line)| {
                ListItem::new(i.to_string(), line.text.clone()).icon(match line.level {
                    Level::Info => IconName::Info,
                    Level::Warning => IconName::TriangleAlert,
                    Level::Error => IconName::CircleAlert,
                })
            })
            .collect();
        self.log.update(cx, |l, cx| l.set_items(items, cx));
    }

    fn proposal(&self, row: &ProposalRow, writer: bool, cx: &App) -> impl IntoElement + use<> {
        let t = theme(cx);
        let id = row.id;
        let decide = |accept: bool| {
            let session = self.session.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                session.update(cx, |s, cx| s.decide(id, accept, cx));
            }
        };
        div()
            .px(px16(t.spacing.md))
            .py(px16(t.spacing.xs))
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xs))
            .child(Label::new(row.title.clone()))
            .child(Label::new(row.reason.clone()).size(LabelSize::Small).muted())
            .children(
                row.changes
                    .iter()
                    .map(|c| Label::new(c.clone()).size(LabelSize::Small)),
            )
            .child(
                div()
                    .flex()
                    .gap(px16(t.spacing.sm))
                    .child(
                        Button::new(("proposal-accept", id.0), t!("proposal-accept"))
                            .size(ButtonSize::Small)
                            .primary()
                            .disabled(!writer)
                            .on_click(decide(true)),
                    )
                    .child(
                        Button::new(("proposal-reject", id.0), t!("proposal-reject"))
                            .size(ButtonSize::Small)
                            .disabled(!writer)
                            .on_click(decide(false)),
                    ),
            )
    }
}

/// "ada (you), writes", "claude, agent, proposes".
pub(crate) fn participant_label(p: &ParticipantRow) -> gpui::SharedString {
    let writes = match p.level {
        Right::Write => t!("participant-writes"),
        Right::Propose => t!("participant-proposes"),
        Right::Read => t!("participant-views"),
    };
    let name = match (p.you, p.agent) {
        (false, false) => p.name.clone().into(),
        (true, false) => t!("participant-you", name = p.name),
        (false, true) => t!("participant-agent", name = p.name),
        (true, true) => t!("participant-you-agent", name = p.name),
    };
    t!("participant", name = name, writes = writes)
}

impl Render for SessionPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let session = self.session.read(cx);
        let replica = session.client().replica();
        let participants = status(replica, session.info()).participants;
        let writer = session.info().is_some_and(|i| i.you.role == Role::Writer);
        let open: Vec<_> = proposals(replica)
            .iter()
            .map(|row| self.proposal(row, writer, cx).into_any_element())
            .collect();
        let title = |text: SharedString| {
            div()
                .px(px16(t.spacing.md))
                .pt(px16(t.spacing.sm))
                .child(Label::new(text).size(LabelSize::Small).muted())
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xs))
            .child(title(t!("session-participants")))
            .children(participants.iter().enumerate().map(|(i, p)| {
                let swatch = crate::theme::Rgba {
                    r: p.color.r,
                    g: p.color.g,
                    b: p.color.b,
                    a: 255,
                };
                div()
                    .id(("participant", i))
                    .role(gpui::Role::Label)
                    .aria_value(participant_label(p))
                    .px(px16(t.spacing.md))
                    .child(ColorSwatch::new(swatch).size(10).label(participant_label(p)))
                    .children(place_label(p).map(|place| {
                        // Under the name, beside the swatch.
                        div()
                            .pl(px16(t.spacing.lg))
                            .child(Label::new(place).size(LabelSize::Small).muted())
                    }))
            }))
            .when(!open.is_empty(), |d| {
                d.child(title(t!("session-proposals"))).child(
                    div()
                        .id("proposals")
                        .max_h(relative(0.6))
                        .flex_shrink_0()
                        .overflow_y_scroll()
                        .children(open),
                )
            })
            .child(title(t!("session-log")))
            .child(div().flex_1().min_h_0().child(self.log.clone()))
    }
}
