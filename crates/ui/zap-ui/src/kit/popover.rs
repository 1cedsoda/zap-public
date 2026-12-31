use std::cell::Cell;
use std::rc::Rc;

use gpui::StatefulInteractiveElement as _;
use gpui::{
    AnyView, App, Bounds, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, Pixels, Render, SharedString, Styled, Window, deferred, div, prelude::FluentBuilder as _,
    px,
};

use crate::kit::actions::Cancel;
use crate::kit::style::{beside, color, elevation, px16};
use crate::kit::{Button, IconName, theme};

/// A button that toggles a floating panel with arbitrary content below it. Escape or a click outside
/// closes it and returns focus to the button.
pub struct Popover {
    label: SharedString,
    icon: Option<IconName>,
    content: AnyView,
    open: bool,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    /// What had the keyboard when it opened.
    before: Option<FocusHandle>,
}

impl Popover {
    pub fn new(label: impl Into<SharedString>, content: AnyView, cx: &mut Context<Self>) -> Popover {
        Popover {
            label: label.into(),
            icon: None,
            content,
            open: false,
            anchor: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle(),
            before: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Popover {
        self.icon = Some(icon);
        self
    }

    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        {
            self.open = open;
            if open {
                self.before = window.focused(cx);
                self.focus.focus(window, cx);
            } else if let Some(before) = self
                .before
                .take()
                .filter(|_| self.focus.contains_focused(window, cx))
            {
                before.focus(window, cx);
            }
            cx.notify();
        }
    }
}

impl Focusable for Popover {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Popover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let anchor = self.anchor.clone();
        let weak = cx.entity().downgrade();
        let mut button = Button::new("popover-trigger", self.label.clone())
            .expanded(self.open)
            .on_click(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let open = !this.open;
                    this.set_open(open, window, cx);
                });
            });
        if let Some(icon) = self.icon {
            button = button.icon(icon);
        }
        div()
            .relative()
            .flex()
            .flex_none()
            .child(button)
            .child(crate::kit::style::track_bounds(anchor))
            .when(self.open, |d| {
                d.child(
                    deferred(
                        beside(self.anchor.get(), px(6.)).child(
                            div()
                                .id("popover")
                                .role(gpui::Role::Dialog)
                                .aria_label(self.label.clone())
                                .key_context(crate::kit::actions::context::POPOVER)
                                .track_focus(&self.focus)
                                .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                                    this.set_open(false, window, cx)
                                }))
                                .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                                    // A click on the trigger toggles it itself.
                                    if !this.anchor.get().contains(&e.position) {
                                        this.set_open(false, window, cx);
                                    }
                                }))
                                .occlude()
                                .p(px16(t.spacing.lg))
                                .rounded(px16(t.radii.lg))
                                .bg(color(t.colors.elevated))
                                .border_1()
                                .border_color(color(t.colors.border))
                                .shadow(elevation(&t))
                                .child(self.content.clone()),
                        ),
                    )
                    .with_priority(1),
                )
            })
    }
}
