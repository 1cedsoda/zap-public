//! The frame of a 2D canvas: rulers along its top and left edge, the guide lines dragged out of them, and the
//! menus of its grid and snap steps (docs 19, "Canvas quality").

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement as _,
    MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point, SharedString,
    StatefulInteractiveElement as _, Styled as _, TextAlign, TextRun, Window, canvas, div, fill, point, px,
    size,
};
use zap_base::grid::{GridChoice, GridStyle, LengthUnit, SHEET_RASTER};
use zap_base::num::{Nm, Point2};
use zap_client::grid::{GridSettings, Guide, GuideAxis};
use zap_scene::Grid;

use super::{CanvasEvent, CanvasView, Gesture, Mode, scene_color};
use crate::kit::{MenuItem, color, theme};
use crate::model::ruler::{self, Scale, Tick};

/// The thickness of the top ruler.
pub(super) const TOP: f32 = 22.0;
/// The thickness of the left ruler: its labels are written across it.
pub(super) const LEFT: f32 = 42.0;

const LABEL_SIZE: f32 = 10.0;
/// How near the pointer takes hold of a guide, in logical pixels.
const GRIP: f32 = 4.0;

/// What a ruler shows, along its own direction in logical pixels.
struct Strip {
    /// The left ruler.
    upright: bool,
    ticks: Vec<Tick>,
    selection: Option<(f32, f32)>,
    guides: Vec<f32>,
    cursor: Option<f32>,
}

struct Paint {
    text: Hsla,
    tick: Hsla,
    accent: Hsla,
    selection: Hsla,
}

impl CanvasView {
    pub(super) fn grid_settings(&self, cx: &App) -> GridSettings {
        self.session
            .read(cx)
            .client()
            .view
            .grids
            .settings((&self.view).into())
    }

    /// The grid of the scene, as this view's settings have it.
    pub(super) fn scene_grid(&self, cx: &App) -> Option<Grid> {
        let t = theme(cx);
        let settings = self.grid_settings(cx);
        let tint = if self.is_schematic() {
            t.eda.schematic.grid
        } else {
            t.eda.layers.grid
        };
        (settings.visible && self.mode == Mode::Plan).then(|| Grid {
            pitch: settings.step,
            origin: Point2::ORIGIN,
            color: scene_color(tint),
            width: Nm(settings.step.0 / 20),
            dots: settings.style == GridStyle::Dots,
        })
    }

    /// Changes what this window states about the grid of this kind of view, and has it saved.
    pub(super) fn choose_grid(&mut self, change: impl FnOnce(&mut GridChoice), cx: &mut Context<Self>) {
        let canvas = (&self.view).into();
        self.session.update(cx, |s, cx| {
            change(s.client_mut().view.grids.own_mut(canvas));
            cx.notify();
        });
        self.changed(cx);
        cx.emit(CanvasEvent::Arranged);
    }

    pub fn toggle_grid_style(&mut self, cx: &mut Context<Self>) {
        let style = match self.grid_settings(cx).style {
            GridStyle::Dots => GridStyle::Lines,
            GridStyle::Lines => GridStyle::Dots,
        };
        self.choose_grid(|g| g.style = Some(style), cx);
    }

    pub fn next_unit(&mut self, cx: &mut Context<Self>) {
        let unit = self.grid_settings(cx).unit.next();
        self.choose_grid(|g| g.unit = Some(unit), cx);
    }

    /// Changes the guides of this view, and has the pinned ones saved.
    fn change_guides(&mut self, change: impl FnOnce(&mut Vec<Guide>), cx: &mut Context<Self>) {
        let view = self.view.clone();
        self.session.update(cx, |s, _| {
            change(s.client_mut().view.grids.guides.entry(view).or_default());
        });
        cx.notify();
        cx.emit(CanvasEvent::Arranged);
    }

    pub fn clear_guides(&mut self, cx: &mut Context<Self>) {
        self.change_guides(Vec::clear, cx);
    }

    /// The guide under `position`, by its place in the list.
    pub(super) fn guide_under(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<usize> {
        if self.mode != Mode::Plan || !self.bounds.get().contains(&position) {
            return None;
        }
        let at = self.world(position, window, cx)?;
        let reach = f64::from(GRIP * window.scale_factor()) * self.plan_camera(cx)?.nm_per_pixel.0 as f64;
        let grids = &self.session.read(cx).client().view.grids;
        grids.guide_at(&self.view, at, Nm(reach as i64))
    }

    fn guide(&self, index: usize, cx: &App) -> Option<Guide> {
        let grids = &self.session.read(cx).client().view.grids;
        grids.guides(&self.view).get(index).copied()
    }

    /// Takes hold of the guide under `position`; a pinned one stays where it is.
    pub(super) fn grab_guide(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.guide_under(position, window, cx) else {
            return false;
        };
        if self.guide(index, cx).is_none_or(|g| g.pinned) {
            return false;
        }
        self.gesture = Some(Gesture::Guide { index });
        true
    }

    /// A press on a ruler: a new guide along it follows the pointer.
    fn pull_guide(
        &mut self,
        axis: GuideAxis,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.world(event.position, window, cx).is_none() {
            return;
        }
        self.focus.focus(window, cx);
        let view = self.view.clone();
        let index = self.session.update(cx, |s, _| {
            let guides = s.client_mut().view.grids.guides.entry(view).or_default();
            guides.push(Guide {
                axis,
                at: Nm::ZERO,
                pinned: false,
            });
            guides.len() - 1
        });
        self.gesture = Some(Gesture::Guide { index });
        self.move_guide(index, event.position, window, cx);
    }

    /// The guide `index` goes to the snap step nearest to `position`.
    pub(super) fn move_guide(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.world(position, window, cx) else {
            return;
        };
        let step = self.grid_settings(cx).snap;
        let view = self.view.clone();
        self.session.update(cx, |s, _| {
            let guides = s.client_mut().view.grids.guides.entry(view).or_default();
            if let Some(guide) = guides.get_mut(index) {
                let value = match guide.axis {
                    GuideAxis::X => at.x,
                    GuideAxis::Y => at.y,
                };
                guide.at = zap_base::grid::snap(value, step);
            }
        });
        cx.notify();
    }

    /// Lets go of the guide `index`: over the rulers it goes away.
    pub(super) fn drop_guide(&mut self, index: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        let inside = self.bounds.get().contains(&position);
        self.change_guides(
            |guides| {
                if !inside && index < guides.len() {
                    guides.remove(index);
                }
            },
            cx,
        );
    }

    /// The menu of the guide `index`.
    pub(super) fn guide_menu(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(guide) = self.guide(index, cx) else {
            return;
        };
        let (axis, unit) = (
            match guide.axis {
                GuideAxis::X => "x",
                GuideAxis::Y => "y",
            },
            self.grid_settings(cx).unit,
        );
        let items = vec![
            MenuItem::Header(t!(
                "guide-at",
                axis = axis,
                at = unit.format(guide.at),
                unit = unit.name()
            )),
            self.item(t!("guide-pin"), cx, move |this, cx| {
                this.change_guides(
                    |guides| {
                        if let Some(g) = guides.get_mut(index) {
                            g.pinned = !g.pinned;
                        }
                    },
                    cx,
                )
            })
            .checked(guide.pinned),
            self.item(t!("guide-remove"), cx, move |this, cx| {
                this.change_guides(
                    |guides| {
                        if index < guides.len() {
                            guides.remove(index);
                        }
                    },
                    cx,
                )
            }),
            self.item(t!("guide-remove-all"), cx, |this, cx| this.clear_guides(cx)),
        ];
        self.show_menu(items, position, window, cx);
    }

    /// A menu entry that acts on this canvas.
    fn item(
        &self,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> MenuItem {
        let this = cx.entity().downgrade();
        MenuItem::action(label, move |_, cx| {
            let _ = this.update(cx, |this, cx| act(this, cx));
        })
    }

    pub(super) fn grid_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.grid_settings(cx);
        let mut items = vec![MenuItem::Header(t!("grid-step"))];
        for &step in ruler::steps(self.is_schematic(), now.unit) {
            items.push(
                self.item(length(step, now.unit), cx, move |this, cx| {
                    this.choose_grid(|g| (g.step, g.visible) = (Some(step), Some(true)), cx)
                })
                .checked(step == now.step),
            );
        }
        items.push(MenuItem::Separator);
        for (label, style) in [
            (t!("grid-dots"), GridStyle::Dots),
            (t!("grid-lines"), GridStyle::Lines),
        ] {
            items.push(
                self.item(label, cx, move |this, cx| {
                    this.choose_grid(|g| (g.style, g.visible) = (Some(style), Some(true)), cx)
                })
                .checked(style == now.style),
            );
        }
        items.push(
            self.item(t!("grid-show"), cx, move |this, cx| {
                this.choose_grid(|g| g.visible = Some(!now.visible), cx)
            })
            .checked(now.visible),
        );
        items.push(MenuItem::Separator);
        items.push(MenuItem::Header(t!("grid-unit")));
        for unit in LengthUnit::ALL {
            items.push(
                self.item(unit.name(), cx, move |this, cx| {
                    this.choose_grid(|g| g.unit = Some(unit), cx)
                })
                .checked(unit == now.unit),
            );
        }
        self.show_menu(items, at, window, cx);
    }

    pub(super) fn snap_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.grid_settings(cx);
        let mut items = vec![MenuItem::Header(t!("snap-step"))];
        for &step in ruler::steps(self.is_schematic(), now.unit) {
            if self.is_schematic() && step.0 % SHEET_RASTER.0 != 0 {
                continue;
            }
            items.push(
                self.item(length(step, now.unit), cx, move |this, cx| {
                    this.choose_grid(|g| g.snap = Some(step), cx)
                })
                .checked(step == now.snap),
            );
        }
        self.show_menu(items, at, window, cx);
    }

    /// Where the pointer is, for the canvas's corner.
    pub(super) fn pointer_text(&self, window: &Window, cx: &App) -> Option<String> {
        let position = self.pointer.filter(|p| self.bounds.get().contains(p))?;
        if self.mode != Mode::Plan {
            return None;
        }
        let at = self.world(position, window, cx)?;
        let unit = self.grid_settings(cx).unit;
        // As fine as a pixel shows, not the digits below it.
        let pixel = f64::from(window.scale_factor()) * self.plan_camera(cx)?.nm_per_pixel.0 as f64;
        let mut digit = unit.nm();
        while digit % 10 == 0 && digit as f64 > pixel {
            digit /= 10;
        }
        let round = |v: Nm| unit.format(zap_base::grid::snap(v, Nm(digit)));
        Some(format!("{}, {} {}", round(at.x), round(at.y), unit.name()))
    }

    /// The rulers and the corner between them; nothing in 3D.
    pub(super) fn rulers(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.mode != Mode::Plan {
            return Vec::new();
        }
        let t = theme(cx);
        let unit = self.grid_settings(cx).unit;
        let accent = color(t.colors.accent);
        let paint = || Paint {
            text: color(t.colors.text_muted),
            tick: color(t.colors.border_strong),
            accent,
            selection: Hsla {
                a: accent.a * 0.35,
                ..accent
            },
        };
        let scales = self
            .plan_camera(cx)
            .filter(|_| self.scene.is_some())
            .map(|camera| Scale::of(&camera, self.client_viewport(), window.scale_factor()));
        let origin = self.bounds.get().origin;
        let guides = self.session.read(cx).client().view.grids.guides(&self.view);
        let strip = |upright: bool| {
            let Some((x, y)) = scales else {
                return Strip {
                    upright,
                    ticks: Vec::new(),
                    selection: None,
                    guides: Vec::new(),
                    cursor: None,
                };
            };
            let (scale, axis) = if upright {
                (y, GuideAxis::Y)
            } else {
                (x, GuideAxis::X)
            };
            Strip {
                upright,
                ticks: scale.ticks(unit),
                selection: self.extent.map(|(min, max)| {
                    let (a, b) = if upright { (min.y, max.y) } else { (min.x, max.x) };
                    let (a, b) = (scale.at(a), scale.at(b));
                    (a.min(b), a.max(b))
                }),
                guides: guides
                    .iter()
                    .filter(|g| g.axis == axis)
                    .map(|g| scale.at(g.at))
                    .collect(),
                cursor: self
                    .pointer
                    .map(|p| f32::from(if upright { p.y - origin.y } else { p.x - origin.x })),
            }
        };
        let (top, left) = (strip(false), strip(true));
        let (top_paint, left_paint) = (paint(), paint());
        let ruler = |id: &'static str, name: SharedString| {
            div()
                .id(id)
                .aria_label(name)
                .absolute()
                .bg(color(t.colors.surface))
                .border_color(color(t.colors.border))
                .occlude()
        };
        vec![
            ruler("ruler-top", t!("ruler-horizontal"))
                .top_0()
                .left(px(LEFT))
                .right_0()
                .h(px(TOP))
                .border_b_1()
                .cursor_row_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e, window, cx| this.pull_guide(GuideAxis::Y, e, window, cx)),
                )
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, (), window, cx| paint_strip(b, &top, &top_paint, window, cx),
                    )
                    .size_full(),
                )
                .into_any_element(),
            ruler("ruler-left", t!("ruler-vertical"))
                .top(px(TOP))
                .left_0()
                .bottom_0()
                .w(px(LEFT))
                .border_r_1()
                .cursor_col_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e, window, cx| this.pull_guide(GuideAxis::X, e, window, cx)),
                )
                .child(
                    canvas(
                        |_, _, _| {},
                        move |b, (), window, cx| paint_strip(b, &left, &left_paint, window, cx),
                    )
                    .size_full(),
                )
                .into_any_element(),
            div()
                .id("ruler-unit")
                .role(gpui::Role::Button)
                .aria_label(t!("ruler-unit", unit = unit.name()))
                .absolute()
                .top_0()
                .left_0()
                .w(px(LEFT))
                .h(px(TOP))
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .bg(color(t.colors.surface))
                .border_r_1()
                .border_b_1()
                .border_color(color(t.colors.border))
                .text_size(px(LABEL_SIZE))
                .text_color(color(t.colors.text_muted))
                .cursor_pointer()
                .hover(|d| d.text_color(color(t.colors.text)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.next_unit(cx)))
                .child(unit.name())
                .into_any_element(),
        ]
    }

    /// The guides over the canvas.
    pub(super) fn guide_lines(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        if self.mode != Mode::Plan {
            return None;
        }
        let guides = self.session.read(cx).client().view.grids.guides(&self.view);
        if guides.is_empty() {
            return None;
        }
        let (x, y) = Scale::of(
            &self.plan_camera(cx)?,
            self.client_viewport(),
            window.scale_factor(),
        );
        let line = color(theme(cx).colors.accent_text);
        let lines: Vec<(bool, f32, bool)> = guides
            .iter()
            .map(|g| match g.axis {
                GuideAxis::X => (true, x.at(g.at), g.pinned),
                GuideAxis::Y => (false, y.at(g.at), g.pinned),
            })
            .collect();
        Some(
            canvas(
                |_, _, _| {},
                move |b, (), window, _| {
                    for (upright, at, pinned) in &lines {
                        let length = f32::from(if *upright { b.size.height } else { b.size.width });
                        // Dashed until pinned.
                        let (dash, gap) = if *pinned {
                            (length.max(1.0), 0.0)
                        } else {
                            (6.0, 4.0)
                        };
                        let mut from = 0.0;
                        while from < length {
                            let long = dash.min(length - from);
                            let (offset, extent) = if *upright {
                                (point(px(*at), px(from)), size(px(1.), px(long)))
                            } else {
                                (point(px(from), px(*at)), size(px(long), px(1.)))
                            };
                            if *at >= 0.0 {
                                window.paint_quad(fill(Bounds::new(b.origin + offset, extent), line));
                            }
                            from += dash + gap;
                        }
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// The pointer over a guide it can move.
    pub(super) fn guide_cursor(&self, window: &Window, cx: &App) -> Option<GuideAxis> {
        let index = match self.gesture {
            Some(Gesture::Guide { index }) => Some(index),
            Some(_) => None,
            None => self
                .pointer
                .and_then(|p| self.guide_under(p, window, cx))
                .filter(|i| self.guide(*i, cx).is_some_and(|g| !g.pinned)),
        }?;
        Some(self.guide(index, cx)?.axis)
    }
}

pub(super) fn length(step: Nm, unit: LengthUnit) -> String {
    format!("{} {}", unit.format(step), unit.name())
}

/// Paints a ruler: the selection's extent, ticks with their labels, guides, the pointer.
fn paint_strip(b: Bounds<Pixels>, strip: &Strip, paint: &Paint, window: &mut Window, cx: &mut App) {
    let (length, depth) = if strip.upright {
        (f32::from(b.size.height), f32::from(b.size.width))
    } else {
        (f32::from(b.size.width), f32::from(b.size.height))
    };
    // `from..to` along the ruler, `deep` pixels in from the canvas's edge.
    let quad = |from: f32, to: f32, deep: f32, tint: Hsla, window: &mut Window| {
        let (from, to) = (from.max(0.0), to.min(length));
        if from >= to {
            return;
        }
        let (offset, extent) = if strip.upright {
            (point(px(depth - deep), px(from)), size(px(deep), px(to - from)))
        } else {
            (point(px(from), px(depth - deep)), size(px(to - from), px(deep)))
        };
        window.paint_quad(fill(Bounds::new(b.origin + offset, extent), tint));
    };
    window.with_content_mask(Some(gpui::ContentMask { bounds: b }), |window| {
        if let Some((from, to)) = strip.selection {
            quad(from, to.max(from + 2.0), depth, paint.selection, window);
        }
        let font = window.text_style().font();
        for tick in &strip.ticks {
            let deep = match (&tick.label, tick.half) {
                (Some(_), _) => 7.0,
                (None, true) => 5.0,
                (None, false) => 3.0,
            };
            quad(tick.at, tick.at + 1.0, deep, paint.tick, window);
            let Some(label) = &tick.label else { continue };
            let run = TextRun {
                len: label.len(),
                font: font.clone(),
                color: paint.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(label.clone().into(), px(LABEL_SIZE), &[run], None);
            let width = f32::from(line.width());
            let height = LABEL_SIZE + 2.0;
            let at = if strip.upright {
                (depth - 9.0 - width, tick.at - height / 2.0)
            } else {
                (tick.at - width / 2.0, 1.0)
            };
            // Whole pixels: a label between two is blurred.
            let origin = b.origin + point(px(at.0.round()), px(at.1.round()));
            let _ = line.paint(origin, px(height), TextAlign::Left, None, window, cx);
        }
        for at in &strip.guides {
            quad(at - 1.0, at + 2.0, 7.0, paint.accent, window);
        }
        if let Some(at) = strip.cursor {
            quad(at, at + 1.0, depth, paint.accent, window);
        }
    });
}
