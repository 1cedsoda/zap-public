use std::time::Duration;

use crate::theme::Severity;
use gpui::{
    Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, anchored, deferred, div,
    point, prelude::FluentBuilder as _, px,
};

use crate::kit::display::severity_icon;
use crate::kit::style::{color, elevation, px16, text_style};
use crate::kit::{Announce, Icon, IconButton, IconName, announced, theme};

/// A transient message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub severity: Severity,
    pub title: SharedString,
    pub body: Option<SharedString>,
    /// `None` stays until closed.
    pub timeout: Option<Duration>,
}

impl Toast {
    pub fn new(severity: Severity, title: impl Into<SharedString>) -> Toast {
        Toast {
            severity,
            title: title.into(),
            body: None,
            timeout: Some(Duration::from_secs(6)),
        }
    }

    pub fn body(mut self, body: impl Into<SharedString>) -> Toast {
        self.body = Some(body.into());
        self
    }

    pub fn sticky(mut self) -> Toast {
        self.timeout = None;
        self
    }
}

/// The toasts of a window, stacked in the bottom-right corner, newest at the bottom. Render the stack's
/// entity once in the window's root view.
#[derive(Debug, Default)]
pub struct ToastStack {
    toasts: Vec<(u64, Toast)>,
    next: u64,
}

impl ToastStack {
    pub fn new() -> ToastStack {
        ToastStack::default()
    }

    pub fn push(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let id = self.next;
        self.next += 1;
        if let Some(timeout) = toast.timeout {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(timeout).await;
                let _ = this.update(cx, |this, cx| this.dismiss(id, cx));
            })
            .detach();
        }
        self.toasts.push((id, toast));
        cx.notify();
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|(i, _)| *i != id);
        cx.notify();
    }

    pub fn len(&self) -> usize {
        self.toasts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.toasts.is_empty()
    }
}

impl Render for ToastStack {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let viewport = window.viewport_size();
        let width = px(340.);
        let margin = px(16.);
        if self.toasts.is_empty() {
            return div().into_any_element();
        }
        let cards = self.toasts.iter().map(|(id, toast)| {
            let s = t.severity(toast.severity);
            let id = *id;
            let text = match &toast.body {
                Some(body) => format!("{}. {body}", toast.title),
                None => toast.title.to_string(),
            };
            let how = match toast.severity {
                Severity::Error => Announce::AtOnce,
                _ => Announce::Politely,
            };
            announced(("toast", id as usize), text, how)
                .w(width)
                .flex()
                .items_start()
                .gap(px16(t.spacing.md))
                .p(px16(t.spacing.md))
                .rounded(px16(t.radii.lg))
                .bg(color(c.elevated))
                .border_1()
                .border_color(color(c.border))
                .relative()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(px(4.))
                        .bg(color(s.fg)),
                )
                .shadow(elevation(&t))
                .child(
                    div()
                        .pt(px(2.))
                        .child(Icon::new(severity_icon(toast.severity)).color(s.fg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px16(t.spacing.xxs))
                        .child(
                            text_style(div(), t.text.label)
                                .text_color(color(c.text))
                                .child(toast.title.clone()),
                        )
                        .when_some(toast.body.clone(), |d, b| {
                            d.child(
                                text_style(div(), t.text.small)
                                    .text_color(color(c.text_muted))
                                    .child(b),
                            )
                        }),
                )
                .child(
                    IconButton::new(("toast-close", id as usize), IconName::X, t!("toast-dismiss"))
                        .size(crate::kit::ButtonSize::Small)
                        .on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx))),
                )
        });
        let stack = div().flex().flex_col().gap(px16(t.spacing.sm)).children(cards);
        deferred(
            anchored()
                .anchor(gpui::Anchor::BottomRight)
                .position(point(viewport.width - margin, viewport.height - margin - px(24.)))
                .child(stack),
        )
        .with_priority(3)
        .into_any_element()
    }
}
