//! "3D model of the part": a panel over the board in 3D that finds a STEP file of the project for the selected part,
//! shows it on the pads and lets the user go through the placements that fit. It covers a corner, no backdrop: the
//! model is judged in the view behind it.

use std::rc::Rc;

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window,
    deferred, div, prelude::FluentBuilder as _, px,
};
use zap_protocol::command::CommandId;
use zap_protocol::query::{Query, QueryResult};
use zap_protocol::{Reply, RequestId, Role};

use crate::i18n::Text;
use crate::kit::actions::{Cancel, context};
use crate::kit::{
    Button, IconButton, IconName, InputEvent, Label, LabelSize, TextInput, color, elevation, px16, theme,
};
use crate::model::fit::{self, Fit};
use crate::session::{Session, SessionEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FittingEvent {
    /// Another file lies on the part.
    Shown,
    Close,
}

pub struct FittingPanel {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The design path of the part.
    part: String,
    search: Entity<TextInput>,
    /// The file being imported.
    asked: Option<(RequestId, String)>,
    failed: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FittingEvent> for FittingPanel {}

impl FittingPanel {
    pub fn new(
        session: Entity<Session>,
        part: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FittingPanel {
        let search = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder(Text::of("fit-search-hint"), window, cx)
                .leading_icon(IconName::Search)
                .label(Text::of("fit-search"), cx)
        });
        let on_search = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if *event == InputEvent::Changed {
                cx.notify();
            }
        });
        let on_session = cx.subscribe(&session, Self::session_event);
        // A command turns the model too.
        let on_fit = cx.observe(&session, |_, _, cx| cx.notify());
        {
            use gpui::Focusable as _;
            search.read(cx).focus_handle(cx).focus(window, cx);
        }
        FittingPanel {
            session,
            focus: cx.focus_handle(),
            part,
            search,
            asked: None,
            failed: None,
            _subscriptions: vec![on_search, on_session, on_fit],
        }
    }

    fn session_event(&mut self, _: Entity<Session>, event: &SessionEvent, cx: &mut Context<Self>) {
        let asked = |id: &RequestId| self.asked.as_ref().is_some_and(|(a, _)| a == id);
        match event {
            SessionEvent::Answered { id, answer } if asked(id) => {
                self.asked = None;
                let QueryResult::Model(info) = &answer.result else {
                    return;
                };
                let fit = Fit {
                    part: self.part.clone(),
                    info: Rc::new((**info).clone()),
                    choice: 0,
                };
                self.session.update(cx, |s, cx| s.set_fit(Some(fit), cx));
                cx.emit(FittingEvent::Shown);
            }
            SessionEvent::Replied {
                id,
                reply: Reply::Failed { message, .. },
            } if asked(id) => {
                self.asked = None;
                self.failed = Some(message.clone().into());
            }
            // The list of files.
            SessionEvent::Documents => {}
            _ => return,
        }
        cx.notify();
    }

    fn ask(&mut self, path: String, cx: &mut Context<Self>) {
        self.failed = None;
        let query = Query::Model {
            path: path.clone(),
            on: Some(self.part.clone()),
            shape: Some(true),
        };
        let id = self.session.update(cx, |s, cx| {
            s.set_fit(None, cx);
            s.query(query, cx)
        });
        self.asked = id.map(|id| (id, path));
        cx.notify();
    }

    fn take(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            if let Some(args) = s.fit().and_then(Fit::arguments) {
                s.perform(CommandId::SetModel, &args, cx);
            }
        });
        cx.emit(FittingEvent::Close);
    }
}

impl Render for FittingPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let query = self.search.read(cx).text(cx).to_string();
        let session = self.session.read(cx);
        let writer = session.role() == Role::Writer;
        let fit = session.fit().cloned();
        let found = fit::files(session.client().replica().documents.keys(), &query);
        let hidden = found.len().saturating_sub(fit::SHOWN);
        let shown = fit.as_ref().map(|f| f.info.path.clone());
        let asked = self.asked.as_ref().map(|(_, path)| path.clone());
        let small = |text: SharedString| Label::new(text).size(LabelSize::Small).muted();
        let list = div()
            .flex()
            .flex_col()
            .children(found.iter().take(fit::SHOWN).enumerate().map(|(i, path)| {
                let own = path.clone();
                Button::new(("fitting-file", i), path.clone())
                    .ghost()
                    .full_width()
                    .selected(shown.as_ref().or(asked.as_ref()) == Some(path))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask(own.clone(), cx)))
            }))
            .when(hidden > 0, |d| d.child(small(t!("fit-more", count = hidden))))
            .when(found.is_empty(), |d| d.child(small(t!("fit-no-file"))));
        let several = fit.as_ref().is_some_and(|f| f.info.placements.len() > 1);
        let placement = fit.as_ref().map(|f| {
            let column = div().flex().flex_col().gap(px16(t.spacing.xs));
            column
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px16(t.spacing.sm))
                        .child(div().flex_1().child(Label::new(f.title())))
                        .child(
                            Button::new("fitting-previous", t!("fit-previous"))
                                .disabled(!several)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session.update(cx, |s, cx| s.turn_fit(-1, cx))
                                })),
                        )
                        .child(
                            Button::new("fitting-next", t!("fit-next"))
                                .disabled(!several)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session.update(cx, |s, cx| s.turn_fit(1, cx))
                                })),
                        ),
                )
                .children(f.reasons().into_iter().map(small))
        });
        let title = t!("fit-title", part = self.part.clone());
        let panel = div()
            .id("fitting")
            .key_context(context::DIALOG)
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(FittingEvent::Close)))
            .track_focus(&self.focus)
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .absolute()
            .right(px(16.))
            .bottom(px(48.))
            .w(px(380.))
            .occlude()
            .flex()
            .flex_col()
            .gap(px16(t.spacing.sm))
            .p(px16(t.spacing.md))
            .rounded(px16(t.radii.lg))
            .bg(color(t.colors.elevated))
            .border_1()
            .border_color(color(t.colors.border))
            .shadow(elevation(&t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(Label::new(title)))
                    .child(
                        IconButton::new("fitting-close", IconName::X, t!("kit-close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FittingEvent::Close))),
                    ),
            )
            .child(self.search.clone())
            .child(list)
            .when_some(asked, |d, path| d.child(small(t!("fit-importing", path = path))))
            .when_some(self.failed.clone(), |d, why| {
                d.child(Label::new(why).size(LabelSize::Small))
            })
            .children(placement)
            .child(
                div().flex().justify_end().child(
                    Button::new("fitting-use", t!("fit-use"))
                        .primary()
                        .disabled(!writer || fit.as_ref().is_none_or(|f| f.placement().is_none()))
                        .on_click(cx.listener(|this, _, _, cx| this.take(cx))),
                ),
            );
        // The handles of the docks are drawn late as well.
        deferred(panel).with_priority(1)
    }
}
