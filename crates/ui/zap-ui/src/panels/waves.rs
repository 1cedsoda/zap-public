//! The waveform viewer: the curves of the test run that the tests panel shows, with the limits of its assertions and a
//! cursor that reads the voltages. It stands in the panel and, larger, as a tab of the centre.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ContentMask, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, PathBuilder, Pixels, Render, ScrollEvent, SharedString, StatefulInteractiveElement,
    Styled, Subscription, canvas, div, fill, point, px, relative, size,
};

use crate::kit::{
    ButtonSize, EmptyState, IconButton, IconName, Label, LabelSize, color, px16, theme, track_bounds,
};
use crate::model::waves::{Plot, Window, amount, label, range, severity, ticks, value_at, within};
use crate::session::Session;
use crate::theme::{Rgba, Theme};
use zap_protocol::testing::WaveKind;

/// The room for the numbers beside the voltage axis.
const GUTTER: f32 = 56.0;
/// The room that the last number of the time axis needs beyond it.
const EDGE: f32 = 22.0;
/// The width of a number under the time axis.
const NUMBER: f32 = 72.0;
const LINE: f32 = 16.0;
/// How much of its color the band of the samples has.
const BAND: u8 = 0x38;
/// How a zoom step changes the time that is shown.
const STEP: f64 = 0.5;

pub struct WaveView {
    session: Entity<Session>,
    focus: FocusHandle,
    /// It has a tab for itself: it fills the room, and the wheel zooms.
    large: bool,
    area: Rc<Cell<Bounds<Pixels>>>,
    /// The time that is read, in seconds.
    cursor: Option<f64>,
    /// All of the time without one.
    window: Option<Window>,
    /// Where the pointer took hold of the time axis, and what was shown then.
    grabbed: Option<(Pixels, Window)>,
    /// The end of the time that `window` is about.
    stop: f64,
    _observe: Subscription,
}

impl Focusable for WaveView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WaveView {
    pub fn new(session: Entity<Session>, large: bool, cx: &mut Context<Self>) -> WaveView {
        let observe = cx.observe(&session, |this, session, cx| {
            let stop = session.read(cx).plot().map_or(0.0, |p| p.stop);
            if stop.to_bits() != this.stop.to_bits() {
                this.stop = stop;
                this.window = None;
                this.cursor = None;
            }
            cx.notify();
        });
        WaveView {
            stop: session.read(cx).plot().map_or(0.0, |p| p.stop),
            session,
            focus: cx.focus_handle().tab_stop(true),
            large,
            area: Rc::default(),
            cursor: None,
            window: None,
            grabbed: None,
            _observe: observe,
        }
    }

    fn shown(&self) -> Window {
        self.window.unwrap_or(Window::whole(self.stop))
    }

    /// The time under a place of the window.
    fn time_at(&self, x: Pixels) -> Option<f64> {
        let area = self.area.get();
        let share = f64::from(f32::from(x - area.left())) / f64::from(f32::from(area.size.width).max(1.0));
        (0.0..=1.0).contains(&share).then(|| self.shown().time(share))
    }

    fn zoom(&mut self, factor: f64, around: Option<f64>, cx: &mut Context<Self>) {
        let shown = self.shown();
        let inside = |t: &f64| (0.0..=1.0).contains(&shown.share(*t));
        let around = around.or(self.cursor).filter(inside).unwrap_or(shown.time(0.5));
        let next = shown.zoomed(factor, around, self.stop);
        self.window = (next != Window::whole(self.stop)).then_some(next);
        cx.notify();
    }

    fn moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.grabbed = None;
        }
        if let Some((from, shown)) = self.grabbed {
            let width = f32::from(self.area.get().size.width).max(1.0);
            let by = f64::from(f32::from(from - event.position.x) / width) * shown.span();
            let next = shown.moved(by, self.stop);
            self.window = (next != Window::whole(self.stop)).then_some(next);
        }
        self.cursor = self.time_at(event.position.x);
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        // In the panel the wheel scrolls the panel.
        if !self.large && !event.modifiers.control && !event.modifiers.platform {
            return;
        }
        let lines = f32::from(event.delta.pixel_delta(px(LINE)).y) / LINE;
        self.zoom(
            0.965f64.powf(f64::from(lines)),
            self.time_at(event.position.x),
            cx,
        );
        cx.stop_propagation();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if !self.focus.is_focused(window) || modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let shown = self.shown();
        let step = shown.span() / if modifiers.shift { 10.0 } else { 100.0 };
        let at = self.cursor.unwrap_or(shown.time(0.5));
        let to = match event.keystroke.key.as_str() {
            "left" => at - step,
            "right" => at + step,
            "home" => 0.0,
            "end" => self.stop,
            "+" | "=" => return self.zoom(STEP, None, cx),
            "-" => return self.zoom(1.0 / STEP, None, cx),
            "0" => return self.zoom(f64::INFINITY, None, cx),
            _ => return,
        };
        let to = to.clamp(0.0, self.stop);
        self.cursor = Some(to);
        // The window follows the cursor over its edge.
        let over = (to - shown.until).max(0.0) + (to - shown.from).min(0.0);
        if self.window.is_some() && over.abs() > 0.0 {
            self.window = Some(shown.moved(over, self.stop));
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn head(&self, plot: &Plot, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let id = |name: &str| SharedString::from(format!("waves-{name}-{}", self.large));
        let button = |name: &str, icon, tip| IconButton::new(id(name), icon, tip).size(ButtonSize::Small);
        let time = match self.cursor {
            Some(time) => t!("waves-at", time = amount(time, "s")),
            None => plot.title.clone().into(),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px16(t.spacing.xxs))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(time).size(LabelSize::Small).truncate()),
            )
            .child(
                button("in", IconName::ZoomIn, t!("waves-zoom-in"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.zoom(STEP, None, cx))),
            )
            .child(
                button("out", IconName::ZoomOut, t!("waves-zoom-out"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.zoom(1.0 / STEP, None, cx))),
            )
            .child(
                button("all", IconName::Maximize, t!("waves-zoom-all"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.zoom(f64::INFINITY, None, cx))),
            )
            .into_any_element()
    }

    /// Each net with its color and the voltage at the cursor, or without a cursor from where to where it goes.
    fn legend(&self, plot: &Plot, colors: &Colors, cx: &App) -> AnyElement {
        let t = theme(cx);
        let between = |(low, high): (f64, f64)| -> SharedString {
            format!("{} … {}", amount(low, "V"), amount(high, "V")).into()
        };
        let none = || SharedString::new_static("–");
        let curves = plot.curves.iter().zip(&colors.curves).map(|(curve, c)| {
            let value = match self.cursor {
                Some(time) => value_at(&curve.points, time).map_or_else(none, |v| amount(v, "V")),
                None => between(range(&curve.points)),
            };
            (curve.net.as_str(), curve.kind, *c, value)
        });
        let bands = plot.bands.iter().zip(&colors.bands).map(|(band, c)| {
            let value = match self.cursor {
                Some(time) => band.at(time).map_or_else(none, between),
                None => between(band.range()),
            };
            (band.net.as_str(), WaveKind::SamplesLow, *c, value)
        });
        let rows = curves.chain(bands).map(|(net, kind, c, value)| {
            div()
                .flex()
                .items_center()
                .gap(px16(t.spacing.xs))
                .child(key(kind, c))
                .child(Label::new(label(net, kind)).size(LabelSize::Small))
                .child(Label::new(value).size(LabelSize::Small).muted())
        });
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap_x(px16(t.spacing.md))
            .gap_y(px16(t.spacing.xxs))
            .children(rows)
            .into_any_element()
    }

    fn plot(&self, plot: &Rc<Plot>, colors: Colors, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let shown = self.shown();
        let (low, high) = plot.volts();
        let area = self.area.get().size;
        let steps = |length: Pixels, each: f32| ((f32::from(length) / each) as usize).clamp(2, 12);
        let levels = ticks(low, high, steps(area.height, 34.0), "V");
        let times = ticks(shown.from, shown.until, steps(area.width, 60.0), "s");
        let small = |text: SharedString| Label::new(text).size(LabelSize::Small).muted();
        let beside = levels.iter().map(|(volts, text)| {
            let share = (high - volts) / (high - low);
            div()
                .absolute()
                .top(relative(share as f32))
                .mt(px(-LINE / 2.0))
                .right(px(6.))
                .child(small(text.clone()))
        });
        let below = times.iter().map(|(time, text)| {
            div()
                .absolute()
                .left(relative(shown.share(*time) as f32))
                .ml(px(-NUMBER / 2.0))
                .w(px(NUMBER))
                .flex()
                .justify_center()
                .child(small(text.clone()))
        });
        // In the panel there is no room for the words of all.
        let named = match self.large || plot.picked.is_some() {
            true => plot.named_limits(),
            false => Vec::new(),
        };
        let named = named.into_iter().filter_map(|limit| {
            let left = shown.share(limit.from).max(0.0);
            let top = (high - limit.volts) / (high - low);
            let words = Label::new(limit.text)
                .size(LabelSize::Small)
                .color(t.severity(severity(limit.outcome)).fg);
            (left < 1.0).then(|| {
                div()
                    .absolute()
                    .left(relative(left as f32))
                    .ml(px(8.))
                    .top(relative(top as f32))
                    .mt(px(if limit.is_upper { -LINE - 4.0 } else { 3.0 }))
                    .child(words)
            })
        });
        let named: Vec<_> = named.collect();
        let drawing = Drawing {
            plot: Rc::clone(plot),
            colors,
            shown,
            volts: (low, high),
            levels: levels.iter().map(|l| l.0).collect(),
            times: times.iter().map(|l| l.0).collect(),
            cursor: self.cursor,
            theme: t.clone(),
        };
        let drawn = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let mask = ContentMask { bounds };
                window.with_content_mask(Some(mask), |window| drawing.paint(bounds, window));
            },
        );
        let area = div()
            .id(SharedString::from(format!("waves-area-{}", self.large)))
            .role(gpui::Role::Image)
            .aria_label(plot.said())
            .aria_description(t!("waves-help"))
            .relative()
            .flex_1()
            .h_full()
            .bg(color(t.colors.sunken))
            .border_1()
            .border_color(color(t.colors.border))
            .cursor_crosshair()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.moved(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.grabbed = Some((event.position.x, this.shown()));
                    this.focus.focus(window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.grabbed = None),
            )
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside && this.cursor.take().is_some() {
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.wheel(event, cx)))
            .child(track_bounds(self.area.clone()))
            .child(drawn.absolute().size_full())
            .overflow_hidden()
            .children(named);
        div()
            .flex()
            .flex_col()
            .map(|d| match self.large {
                true => d.flex_1().min_h_0(),
                false => d.h(px(200.)).flex_none(),
            })
            .pt(px(LINE / 2.0))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .pr(px(EDGE))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(GUTTER))
                            .h_full()
                            .children(beside),
                    )
                    .child(area),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(LINE + 4.0))
                    .pl(px(GUTTER))
                    .pr(px(EDGE))
                    .child(div().relative().size_full().children(below)),
            )
            .into_any_element()
    }
}

/// The colors of the curves and bands of a plot, which are those of their nets.
#[derive(Clone)]
struct Colors {
    curves: Vec<Rgba>,
    bands: Vec<Rgba>,
}

/// How a curve is drawn, for the legend.
fn key(kind: WaveKind, c: Rgba) -> AnyElement {
    let line = |wide: f32, high: f32| div().w(px(wide)).h(px(high)).bg(color(c));
    let own = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .w(px(14.));
    match kind {
        WaveKind::Nominal => own.child(line(14., 3.)),
        WaveKind::Highest | WaveKind::Lowest => own.child(line(6., 2.)).child(line(6., 2.)),
        WaveKind::Sample => own.child(line(14., 1.)),
        WaveKind::SamplesLow | WaveKind::SamplesHigh => {
            own.child(div().w(px(14.)).h(px(10.)).bg(color(c.alpha(BAND))))
        }
    }
    .into_any_element()
}

/// Everything that is painted, as it was when the view was made.
struct Drawing {
    plot: Rc<Plot>,
    colors: Colors,
    shown: Window,
    volts: (f64, f64),
    levels: Vec<f64>,
    times: Vec<f64>,
    cursor: Option<f64>,
    theme: std::sync::Arc<Theme>,
}

impl Drawing {
    fn paint(&self, area: Bounds<Pixels>, window: &mut gpui::Window) {
        let (width, height) = (f32::from(area.size.width), f32::from(area.size.height));
        let x = |time: f64| area.left() + px(self.shown.share(time) as f32 * width);
        let (low, high) = self.volts;
        let y = |volts: f64| area.top() + px(((high - volts) / (high - low)) as f32 * height);
        let c = &self.theme.colors;
        let grid = color(c.border);
        for volts in &self.levels {
            let line = Bounds::new(point(area.left(), y(*volts)), size(area.size.width, px(1.)));
            window.paint_quad(fill(line, grid));
        }
        for time in &self.times {
            let line = Bounds::new(point(x(*time), area.top()), size(px(1.), area.size.height));
            window.paint_quad(fill(line, grid));
        }
        self.limits(area, &x, &y, window);
        let placed = |points: &[(f64, f64)]| -> Vec<_> {
            let points = within(points, self.shown);
            points.iter().map(|(t, v)| point(x(*t), y(*v))).collect()
        };
        for (band, c) in self.plot.bands.iter().zip(&self.colors.bands) {
            let mut outline = placed(&band.low);
            outline.extend(placed(&band.high).into_iter().rev());
            if outline.len() < 4 {
                continue;
            }
            let mut path = PathBuilder::fill();
            path.add_polygon(&outline, true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color(c.alpha(BAND)));
            }
        }
        // The nominal curve of a net comes first and lies on top.
        for (curve, c) in self.plot.curves.iter().zip(&self.colors.curves).rev() {
            let points = placed(&curve.points);
            if points.len() < 2 {
                continue;
            }
            let mut path = match curve.kind {
                WaveKind::Nominal => PathBuilder::stroke(px(1.75)),
                WaveKind::Highest | WaveKind::Lowest => {
                    PathBuilder::stroke(px(1.5)).dash_array(&[px(6.), px(4.)])
                }
                _ => PathBuilder::stroke(px(1.)),
            };
            path.add_polygon(&points, false);
            if let Ok(path) = path.build() {
                window.paint_path(path, color(*c));
            }
        }
        let Some(time) = self.cursor else { return };
        let line = Bounds::new(point(x(time), area.top()), size(px(1.), area.size.height));
        window.paint_quad(fill(line, color(c.text_muted)));
        let curves = self.plot.curves.iter().zip(&self.colors.curves);
        for (curve, c) in curves.filter(|(curve, _)| curve.kind.is_nominal()) {
            if let Some(volts) = value_at(&curve.points, time) {
                let corner = point(x(time) - px(3.), y(volts) - px(3.));
                let dot = Bounds::new(corner, size(px(7.), px(7.)));
                window.paint_quad(fill(dot, color(*c)).corner_radii(px(3.5)));
            }
        }
    }

    /// Where the curve must not go is tinted, with a line at the limit: broken where the limit is one of the corners.
    fn limits(
        &self,
        area: Bounds<Pixels>,
        x: &dyn Fn(f64) -> Pixels,
        y: &dyn Fn(f64) -> Pixels,
        window: &mut gpui::Window,
    ) {
        for limit in &self.plot.limits {
            let c = self.theme.severity(severity(limit.outcome)).fg;
            let is_picked = self.plot.picked == Some(limit.assertion);
            let (tint, line) = match self.plot.picked {
                None => (0x1c, 0xc0),
                Some(_) if is_picked => (0x48, 0xff),
                Some(_) => (0x0c, 0x50),
            };
            let (mut left, mut right) = (x(limit.from), x(limit.until));
            // A time alone has no width.
            if right - left < px(6.) {
                (left, right) = (left - px(3.), left + px(3.));
            }
            let mut edge = |volts: f64| {
                let (dash, gap) = if limit.corners {
                    (px(6.), px(4.))
                } else {
                    (right - left, px(0.))
                };
                let mut at = left.max(area.left() - px(10.));
                while at < right.min(area.right()) {
                    let wide = dash.min(right - at);
                    let line_at = Bounds::new(point(at, y(volts) - px(0.75)), size(wide, px(1.5)));
                    window.paint_quad(fill(line_at, color(c.alpha(line))));
                    at += (dash + gap).max(px(1.));
                }
            };
            limit.low.into_iter().chain(limit.high).for_each(&mut edge);
            let above = limit.high.map(|v| (area.top(), y(v)));
            let below = limit.low.map(|v| (y(v), area.bottom()));
            for (top, bottom) in above.into_iter().chain(below) {
                let zone = Bounds::new(point(left, top), size(right - left, bottom - top));
                window.paint_quad(fill(zone, color(c.alpha(tint))));
            }
        }
    }
}

impl Render for WaveView {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let session = self.session.read(cx);
        let plot = session.plot().filter(|p| !p.curves.is_empty()).cloned();
        let root = div()
            .id(SharedString::from(format!("waves-{}", self.large)))
            .role(gpui::Role::Group)
            .aria_label(t!("waves-title"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.key(event, window, cx)))
            .flex()
            .flex_col()
            .gap(px16(t.spacing.xs))
            .when(self.large, |d| {
                d.size_full().p(px16(t.spacing.md)).bg(color(t.colors.background))
            });
        let Some(plot) = plot else {
            return root
                .child(EmptyState::new(IconName::Waveform, t!("waves-none")).hint(t!("waves-none-hint")));
        };
        let appearance = t.appearance;
        let of = |net: &str| session.net_color(net, appearance).unwrap_or(t.colors.accent);
        let colors = Colors {
            curves: plot.curves.iter().map(|c| of(&c.net)).collect(),
            bands: plot.bands.iter().map(|b| of(&b.net)).collect(),
        };
        root.child(self.head(&plot, cx))
            .child(self.plot(&plot, colors.clone(), cx))
            .child(self.legend(&plot, &colors, cx))
    }
}
