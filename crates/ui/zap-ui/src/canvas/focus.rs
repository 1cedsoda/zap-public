//! The focus on a canvas (`zap_client::focus`): hover and double click set it, escape and the chip in the
//! canvas's toolbar end it.

use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels,
    Point, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use zap_base::num::Nm;
use zap_client::focus::{NetIndex, pick_for_focus};
use zap_client::look::copper_layer;
use zap_client::{BoardMode, Canvas, FocusTarget, Tool};
use zap_protocol::scene::Pick;
use zap_scene::{LayerId, NetColors};

use super::tools::text_width;
use super::{CanvasView, Mode, scene_color, sheet_theme};
use crate::kit::{ButtonSize, ColorSwatch, IconButton, IconName, Label, color, px16, theme};
use crate::model::focus_label;

impl CanvasView {
    pub(super) fn canvas(&self) -> Canvas {
        Canvas::from(&self.view)
    }

    /// The copper layer drawn in front, on the board.
    pub(super) fn front(&self, cx: &gpui::App) -> Option<LayerId> {
        let client = self.session.read(cx).client();
        self.is_board()
            .then(|| copper_layer(client.replica().scenes.get(&self.view)?, client.layout.layer))
            .flatten()
    }

    /// What a pick of this canvas puts in focus.
    fn target_of(&self, pick: &Pick, cx: &gpui::App) -> Option<FocusTarget> {
        let snapshot = self.session.read(cx).client().replica().scenes.get(&self.view)?;
        NetIndex::new(&snapshot.nets).target(pick)
    }

    /// The target under the pointer in 2D, copper areas only with `areas`.
    fn target_at(
        &self,
        position: Point<Pixels>,
        areas: bool,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<FocusTarget> {
        let world = self.world(position, window, cx)?;
        let tolerance = Nm(self.plan_camera(cx)?.nm_per_pixel.0.saturating_mul(4));
        let client = self.session.read(cx).client();
        let snapshot = client.replica().scenes.get(&self.view)?;
        let shown = client.view.shown(&self.view, self.front(cx));
        let pick = pick_for_focus(snapshot, world, tolerance, shown, areas)?;
        self.target_of(&pick, cx)
    }

    /// The pointer moved to `position`, or left. Only the select tool focuses: another tool's draft would be
    /// drawn over a sheet that dims with every wire it crosses.
    pub(super) fn hover_focus(
        &mut self,
        position: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let target = position
            .filter(|_| self.tool(cx) == Tool::Select)
            .and_then(|at| self.target_at(at, false, window, cx));
        let canvas = self.canvas();
        let other = match canvas {
            Canvas::Schematic | Canvas::File => Canvas::Board,
            Canvas::Board => Canvas::Schematic,
        };
        let changed = self.session.update(cx, |s, cx| {
            let focus = &mut s.client_mut().view.focus;
            let changed = focus.hover(canvas, target);
            // The other canvas is drawn again only when it shows this one's focus.
            if changed && focus.following(other) {
                cx.notify();
            }
            changed
        });
        if changed {
            self.changed(cx);
        }
    }

    /// Makes what lies at `position` the sticky focus (double click).
    pub(super) fn stick_at(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let target = self.target_at(position, true, window, cx);
        self.stick(target, cx);
    }

    /// Makes `pick` the sticky focus (a double click in 3D).
    pub(super) fn stick_pick(&mut self, pick: &Pick, cx: &mut Context<Self>) {
        let target = self.target_of(pick, cx);
        self.stick(target, cx);
    }

    fn stick(&mut self, target: Option<FocusTarget>, cx: &mut Context<Self>) {
        let Some(target) = target else { return };
        let canvas = self.canvas();
        self.session.update(cx, |s, cx| {
            s.client_mut().view.focus.stick(target, Some(canvas));
            cx.notify();
        });
        self.changed(cx);
    }

    /// Escape: ends the draft or tool in use, else the sticky focus this canvas shows.
    pub(super) fn escape(&mut self, cx: &mut Context<Self>) {
        let canvas = self.canvas();
        let ended = self.tool(cx) == Tool::Select
            && !self.session.read(cx).client().is_dragging()
            && self.session.update(cx, |s, cx| {
                let focus = &mut s.client_mut().view.focus;
                let ended = focus.sticky(canvas).is_some() && focus.clear();
                if ended {
                    cx.notify();
                }
                ended
            });
        if ended {
            self.changed(cx);
        } else {
            self.select_tool(cx);
        }
    }

    /// Whether this canvas shows the focus set in the other canvas too; the other of what it is now without `on`.
    pub fn follow(&mut self, on: Option<bool>, cx: &mut Context<Self>) {
        let canvas = self.canvas();
        self.session.update(cx, |s, cx| {
            let focus = &mut s.client_mut().view.focus;
            focus.set_following(canvas, on.unwrap_or(!focus.following(canvas)));
            cx.notify();
        });
        self.changed(cx);
    }

    /// The sticky focus and who set it, for the end of the toolbar, at most `room` wide; with its width.
    pub(super) fn focus_chip(
        &self,
        room: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(f32, AnyElement)> {
        let t = theme(cx);
        let client = self.session.read(cx).client();
        let canvas = self.canvas();
        let target = client.view.focus.sticky(canvas)?;
        let net = match target {
            FocusTarget::Net(name) => client.replica().scenes.get(&self.view).and_then(|s| {
                let index = NetIndex::new(&s.nets);
                s.nets.nets.get(index.at(name)?).map(|net| net.color)
            }),
            FocusTarget::Wiring(_) => None,
        };
        let net = net.map(|c| match canvas {
            Canvas::Board | Canvas::File => NetColors::on_board(c),
            Canvas::Schematic => sheet_theme(&t).color(c),
        });
        let label: SharedString = match client.view.focus.by() {
            Some(who) => t!("focus-by", focus = focus_label(target), by = who),
            None => focus_label(target),
        };
        let end = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.end_focus(cx);
            this.focus.focus(window, cx);
        });
        const SWATCH: u16 = 10;
        let gap = f32::from(t.spacing.xs);
        // The swatch, the button, the gaps, the padding and the border.
        let rest = net.map_or(0.0, |_| f32::from(SWATCH) + gap)
            + gap
            + f32::from(t.metrics.control_height * 3 / 4 + t.spacing.sm + 2);
        let text = text_width(&label, window, cx).min((room - rest).max(0.0));
        let chip = div()
            .id("focus-chip")
            .role(gpui::Role::Label)
            .aria_value(label.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px16(t.spacing.xs))
            .pl(px16(t.spacing.sm))
            .rounded(px16(t.radii.md))
            .border_1()
            .border_color(color(t.colors.accent))
            .when_some(net, |d, c| {
                d.child(
                    ColorSwatch::new(crate::theme::Rgba {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                        a: 255,
                    })
                    .size(SWATCH),
                )
            })
            .child(
                div()
                    .w(px(text))
                    .overflow_hidden()
                    .child(Label::new(label).truncate()),
            )
            .child(
                IconButton::new("focus-end", IconName::X, t!("focus-end"))
                    .size(ButtonSize::Small)
                    .on_click(end),
            )
            .into_any_element();
        Some((text + rest, chip))
    }
    /// Ends the focus, whichever canvas it was set in.
    pub fn end_focus(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.client_mut().view.focus.clear();
            cx.notify();
        });
        self.changed(cx);
    }

    /// Colors the board's copper by `mode`.
    pub fn set_board_mode(&mut self, mode: BoardMode, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.client_mut().view.board_mode = mode;
            cx.notify();
        });
        self.changed(cx);
    }

    /// Shows the scene as the view state says: copper by layer or net, the focus lit; then marks what is
    /// selected.
    pub(super) fn dress(&self, scene: &mut zap_scene::Scene, cx: &gpui::App) {
        use crate::model::overlay::{Mark, apply, with_alpha};
        use std::collections::BTreeSet;
        let t = theme(cx);
        let session = self.session.read(cx);
        let client = session.client();
        let Some(snapshot) = client.replica().scenes.get(&self.view) else {
            return;
        };
        let shown = client.view.focus.shown(self.canvas());
        let look = zap_client::look::Look {
            mode: client.view.board_mode,
            side: client.layout.layer,
            single: client.view.layers.single,
            focus: shown,
            selection: &client.view.selection,
            solid: self.mode == Mode::Orbit && session.has_solids(),
        };
        let lit = zap_client::look::apply(scene, snapshot, &look);

        let mut marks: Vec<Mark> = crate::model::status::presence_marks(client.replica(), client.info());
        let index = NetIndex::new(&snapshot.nets);
        // What is in focus shows its own colors; the mark of a selection would cover them.
        let (nets, others): (Vec<String>, Vec<String>) = client
            .view
            .selection
            .iter()
            .filter(|name| {
                index.at(name).is_none_or(|i| !lit.nets.contains(&i))
                    && shown != Some(&FocusTarget::Wiring((*name).clone()))
            })
            .cloned()
            .partition(|name| index.at(name).is_some());
        let accent = with_alpha(scene_color(t.colors.accent), 220);
        let names_of = |net: &String| -> Vec<String> {
            let known = session.drawn_net(net);
            known.map_or_else(|| vec![net.clone()], |n| n.names().cloned().collect())
        };
        for net in session.probes() {
            if let Some(c) = session.net_color(net, t.appearance) {
                marks.push(Mark {
                    names: names_of(net),
                    color: with_alpha(scene_color(c), 230),
                    on_copper: !self.is_board(),
                    except: BTreeSet::new(),
                    sources: BTreeSet::new(),
                });
            }
        }
        // What the statement at the code's cursor made shows alone: beside a selection of the same color nobody
        // could tell the two apart.
        let stated = client.view.stated.get(&self.view).cloned().unwrap_or_default();
        let by_net = self.is_board() && look.mode == BoardMode::Mixed;
        for (names, on_copper) in [(others, true), (nets, !by_net)] {
            if !names.is_empty() && stated.is_empty() {
                marks.push(Mark {
                    names,
                    color: accent,
                    on_copper,
                    except: lit.picks.clone(),
                    sources: BTreeSet::new(),
                });
            }
        }
        // While copper is drawn or dragged its preview is what counts, not the net it passes over.
        let is_drawing = client.layout.routing.draft.is_some() || client.layout.zone.is_some();
        let marks_hover = client.view.tool != Tool::Select && !is_drawing;
        if let (Some(hover), true) = (&self.hover, marks_hover) {
            marks.push(Mark {
                names: vec![hover.name.clone()],
                color: with_alpha(scene_color(t.colors.focus_ring), 150),
                on_copper: true,
                except: BTreeSet::new(),
                sources: BTreeSet::new(),
            });
        }
        if !stated.is_empty() {
            marks.push(Mark {
                names: Vec::new(),
                color: accent,
                on_copper: true,
                except: BTreeSet::new(),
                sources: stated,
            });
        }
        apply(scene, snapshot, &marks);
        if !self.is_board() {
            let tips = session.probes().iter().filter_map(|net| {
                let c = session.net_color(net, t.appearance)?;
                Some((names_of(net), scene_color(c)))
            });
            crate::model::overlay::probe_tips(scene, snapshot, tips, scene_color(t.colors.surface));
        }
    }
}
