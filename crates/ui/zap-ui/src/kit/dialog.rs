use std::rc::Rc;

use gpui::StatefulInteractiveElement as _;
use gpui::{
    AnyElement, App, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, anchored, deferred, div, point, prelude::FluentBuilder as _, px,
};
use gpui_base::FocusTrapElement as _;

use crate::kit::actions::Cancel;
use crate::kit::style::{color, elevation, px16, text_style};
use crate::kit::{IconButton, IconName, theme};

type CloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// What closed a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    Closed,
}

/// A modal dialog: a dimmed backdrop over the window and a centred panel with a title, a body and a row of
/// buttons. Tab cycles inside the dialog only (focus trap), Escape and the close button call `on_close`.
/// Render it while the dialog is open; the owner decides when.
#[derive(IntoElement)]
pub struct Dialog {
    id: SharedString,
    title: SharedString,
    description: Option<SharedString>,
    body: Vec<AnyElement>,
    footer: Vec<AnyElement>,
    width: f32,
    focus: FocusHandle,
    on_close: Option<CloseHandler>,
}

impl Dialog {
    /// `focus` is the dialog's own focus handle (owned by the caller, so it persists while open).
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>, focus: &FocusHandle) -> Dialog {
        Dialog {
            id: id.into(),
            title: title.into(),
            description: None,
            body: Vec::new(),
            footer: Vec::new(),
            width: 420.0,
            focus: focus.clone(),
            on_close: None,
        }
    }

    pub fn description(mut self, text: impl Into<SharedString>) -> Dialog {
        self.description = Some(text.into());
        self
    }

    pub fn width(mut self, width: f32) -> Dialog {
        self.width = width;
        self
    }

    pub fn body(mut self, element: impl IntoElement) -> Dialog {
        self.body.push(element.into_any_element());
        self
    }

    /// A footer element (buttons); the first one is leftmost.
    pub fn button(mut self, element: impl IntoElement) -> Dialog {
        self.footer.push(element.into_any_element());
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Dialog {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let viewport = window.viewport_size();
        let close = self.on_close.clone();
        let close_button = self.on_close.clone();
        let (name, described) = (self.title.clone(), self.description.clone());
        let panel = div()
            .key_context(crate::kit::actions::context::DIALOG)
            .on_action(move |_: &Cancel, window, cx| {
                if let Some(h) = &close {
                    h(window, cx);
                }
            })
            .w(px(self.width))
            .max_h(viewport.height * 0.85)
            .flex()
            .flex_col()
            .rounded(px16(t.radii.lg))
            .bg(color(c.elevated))
            .border_1()
            .border_color(color(c.border))
            .shadow(elevation(&t))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px16(t.spacing.md))
                    .px(px16(t.spacing.xl))
                    .pt(px16(t.spacing.lg))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px16(t.spacing.xs))
                            .child(
                                text_style(div(), t.text.title)
                                    .text_color(color(c.text))
                                    .child(self.title),
                            )
                            .when_some(self.description, |d, text| {
                                d.child(
                                    text_style(div(), t.text.body)
                                        .text_color(color(c.text_muted))
                                        .child(text),
                                )
                            }),
                    )
                    .when_some(close_button, |d, h| {
                        d.child(
                            IconButton::new("dialog-close", IconName::X, t!("kit-close"))
                                .on_click(move |_, w, cx| h(w, cx)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px16(t.spacing.md))
                    .px(px16(t.spacing.xl))
                    .py(px16(t.spacing.lg))
                    .children(self.body),
            )
            .when(!self.footer.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px16(t.spacing.sm))
                        .px(px16(t.spacing.xl))
                        .py(px16(t.spacing.md))
                        .border_t_1()
                        .border_color(color(c.border))
                        .children(self.footer),
                )
            })
            .focus_trap(SharedString::from(format!("{}-trap", self.id)), &self.focus)
            .role(gpui::Role::Dialog)
            .aria_label(name)
            .when_some(described, |d, text| d.aria_description(text));
        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .id(SharedString::from(format!("{}-backdrop", self.id)))
                    .occlude()
                    .w(viewport.width)
                    .h(viewport.height)
                    .bg(color(c.backdrop))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(panel),
            ),
        )
        .with_priority(2)
    }
}
