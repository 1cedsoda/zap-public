//! The canvas by keyboard. The arrow keys move a crosshair over the sheet or the board, `]` and `[` take it
//! from part to part, `.` and `,` through the pins or pads of that part. On the board commands of the registry take it to
//! the tracks, nets and pads around it, or to one by name ([`CanvasView::walk_copper`]). Space clicks there with the tool in
//! use, `g` takes hold of what lies under it, so that the arrow keys drag it. Everything goes through the
//! pointer's own handlers, so a tool cannot do one thing by mouse and another by keyboard. Where the crosshair
//! is and what lies under it is announced to screen readers. In 3D the arrow keys turn the board.

use gpui::{
    App, Context, Div, InteractiveElement as _, IntoElement as _, KeyBinding, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, SharedString, Stateful,
    Styled as _, Window, div, point, prelude::FluentBuilder as _, px,
};
use zap_base::num::{Nm, Point2};
use zap_client::Tool;
use zap_client::layout::routing::route_tool;
use zap_client::layout::walk::{Copper, Stop};
use zap_protocol::scene::{Pick, PickKind};

use super::{CanvasView, FinishZone, Gesture, Mode, pan_orbit, rulers::length};
use crate::kit::{Announce, announced, color, theme};
use crate::model::{Selected, commands::primary, orbit, probe, within};

/// The key context while the canvas itself has the focus, not a button drawn over it: a button keeps Enter,
/// space and the arrow keys.
pub(super) const CONTEXT: &str = "ZapCanvasKeys";

/// Steps of a move with shift.
const FAR: i64 = 10;
/// Pixels one key press moves the view by.
const PAN: f32 = 60.0;
/// The crosshair stays this far inside the canvas; the view moves along.
const MARGIN: f32 = 24.0;

/// Moves the crosshair by steps (y up), or turns the board in 3D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct MoveCrosshair {
    dx: i64,
    dy: i64,
}

/// Moves the view towards a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct PanView {
    dx: i8,
    dy: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct ZoomView {
    closer: bool,
}

/// Takes the crosshair to the next or previous part, or pin of the part it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct Jump {
    pins: bool,
    forward: bool,
}

/// A click at the crosshair, with shift adding to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct ClickCrosshair {
    shift: bool,
}

/// Takes hold of what lies under the crosshair, or lets go of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct HoldCrosshair;

pub(super) fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    // macOS switches desktops with the ctrl-arrows.
    for (key, fast, view, dx, dy) in [
        ("left", "shift-left", primary!("left"), -1, 0),
        ("right", "shift-right", primary!("right"), 1, 0),
        ("up", "shift-up", primary!("up"), 0, 1),
        ("down", "shift-down", primary!("down"), 0, -1),
    ] {
        let far = MoveCrosshair {
            dx: dx * FAR,
            dy: dy * FAR,
        };
        let pan = PanView {
            dx: dx as i8,
            dy: dy as i8,
        };
        cx.bind_keys([
            KeyBinding::new(key, MoveCrosshair { dx, dy }, c),
            KeyBinding::new(fast, far, c),
            KeyBinding::new(view, pan, c),
        ]);
    }
    let jump = |pins, forward| Jump { pins, forward };
    cx.bind_keys([
        KeyBinding::new("]", jump(false, true), c),
        KeyBinding::new("[", jump(false, false), c),
        KeyBinding::new(".", jump(true, true), c),
        KeyBinding::new(",", jump(true, false), c),
        KeyBinding::new("space", ClickCrosshair { shift: false }, c),
        KeyBinding::new("shift-space", ClickCrosshair { shift: true }, c),
        KeyBinding::new("enter", FinishZone, c),
        KeyBinding::new("g", HoldCrosshair, c),
        KeyBinding::new("+", ZoomView { closer: true }, c),
        KeyBinding::new("=", ZoomView { closer: true }, c),
        KeyBinding::new("-", ZoomView { closer: false }, c),
    ]);
}

/// The keyboard's place on a canvas.
#[derive(Debug, Default)]
pub(super) struct Crosshair {
    /// Where it is, once a key moved it; a mouse press puts it away.
    at: Option<Point2>,
    /// It drags what it took hold of.
    held: bool,
    /// The part it was last taken to, whose pins `.` and `,` go through.
    part: Option<String>,
    /// The last thing announced.
    said: SharedString,
    /// What is hovered is what it points at, until the canvas loses the keyboard.
    pointing: bool,
    /// The copper it was last taken to; it stands there as long as it was not moved.
    walk: Option<Walk>,
}

/// A walk from copper to copper.
#[derive(Debug)]
struct Walk {
    /// `None` for copper asked for by name.
    kind: Option<Copper>,
    /// Where it began: what is next is what is nearest to here, not to the stop.
    from: Point2,
    stop: Stop,
}

impl Crosshair {
    fn walk(&self) -> Option<&Walk> {
        self.walk.as_ref().filter(|w| self.at == Some(w.stop.at))
    }
}

/// What a screen reader calls a pick: "pin mcu.vcc".
fn describe(pick: &Pick) -> String {
    let kind = match pick.kind {
        PickKind::Instance => "part",
        PickKind::Pin => "pin",
        PickKind::Pad => "pad",
        PickKind::Port => "port",
        PickKind::Net => "net",
        PickKind::Bus => "bus",
        PickKind::Board => return "board".to_owned(),
        PickKind::Affinity => return pick.name.clone(),
    };
    format!("{kind} {}", pick.name)
}

/// The entry after `current` in `names` (before it, backwards), around the ends; the first or last one when
/// `current` is not among them.
pub(super) fn neighbour(names: &[&str], current: Option<&str>, forward: bool) -> Option<usize> {
    let n = names.len();
    let at = current.and_then(|c| names.iter().position(|name| *name == c));
    match (n, at, forward) {
        (0, ..) => None,
        (_, None, true) => Some(0),
        (_, None, false) => Some(n - 1),
        (_, Some(i), true) => Some((i + 1) % n),
        (_, Some(i), false) => Some((i + n - 1) % n),
    }
}

impl CanvasView {
    /// What the canvas can do by keyboard, as its description for screen readers.
    pub(super) fn keyboard_help(&self) -> SharedString {
        match self.mode {
            Mode::Plan if self.is_board() => t!("canvas-help-board", canvas = t!("canvas-help")),
            Mode::Plan => t!("canvas-help"),
            Mode::Orbit => t!("canvas-help-3d"),
        }
    }

    /// Lets go of what the crosshair hovers once the keyboard went elsewhere, as the pointer does on leaving.
    pub(super) fn leave_crosshair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.contains_focused(window, cx) && std::mem::take(&mut self.crosshair.pointing) {
            cx.defer_in(window, |this, window, cx| {
                this.hover = None;
                this.pointer = None;
                this.hover_focus(None, window, cx);
                cx.notify();
            });
        }
    }

    /// The crosshair as drawn over the view, while the canvas has the keyboard.
    pub(super) fn crosshair_lines(&self, window: &Window, cx: &App) -> Vec<Div> {
        let accent = color(theme(cx).colors.accent_text);
        let origin = self.bounds.get().origin;
        let place = self
            .crosshair
            .at
            .filter(|_| self.mode == Mode::Plan && self.focus.is_focused(window))
            .and_then(|at| self.on_screen(at, window, cx))
            .map(|p| p - origin);
        let Some(p) = place else { return Vec::new() };
        let line = || div().absolute().bg(accent.opacity(0.55));
        let mark = div()
            .absolute()
            .left(p.x - px(5.))
            .top(p.y - px(5.))
            .size(px(11.))
            .border_2()
            .border_color(accent);
        vec![
            line().left(p.x).top_0().w(px(1.)).h_full(),
            line().top(p.y).left_0().h(px(1.)).w_full(),
            mark,
        ]
    }

    /// Adds the keyboard's handlers and announcements to the canvas.
    pub(super) fn with_keyboard(&self, canvas: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        canvas
            .on_action(
                cx.listener(|this, step: &MoveCrosshair, window, cx| this.move_crosshair(*step, window, cx)),
            )
            .on_action(cx.listener(|this, side: &PanView, _, cx| this.pan_view(*side, cx)))
            .on_action(
                cx.listener(|this, zoom: &ZoomView, window, cx| this.zoom_view(zoom.closer, window, cx)),
            )
            .on_action(cx.listener(|this, jump: &Jump, window, cx| this.jump(*jump, window, cx)))
            .on_action(cx.listener(|this, click: &ClickCrosshair, window, cx| {
                this.click_crosshair(click.shift, window, cx)
            }))
            .on_action(cx.listener(|this, _: &HoldCrosshair, window, cx| this.hold_crosshair(window, cx)))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.crosshair.at = None;
                this.crosshair.held = false;
            }))
            .when(!self.crosshair.said.is_empty(), |d| {
                d.child(
                    announced("canvas-said", self.crosshair.said.clone(), Announce::Politely)
                        .absolute()
                        .into_any_element(),
                )
            })
    }

    /// One step of the crosshair: what the view snaps to, so that it stays where a click takes effect.
    fn step(&self, cx: &App) -> i64 {
        self.grid_settings(cx).snap.0.max(1)
    }

    pub(super) fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.crosshair.said = text.into();
        cx.notify();
    }

    /// The window position of a world point.
    fn on_screen(&self, at: Point2, window: &Window, cx: &App) -> Option<Point<Pixels>> {
        let camera = self.plan_camera(cx)?;
        let (x, y) = crate::model::labels::to_screen(&camera, self.client_viewport(), at);
        let scale = window.scale_factor();
        Some(self.bounds.get().origin + point(px(x / scale), px(y / scale)))
    }

    /// Where the crosshair is, put on the grid point nearest the middle of the view when it is not shown yet.
    fn crosshair_at(&mut self, cx: &App) -> Option<Point2> {
        if self.crosshair.at.is_none() {
            let center = self.plan_camera(cx)?.center;
            let step = self.step(cx);
            let snap = |v: Nm| Nm((v.0 + step / 2).div_euclid(step) * step);
            self.crosshair.at = Some(Point2 {
                x: snap(center.x),
                y: snap(center.y),
            });
        }
        self.crosshair.at
    }

    /// Whether the crosshair is on screen and has the keyboard.
    pub(super) fn is_crosshair_shown(&self, window: &Window) -> bool {
        self.mode == Mode::Plan && self.crosshair.at.is_some() && self.focus.is_focused(window)
    }

    /// The crosshair's place, when `position` is where it is drawn.
    pub(super) fn at_crosshair(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Point2> {
        let at = self.crosshair.at?;
        (self.on_screen(at, window, cx) == Some(position)).then_some(at)
    }

    /// The copper the crosshair was taken to and stands on, when `position` is there: whatever is drawn over it, that is
    /// what a click means.
    pub(super) fn copper_stood_on(
        &self,
        position: Point<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Option<&Pick> {
        let walk = self.crosshair.walk()?;
        self.at_crosshair(position, window, cx)?;
        Some(&walk.stop.pick)
    }

    /// Takes the crosshair to the next copper of `kind`, or to the one before.
    pub(super) fn walk_copper(
        &mut self,
        kind: Copper,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // In 3D there is no crosshair.
        self.set_mode(Mode::Plan, cx);
        let Some(at) = self.crosshair_at(cx) else { return };
        let on = self.crosshair.walk().filter(|w| w.kind == Some(kind));
        let from = on.map_or(at, |w| w.from);
        let client = self.session.read(cx).client();
        match client.next_copper(kind, from, on.map(|w| &w.stop), forward) {
            Some(stop) => self.stand_on(Some(kind), from, stop, window, cx),
            None => self.say(t!("canvas-no-copper"), cx),
        }
    }

    /// Takes the crosshair to the copper of `net`, or to `pad`.
    pub(super) fn go_to_copper(
        &mut self,
        net: Option<&str>,
        pad: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_mode(Mode::Plan, cx);
        let Some(at) = self.crosshair_at(cx) else { return };
        let client = self.session.read(cx).client();
        let named = pad.and_then(|p| client.copper_of_pad(p));
        match named.or_else(|| client.copper_of_net(net?, at)) {
            Some(stop) => self.stand_on(None, at, stop, window, cx),
            None => self.say(t!("canvas-no-copper"), cx),
        }
    }

    fn stand_on(
        &mut self,
        kind: Option<Copper>,
        from: Point2,
        stop: Stop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = stop.at;
        self.session.read(cx).probe(&probe::stop_json(&stop.pick, at));
        self.crosshair.walk = Some(Walk { kind, from, stop });
        self.take_crosshair(at, window, cx);
    }

    fn move_crosshair(&mut self, by: MoveCrosshair, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Orbit {
            if let Some(camera) = self.orbit.as_mut() {
                orbit::orbit(camera, (by.dx * 20) as f32, (-by.dy * 20) as f32);
                self.dirty = true;
                cx.notify();
            }
            return;
        }
        let step = self.step(cx);
        let shown = self.crosshair.at.is_some();
        let Some(at) = self.crosshair_at(cx) else { return };
        // The first press only shows it: a step from a place nobody saw says nothing.
        let to = if shown {
            Point2 {
                x: Nm(at.x.0 + by.dx * step),
                y: Nm(at.y.0 + by.dy * step),
            }
        } else {
            at
        };
        self.take_crosshair(to, window, cx);
    }

    /// Puts the crosshair at `to`, moves the view along, and lets the canvas react as to the pointer there.
    fn take_crosshair(&mut self, to: Point2, window: &mut Window, cx: &mut Context<Self>) {
        self.crosshair.at = Some(to);
        let Some(position) = self.on_screen(to, window, cx) else {
            return;
        };
        let bounds = self.bounds.get();
        let inside = |v: Pixels, from: Pixels, to: Pixels| {
            let (low, high) = (from + px(MARGIN), to - px(MARGIN));
            if v < low {
                low - v
            } else if v > high {
                high - v
            } else {
                px(0.)
            }
        };
        let by = point(
            inside(position.x, bounds.left(), bounds.right()),
            inside(position.y, bounds.top(), bounds.bottom()),
        );
        if by != Point::default() {
            self.pan_pixels(by.x, by.y, window.scale_factor(), cx);
        }
        // The view moves by whole pixels.
        let position = self.on_screen(to, window, cx).unwrap_or(position + by);
        let event = MouseMoveEvent {
            position,
            pressed_button: self.crosshair.held.then_some(MouseButton::Left),
            modifiers: Modifiers::default(),
        };
        self.mouse_move(&event, window, cx);
        self.crosshair.pointing = true;
        let unit = self.grid_settings(cx).unit;
        let place = format!("x {}, y {}", length(to.x, unit), length(to.y, unit));
        let text = match self.under_crosshair(event.position, window, cx) {
            Some(pick) if !self.crosshair.held => format!("{}, {place}", describe(&pick)),
            _ => place,
        };
        self.say(text, cx);
    }

    /// What the tool in use would take at `position`.
    fn under_crosshair(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Pick> {
        let end = match self.tool(cx) {
            Tool::Wire | Tool::NoConnect => self.connect_end(position, window, cx),
            Tool::Near => self.pad_at(position, window, cx),
            tool if route_tool(tool).is_some() => self.route_pick(tool, position, window, cx),
            _ => None,
        };
        end.or_else(|| self.pick_2d(position, window, cx))
    }

    fn click_crosshair(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Orbit {
            return;
        }
        if self.crosshair.held {
            self.drop_held(window, cx);
            return;
        }
        let shown = self.crosshair.at.is_some();
        let Some(at) = self.crosshair_at(cx) else { return };
        if !shown {
            self.take_crosshair(at, window, cx);
            return;
        }
        self.press(shift, window, cx);
        self.release(shift, window, cx);
        let text = match self.session.read(cx).selected() {
            _ if self.tool(cx) == Tool::Measure => self.measure_words(cx),
            _ if self.tool(cx) != Tool::Select => match &self.session.read(cx).client().layout.message {
                Some(message) => crate::model::layout_message(message),
                None => t!("canvas-clicked"),
            },
            Some(Selected::Instance(p) | Selected::Net(p) | Selected::File(p) | Selected::Track(p)) => {
                t!("canvas-selected", name = p)
            }
            None => t!("canvas-selected-none"),
        };
        self.say(text, cx);
    }

    /// Whether Enter ends what a routing tool does: tuning and glossing always, a line that is drawn by mouse. By
    /// keyboard Enter puts its corners down.
    fn route_ready(&self, cx: &App) -> bool {
        let client = self.session.read(cx).client();
        let draws = client.layout.routing.draft.as_ref().is_some_and(|d| d.draws());
        route_tool(self.tool(cx)).is_some()
            && (client.is_route_ready() || draws && self.crosshair.at.is_none())
    }

    /// Enter: ends a zone that has its corners, or what is routed, else drops what is held or clicks.
    pub(super) fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tool(cx) == Tool::Zone && self.zone_ready(cx) {
            self.finish_zone(cx);
        } else if self.route_ready(cx) {
            self.board_edit(cx, |c| c.route_finish());
        } else {
            self.click_crosshair(false, window, cx);
        }
    }

    /// The menu key: the menu of the guide at the crosshair, else that of the selection.
    pub(super) fn menu_at_crosshair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.crosshair.at.filter(|_| self.mode == Mode::Plan);
        let position = at
            .and_then(|at| self.on_screen(at, window, cx))
            .unwrap_or_else(|| self.bounds.get().center());
        match self.guide_under(position, window, cx).filter(|_| at.is_some()) {
            Some(index) => self.guide_menu(index, position, window, cx),
            None => {
                let made = at.and_then(|_| self.made_under(position, window, cx));
                let made = made.or_else(|| self.made_selection(cx));
                self.menu_about(position, made, window, cx)
            }
        }
    }

    fn hold_crosshair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Orbit {
            return;
        }
        if self.crosshair.held {
            self.drop_held(window, cx);
            return;
        }
        if self.crosshair_at(cx).is_none() {
            return;
        }
        self.press(false, window, cx);
        if matches!(
            self.gesture,
            Some(
                Gesture::Part { .. }
                    | Gesture::Node { .. }
                    | Gesture::Copper { .. }
                    | Gesture::Zone { .. }
                    | Gesture::Guide { .. }
            )
        ) {
            self.crosshair.held = true;
            self.say(t!("canvas-holding"), cx);
        } else {
            self.gesture = None;
            self.say(t!("canvas-nothing-to-move"), cx);
        }
    }

    fn drop_held(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release(false, window, cx);
        self.crosshair.held = false;
        self.say(t!("canvas-dropped"), cx);
    }

    /// Escape: puts back what is held (`true`), else puts the crosshair away.
    pub(super) fn cancel_crosshair(&mut self, cx: &mut Context<Self>) -> bool {
        if !std::mem::take(&mut self.crosshair.held) {
            if self.tool(cx) == Tool::Select {
                self.crosshair.at = None;
            }
            return false;
        }
        if matches!(self.gesture.take(), Some(Gesture::Guide { .. })) {
            // A guide moves at once, there is no draft of it to drop.
            self.say(t!("canvas-dropped"), cx);
            return true;
        }
        self.session.update(cx, |s, _| {
            let client = s.client_mut();
            client.cancel_drag();
            client.layout.node_drag = None;
            client.cancel_track();
        });
        self.changed(cx);
        self.say(t!("canvas-cancelled"), cx);
        true
    }

    fn press(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(position) = self.crosshair.at.and_then(|at| self.on_screen(at, window, cx)) else {
            return;
        };
        let event = MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            click_count: 1,
            first_mouse: false,
        };
        self.mouse_down(&event, window, cx);
    }

    fn release(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(position) = self.crosshair.at.and_then(|at| self.on_screen(at, window, cx)) else {
            return;
        };
        let event = MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            click_count: 1,
        };
        self.mouse_up(&event, window, cx);
    }

    fn jump(&mut self, jump: Jump, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Orbit {
            return;
        }
        let Some(camera) = self.plan_camera(cx) else {
            return;
        };
        let kinds: &[PickKind] = match (jump.pins, self.is_schematic()) {
            (false, _) => &[PickKind::Instance],
            (true, true) => &[PickKind::Pin, PickKind::Port],
            (true, false) => &[PickKind::Pad],
        };
        let part = self.crosshair.part.clone();
        let found = {
            let session = self.session.read(cx);
            let Some(scene) = session.client().replica().scenes.get(&self.view) else {
                return;
            };
            let mut anchors = probe::anchors(scene, Nm(camera.nm_per_pixel.0.saturating_mul(2)), kinds);
            if let (true, Some(part)) = (jump.pins, &part) {
                anchors.retain(|a| within(&a.name, part));
            }
            anchors.sort_by(|a, b| crate::kit::natural_cmp(&a.name, &b.name));
            let names: Vec<&str> = anchors.iter().map(|a| a.name.as_str()).collect();
            let here = if jump.pins {
                anchors
                    .iter()
                    .find(|a| Some(a.at) == self.crosshair.at)
                    .map(|a| a.name.as_str())
            } else {
                part.as_deref()
            };
            neighbour(&names, here, jump.forward).map(|i| anchors[i].clone())
        };
        let Some(anchor) = found else {
            let what = if jump.pins {
                t!("canvas-no-pins")
            } else {
                t!("canvas-no-parts")
            };
            self.say(what, cx);
            return;
        };
        self.take_crosshair(anchor.at, window, cx);
        if !jump.pins {
            // A part's place can be that of its first pin, which is what lies there.
            self.say(t!("canvas-part", name = anchor.name), cx);
            self.crosshair.part = Some(anchor.name);
        }
    }

    fn pan_view(&mut self, side: PanView, cx: &mut Context<Self>) {
        // Towards the right the drawing moves left, as when it is dragged.
        let (dx, dy) = (-f32::from(side.dx) * PAN, f32::from(side.dy) * PAN);
        self.pan_pixels(px(dx), px(dy), 1.0, cx);
    }

    fn pan_pixels(&mut self, dx: Pixels, dy: Pixels, scale: f32, cx: &mut Context<Self>) {
        let (dx, dy) = (f32::from(dx) * scale, f32::from(dy) * scale);
        match self.mode {
            Mode::Plan => {
                let view = self.view.clone();
                self.session.update(cx, |s, _| {
                    s.client_mut()
                        .view
                        .pan(&view, dx.round() as i64, dy.round() as i64)
                });
            }
            Mode::Orbit => {
                if let Some(camera) = self.orbit.as_mut() {
                    pan_orbit(camera, dx, dy, self.viewport.height);
                }
            }
        }
        self.dirty = true;
        cx.notify();
    }

    fn zoom_view(&mut self, closer: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (num, den) = if closer { (5, 4) } else { (4, 5) };
        match self.mode {
            Mode::Plan => {
                let bounds = self.bounds.get();
                let at = self
                    .crosshair
                    .at
                    .and_then(|at| self.on_screen(at, window, cx))
                    .unwrap_or_else(|| bounds.center());
                let (x, y) = self.local(at, window);
                let (view, viewport) = (self.view.clone(), self.client_viewport());
                self.session.update(cx, |s, _| {
                    s.client_mut()
                        .view
                        .zoom(&view, num, den, (x.round() as i64, y.round() as i64), viewport)
                });
            }
            Mode::Orbit => {
                if let Some(camera) = self.orbit.as_mut() {
                    orbit::zoom(camera, den as f32 / num as f32);
                }
            }
        }
        self.dirty = true;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::neighbour;

    #[test]
    fn jumping_goes_around_and_starts_at_the_ends() {
        let names = ["c1", "r1", "u1"];
        assert_eq!(neighbour(&names, None, true), Some(0));
        assert_eq!(neighbour(&names, None, false), Some(2));
        assert_eq!(neighbour(&names, Some("c1"), true), Some(1));
        assert_eq!(neighbour(&names, Some("u1"), true), Some(0));
        assert_eq!(neighbour(&names, Some("c1"), false), Some(2));
        // A part that was deleted meanwhile.
        assert_eq!(neighbour(&names, Some("gone"), true), Some(0));
        assert_eq!(neighbour(&[], Some("c1"), true), None);
    }
}
