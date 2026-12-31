pub mod model;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, EmptyView, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder as _, px, relative,
};

use crate::i18n::Text;
use crate::kit::actions::{Decrement, DecrementLarge, Increment, IncrementLarge, SelectFirst, SelectLast};
use crate::kit::style::{FocusRing, color, px16, text_style};
use crate::kit::{format_number, theme};
use model::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum SliderEvent {
    Changed(f64),
}

struct ThumbDrag;

/// A horizontal slider. Click or drag on the track, arrow keys step, Page keys take ten steps, Home and
/// End jump to the ends.
pub struct Slider {
    range: Range,
    value: f64,
    focus: FocusHandle,
    track: Rc<Cell<Bounds<Pixels>>>,
    label: Option<SharedString>,
    name: Option<Text>,
    decimals: usize,
}

impl EventEmitter<SliderEvent> for Slider {}

impl Slider {
    pub fn new(value: f64, range: Range, cx: &mut Context<Self>) -> Slider {
        Slider {
            range,
            value: range.snap(value),
            focus: cx.focus_handle().tab_stop(true),
            track: Rc::new(Cell::new(Bounds::default())),
            label: None,
            name: None,
            decimals: 2,
        }
    }

    /// A label shown left of the track; the value is shown right of it.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// What screen readers call it, for one without a label.
    pub fn name(mut self, name: impl Into<Text>) -> Self {
        self.name = Some(name.into());
        self
    }
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set_value(&mut self, value: f64, cx: &mut Context<Self>) {
        let value = self.range.snap(value);
        if (value - self.value).abs() > f64::EPSILON {
            self.value = value;
            cx.emit(SliderEvent::Changed(value));
        }
        cx.notify();
    }

    fn set_from_x(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let b = self.track.get();
        if b.size.width <= px(0.) {
            return;
        }
        let fraction = f64::from((x - b.origin.x) / b.size.width);
        let v = self.range.at(fraction);
        self.set_value(v, cx);
    }
}

impl Focusable for Slider {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Slider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = &t.colors;
        let fraction = self.range.fraction(self.value) as f32;
        let track = self.track.clone();
        let thumb = 14.0;
        div()
            .flex()
            .items_center()
            .gap(px16(t.spacing.md))
            .w_full()
            .h(px16(t.metrics.control_height))
            .when_some(self.label.clone(), |d, l| {
                d.child(
                    text_style(div(), t.text.body)
                        .text_color(color(c.text))
                        .flex_none()
                        .child(l),
                )
            })
            .child(
                div()
                    .id("slider")
                    .role(gpui::Role::Slider)
                    .when_some(
                        self.label.clone().or_else(|| self.name.as_ref().map(Text::shown)),
                        |d, name| d.aria_label(name),
                    )
                    .aria_numeric_value(self.value)
                    .aria_min_numeric_value(self.range.min)
                    .aria_max_numeric_value(self.range.max)
                    .key_context(crate::kit::actions::context::SLIDER)
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &Increment, _, cx| {
                        let v = this.range.step_by(this.value, 1.0);
                        this.set_value(v, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Decrement, _, cx| {
                        let v = this.range.step_by(this.value, -1.0);
                        this.set_value(v, cx)
                    }))
                    .on_action(cx.listener(|this, _: &IncrementLarge, _, cx| {
                        let v = this.range.step_by(this.value, 10.0);
                        this.set_value(v, cx)
                    }))
                    .on_action(cx.listener(|this, _: &DecrementLarge, _, cx| {
                        let v = this.range.step_by(this.value, -10.0);
                        this.set_value(v, cx)
                    }))
                    .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.set_value(this.range.min, cx)))
                    .on_action(cx.listener(|this, _: &SelectLast, _, cx| this.set_value(this.range.max, cx)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.set_from_x(e.position.x, cx);
                        }),
                    )
                    .on_drag_move::<ThumbDrag>(cx.listener(
                        |this, e: &gpui::DragMoveEvent<ThumbDrag>, _, cx| {
                            this.set_from_x(e.event.position.x, cx);
                        },
                    ))
                    .flex_1()
                    .min_w(px(60.))
                    .h(px(thumb + 4.0))
                    .relative()
                    .flex()
                    .items_center()
                    .rounded(px16(t.radii.full))
                    .focus_ring(&t)
                    .cursor_pointer()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(4.))
                            .rounded(px16(t.radii.full))
                            .bg(color(c.border_strong))
                            .child(crate::kit::style::track_bounds(track))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .h_full()
                                    .w(relative(fraction))
                                    .rounded(px16(t.radii.full))
                                    .bg(color(c.accent)),
                            ),
                    )
                    .child(
                        div()
                            .id("thumb")
                            .absolute()
                            .left(relative(fraction))
                            .ml(px(-thumb / 2.0))
                            .size(px(thumb))
                            .rounded(px16(t.radii.full))
                            .bg(color(c.elevated))
                            .border_2()
                            .border_color(color(c.accent))
                            .on_drag(ThumbDrag, |_, _, _, cx| cx.new(|_| EmptyView)),
                    ),
            )
            .child(
                text_style(div(), t.text.mono)
                    .font_family(t.text.mono_family)
                    .w(px(44.))
                    .flex_none()
                    .text_color(color(c.text_muted))
                    .child(format_number(self.value, self.decimals)),
            )
    }
}

use gpui::AppContext as _;
