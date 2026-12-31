//! Local view state: per view a camera, the selection, the hovered object and the active tool. None of it
//! goes to the server except as presence; panning, zooming, hover and picking answer from the local scene.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_protocol::ViewKey;
use zap_protocol::scene::{LayerSnapshot, Pick, PickKind, SceneSnapshot};
use zap_scene::{Fill, Item, LayerId, LayerRole, PlanCamera, Shape, SourceId};

use crate::focus::FocusState;
use crate::grid::Grids;
use crate::layers::Layers;
use crate::look::BoardMode;
use crate::source::CodeCursor;

/// What a pointer gesture does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tool {
    /// Click selects, drag on a placed part moves it.
    #[default]
    Select,
    /// Drag pans.
    Pan,
    /// Schematic: a click on a pin starts a wire, clicks on the sheet add corners, a click on another pin
    /// or a net ends it.
    Wire,
    /// Schematic: the next click puts the part in hand down.
    Place,
    /// Board: a click on a pad or on copper starts a track, the router shows the way to the pointer, clicks put
    /// corners down, `v` changes the layer through a via, a click on a pad or on copper of the net ends it.
    Route,
    /// Board: clicks on pads of several nets, then as [`Tool::Route`] for all of them side by side.
    MultiRoute,
    /// Board: drags the segment, the corner or the via under the pointer; the others give way.
    Drag,
    /// Board: clicks take tracks in, enter gives them lobes up to the length asked for.
    Tune,
    /// Board: clicks take tracks in, enter smooths them.
    Gloss,
    /// Board: click a part, then the pad it belongs next to (`near(x, pin)`).
    Near,
    /// Board: drag a rectangle, or click the corners of a polygon, for a copper zone.
    Zone,
    /// Schematic: a click on a pin marks it as not connected.
    NoConnect,
    /// Shows what lies between two clicks. It changes nothing, so whoever may only look has it too.
    Measure,
}

/// A viewport in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewState {
    pub cameras: BTreeMap<ViewKey, PlanCamera>,
    /// The viewport a view was fitted in, until the camera is moved by hand: a pane that changes its size
    /// before that is fitted again.
    fitted: BTreeMap<ViewKey, Viewport>,
    /// Selected objects by design path.
    pub selection: BTreeSet<String>,
    pub hover: Option<Pick>,
    pub tool: Tool,
    /// The layers this window shows (a scene's own `visible` still holds).
    pub layers: Layers,
    /// The focus the canvases show.
    pub focus: FocusState,
    /// Grid, snap steps and guide lines.
    pub grids: Grids,
    /// What the measure tool holds and pinned.
    pub measuring: crate::measure::Measuring,
    /// What the board's copper is colored by.
    pub board_mode: BoardMode,
    /// Where the cursor of the code view in use is: what its statement made is lit in every view.
    pub code: Option<CodeCursor>,
    /// What that statement made in each view, as the server said last ([`crate::Client::refresh_stated`]).
    pub stated: BTreeMap<ViewKey, BTreeSet<SourceId>>,
}

impl ViewState {
    /// Lights nothing for the code any more; whether anything could be lit.
    pub fn forget_code(&mut self) -> bool {
        self.stated.clear();
        self.code.take().is_some()
    }
    /// The camera of `view`, fitted to `scene` when the view is seen for the first time, or when `viewport`
    /// changed and nobody moved the camera since it was fitted.
    pub fn camera(&mut self, view: &ViewKey, scene: &SceneSnapshot, viewport: Viewport) -> PlanCamera {
        if let Some(camera) = self.seen(view)
            && self.fitted.get(&*view.camera()).is_none_or(|v| *v == viewport)
        {
            return camera;
        }
        self.fit(view, scene, viewport);
        fit(scene, viewport)
    }

    /// Fits the camera of `view` to everything in `scene`.
    pub fn fit(&mut self, view: &ViewKey, scene: &SceneSnapshot, viewport: Viewport) {
        let view = view.camera().into_owned();
        self.cameras.insert(view.clone(), fit(scene, viewport));
        self.fitted.insert(view, viewport);
    }

    /// The camera of `view`, once it was seen.
    pub fn seen(&self, view: &ViewKey) -> Option<PlanCamera> {
        self.cameras.get(&*view.camera()).copied()
    }

    /// Looks at `view` with `camera` from now on.
    pub fn look(&mut self, view: &ViewKey, camera: PlanCamera) {
        let view = view.camera().into_owned();
        self.fitted.remove(&view);
        self.cameras.insert(view, camera);
    }

    /// Moves the camera by a pointer drag of `(dx, dy)` pixels (y down on screen).
    pub fn pan(&mut self, view: &ViewKey, dx: i64, dy: i64) {
        let view = &*view.camera();
        self.fitted.remove(view);
        if let Some(camera) = self.cameras.get_mut(view) {
            let step = camera.nm_per_pixel.0;
            camera.center.x = Nm(camera.center.x.0.saturating_sub(dx.saturating_mul(step)));
            camera.center.y = Nm(camera.center.y.0.saturating_add(dy.saturating_mul(step)));
        }
    }

    /// Zooms by `num / den` (2/1 zooms in twice) keeping the world point under the pixel `at` in place.
    pub fn zoom(&mut self, view: &ViewKey, num: i64, den: i64, at: (i64, i64), viewport: Viewport) {
        let Some(camera) = self.seen(view) else {
            return;
        };
        if num <= 0 || den <= 0 {
            return;
        }
        let anchor = to_world(&camera, at, viewport);
        let npp = (camera.nm_per_pixel.0.saturating_mul(den) / num).max(1);
        let mut next = PlanCamera::new(camera.center, Nm(npp));
        let moved = to_world(&next, at, viewport);
        next.center.x = Nm(next
            .center
            .x
            .0
            .saturating_add(anchor.x.0.saturating_sub(moved.x.0)));
        next.center.y = Nm(next
            .center
            .y
            .0
            .saturating_add(anchor.y.0.saturating_sub(moved.y.0)));
        self.look(view, next);
    }

    /// How the canvas of `view` shows its layers, with the copper layer `front` in front.
    pub fn shown(&self, view: &ViewKey, front: Option<LayerId>) -> Shown<'_> {
        Shown {
            front,
            single: self.layers.single && *view == ViewKey::Board,
            hidden: self.layers.hidden(view),
        }
    }
    /// Selects only `path`, or nothing.
    pub fn select(&mut self, path: Option<String>) {
        self.selection.clear();
        self.selection.extend(path);
    }
}

fn fit(scene: &SceneSnapshot, viewport: Viewport) -> PlanCamera {
    match scene.to_scene().bounds_2d() {
        // A margin of a thirtieth on each side: nothing touches the rulers.
        Some((min, max)) => PlanCamera::fit(
            min,
            max,
            viewport.width - viewport.width / 15,
            viewport.height - viewport.height / 15,
        ),
        // An empty view (a new sheet): about 50 mm across a canvas of 1000 pixels around the origin.
        None => PlanCamera::new(Point2::ORIGIN, Nm(50_000)),
    }
}

/// The world point under pixel `(x, y)` (origin top left, y down) of an unrotated camera; a mirrored camera
/// flips x.
pub fn to_world(camera: &PlanCamera, (x, y): (i64, i64), viewport: Viewport) -> Point2 {
    let npp = camera.nm_per_pixel.0;
    let dx = x
        .saturating_sub(i64::from(viewport.width) / 2)
        .saturating_mul(npp);
    let dy = y
        .saturating_sub(i64::from(viewport.height) / 2)
        .saturating_mul(npp);
    let dx = if camera.mirror { dx.saturating_neg() } else { dx };
    Point2 {
        x: Nm(camera.center.x.0.saturating_add(dx)),
        y: Nm(camera.center.y.0.saturating_sub(dy)),
    }
}

/// How a canvas shows the layers of its scene, for picking what the pointer sees.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown<'a> {
    /// The copper layer drawn in front of the other copper ([`crate::look::Look::side`]).
    pub front: Option<LayerId>,
    /// The other copper is dimmed, and nobody takes hold of it.
    pub single: bool,
    /// The layers left out ([`Layers::hidden`]).
    pub hidden: Option<&'a BTreeSet<LayerId>>,
}

impl Shown<'_> {
    pub(crate) fn hides(&self, layer: &LayerSnapshot) -> bool {
        let is_dimmed = self.single && layer.info.role == LayerRole::Copper && Some(layer.id) != self.front;
        is_dimmed || self.hidden.is_some_and(|hidden| hidden.contains(&layer.id))
    }
}

/// The topmost pickable thing at `point` on the visible layers, within `tolerance`.
pub fn pick_at(scene: &SceneSnapshot, point: Point2, tolerance: Nm, shown: Shown<'_>) -> Option<Pick> {
    scene
        .pick(item_at(scene, point, tolerance, shown)?.pick?)
        .cloned()
}

/// The item [`pick_at`] picks.
pub(crate) fn item_at<'a>(
    scene: &'a SceneSnapshot,
    point: Point2,
    tolerance: Nm,
    shown: Shown<'_>,
) -> Option<&'a Item> {
    let mut layers: Vec<_> = scene
        .layers
        .iter()
        .filter(|l| l.info.visible && !shown.hides(l))
        .collect();
    let copper = layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Copper)
        .map(|l| l.info.z)
        .max();
    layers.sort_by_key(|l| match copper {
        Some(top) if Some(l.id) == shown.front => (top, true, l.id),
        _ => (l.info.z, false, l.id),
    });
    for layer in layers.into_iter().rev() {
        for group in layer.groups.iter().rev() {
            for item in group.items.iter().rev() {
                if let Some(id) = item.pick
                    && hits(item, point, tolerance.0)
                    && scene.pick(id).is_some()
                {
                    return Some(item);
                }
            }
        }
    }
    None
}

/// The topmost pick of one of `kinds` at `point`, looking through everything else: a tool that connects
/// pins finds a pin under the body that is drawn over its end.
pub fn pick_kind_at(
    scene: &SceneSnapshot,
    point: Point2,
    tolerance: Nm,
    kinds: &[PickKind],
    shown: Shown<'_>,
) -> Option<Pick> {
    let visible = scene.layers.iter().filter(|l| l.info.visible && !shown.hides(l));
    let mut layers: Vec<_> = visible.collect();
    layers.sort_by_key(|l| (l.info.z, l.id));
    for layer in layers.into_iter().rev() {
        for group in layer.groups.iter().rev() {
            for item in group.items.iter().rev() {
                if let Some(id) = item.pick
                    && let Some(pick) = scene.pick(id)
                    && kinds.contains(&pick.kind)
                    && hits(item, point, tolerance.0)
                {
                    return Some(pick.clone());
                }
            }
        }
    }
    None
}

/// Like [`pick_kind_at`], but of what is in reach the nearest, and a line before a text: the number over a lead covers
/// the lead beside it.
pub fn nearest_kind_at(
    scene: &SceneSnapshot,
    point: Point2,
    tolerance: Nm,
    kinds: &[PickKind],
    shown: Shown<'_>,
) -> Option<Pick> {
    const STEPS: i64 = 4;
    let ends: Vec<(&Item, &Pick)> = scene
        .layers
        .iter()
        .filter(|l| l.info.visible && !shown.hides(l))
        .flat_map(|l| l.groups.iter().flat_map(|g| g.items.iter()))
        .filter_map(|item| Some((item, scene.pick(item.pick?)?)))
        .filter(|(item, pick)| kinds.contains(&pick.kind) && !matches!(item.shape, Shape::Text(_)))
        .collect();
    (0..=STEPS)
        .find_map(|step| {
            let reach = tolerance.0.saturating_mul(step) / STEPS;
            ends.iter().rev().find(|(item, _)| hits(item, point, reach))
        })
        .map(|(_, pick)| (*pick).clone())
        .or_else(|| pick_kind_at(scene, point, tolerance, kinds, shown))
}
/// Whether `item` covers `p` within `tol`. Arcs count as their full circle and text as the box it covers
/// ([`zap_scene::Text::bounds`]).
pub fn hits(item: &Item, p: Point2, tol: i64) -> bool {
    match &item.shape {
        Shape::Circle(c) => {
            let d2 = dist2(p, c.center);
            let r = c.radius.0.saturating_abs();
            match item.style.fill {
                Fill::Solid => d2 <= sq(r.saturating_add(tol)),
                Fill::Outline { width } => ring(d2, r, width.0.saturating_abs() / 2 + tol),
            }
        }
        Shape::Arc(a) => ring(
            dist2(p, a.center),
            a.radius.0.saturating_abs(),
            a.width.0.saturating_abs() / 2 + tol,
        ),
        Shape::Polyline(line) => {
            let reach = line.width.0.saturating_abs() / 2 + tol;
            let mut segments: Vec<(Point2, Point2)> = line.points.windows(2).map(|w| (w[0], w[1])).collect();
            if line.closed
                && let (Some(first), Some(last)) = (line.points.first(), line.points.last())
            {
                segments.push((*last, *first));
            }
            if line.points.len() == 1 {
                return line.points.first().is_some_and(|q| dist2(p, *q) <= sq(reach));
            }
            segments.iter().any(|(a, b)| near_segment(p, *a, *b, reach))
        }
        Shape::Polygon(polygon) => {
            let edge = match item.style.fill {
                Fill::Solid => tol,
                Fill::Outline { width } => width.0.saturating_abs() / 2 + tol,
            };
            let near_edge = polygon
                .outer
                .iter()
                .zip(polygon.outer.iter().cycle().skip(1))
                .any(|(a, b)| near_segment(p, *a, *b, edge));
            near_edge
                || (item.style.fill == Fill::Solid
                    && inside(&polygon.outer, p)
                    && !polygon.holes.iter().any(|h| inside(h, p)))
        }
        Shape::Text(text) => {
            let (min, max) = text.bounds();
            (min.x.0.saturating_sub(tol)..=max.x.0.saturating_add(tol)).contains(&p.x.0)
                && (min.y.0.saturating_sub(tol)..=max.y.0.saturating_add(tol)).contains(&p.y.0)
        }
    }
}

fn sq(v: i64) -> i128 {
    i128::from(v) * i128::from(v)
}

fn dist2(a: Point2, b: Point2) -> i128 {
    sq(a.x.0.saturating_sub(b.x.0)) + sq(a.y.0.saturating_sub(b.y.0))
}

fn ring(d2: i128, r: i64, half: i64) -> bool {
    let lo = r.saturating_sub(half).max(0);
    d2 >= sq(lo) && d2 <= sq(r.saturating_add(half))
}

/// Whether `p` is within `reach` of the segment `a..b` (exact, in integers).
fn near_segment(p: Point2, a: Point2, b: Point2, reach: i64) -> bool {
    let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
    let (bx, by) = (i128::from(b.x.0), i128::from(b.y.0));
    let (px, py) = (i128::from(p.x.0), i128::from(p.y.0));
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let dot = (px - ax) * dx + (py - ay) * dy;
    if len2 == 0 || dot <= 0 {
        return dist2(p, a) <= sq(reach);
    }
    if dot >= len2 {
        return dist2(p, b) <= sq(reach);
    }
    let cross = dx * (py - ay) - dy * (px - ax);
    // cross² / len2 <= reach²; the products stay far below i128's range for coordinates within a few meters.
    match (cross.checked_mul(cross), sq(reach).checked_mul(len2)) {
        (Some(lhs), Some(rhs)) => lhs <= rhs,
        _ => false,
    }
}

/// Twice the area of `ring`.
pub(crate) fn area2(ring: &[Point2]) -> i128 {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0))
        .sum::<i128>()
        .abs()
}

/// Even-odd point in polygon.
pub(crate) fn inside(ring: &[Point2], p: Point2) -> bool {
    let mut odd = false;
    let n = ring.len();
    for i in 0..n {
        let (Some(a), Some(b)) = (ring.get(i), ring.get((i + n - 1) % n)) else {
            continue;
        };
        let (ay, by) = (a.y.0, b.y.0);
        if (ay > p.y.0) != (by > p.y.0) {
            // x of the edge at p.y, compared without division: (p.x - a.x) * (b.y - a.y) vs (b.x - a.x) * (p.y - a.y)
            let lhs = i128::from(p.x.0 - a.x.0) * i128::from(by - ay);
            let rhs = i128::from(b.x.0 - a.x.0) * i128::from(p.y.0 - ay);
            let left = if by > ay { lhs < rhs } else { lhs > rhs };
            if left {
                odd = !odd;
            }
        }
    }
    odd
}
