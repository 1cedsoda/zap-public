//! 2D primitives to triangles. Pure: no GPU, testable on its own. Areas and glyph outlines are triangulated by
//! lyon; strokes become one quad per segment that `flat.wgsl` widens and shades by the distance to the
//! segment, discs a stroke of no length; small text one quad per glyph from the coverage atlas.

use lyon_tessellation::math::{Point, point};
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use zap_base::num::{Angle, Nm, Point2};

use crate::{Arc, Cap, Fill, Item, PickId, Polygon, Ring, Shape};
use zap_base::color::Rgba;

use crate::render::atlas::Atlas;
use crate::render::text::{text_path, text_quads};
use crate::render::units::{push_f32s, radians_signed};

/// One vertex as `flat.wgsl` reads it: the position relative to its item's origin (mm), straight-alpha sRGB
/// color, pick index, and the item's origin (mm) split into a high and a low `f32` (`[hi.x, hi.y, lo.x,
/// lo.y]`), which together hold it to far below a nanometer at any distance from the scene's origin.
///
/// Nothing large is rounded to `f32` on its own: tessellation runs in coordinates relative to the item, and
/// the shader subtracts the camera centre (split the same way) from the origin before adding the relative
/// position. An item translated by whole nanometers therefore tessellates to the same relative vertices
/// wherever it is, and the picture does not jitter at deep zoom far from the origin.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlatVertex {
    /// For a stroke the corner of its segment's quad: -1 or 1 along and across the segment.
    pub position: [f32; 2],
    pub color: Rgba,
    pub pick: u32,
    pub origin: [f32; 4],
    /// The second color of a hatched item (striped diagonally in screen space with `color`, so the
    /// stripes stay visible at every zoom); fully transparent when not hatched.
    pub hatch: Rgba,
    /// A stroke segment's ends; a glyph's texel in the first two.
    pub segment: [f32; 4],
    /// The points before and after a stroke segment, where it has joints.
    pub around: [f32; 4],
    /// Half a stroke's width, and a text's cap height, in mm.
    pub size: [f32; 2],
    pub kind: Kind,
}

/// How `flat.wgsl` draws a vertex's triangle (its `KIND_` constants).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Fill,
    /// With how the segment starts and ends.
    Stroke(End, End),
    /// Outlines of a text that has glyph quads too.
    Outline,
    Glyph,
    /// Outlines of a text without quads.
    OutlineOnly,
}

/// An end of a stroke segment (the `CAP_` constants of `flat.wgsl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// Another segment goes on here.
    Joint,
    Round,
    Square,
    Butt,
}

impl From<Cap> for End {
    fn from(cap: Cap) -> End {
        match cap {
            Cap::Round => End::Round,
            Cap::Square => End::Square,
            Cap::Butt => End::Butt,
        }
    }
}

impl Kind {
    fn bits(self) -> u32 {
        match self {
            Kind::Fill => 0,
            Kind::Stroke(start, end) => 1 | ((start as u32) << 8) | ((end as u32) << 16),
            Kind::Outline => 2,
            Kind::Glyph => 3,
            Kind::OutlineOnly => 4,
        }
    }
}

impl FlatVertex {
    /// The absolute position in mm (for tests and checks; the GPU never sees it).
    #[cfg(test)]
    pub fn absolute_mm(&self) -> [f64; 2] {
        let [hx, hy, lx, ly] = self.origin.map(f64::from);
        [
            hx + lx + f64::from(self.position[0]),
            hy + ly + f64::from(self.position[1]),
        ]
    }
}

/// `value` as a high `f32` and the `f32` of what the high part misses.
pub(crate) fn split_f32(value: f64) -> (f32, f32) {
    let hi = value as f32;
    (hi, (value - f64::from(hi)) as f32)
}

/// A point's offset from `origin` in mm, exact in integers before the one rounding to `f32`.
fn relative_mm(p: Point2, origin: Point2) -> (f64, f64) {
    let d = |a: Nm, b: Nm| (i128::from(a.0) - i128::from(b.0)) as f64 / 1e6;
    (d(p.x, origin.x), d(p.y, origin.y))
}

/// The point an item is tessellated relative to: its first point, or its center.
fn item_origin(shape: &Shape) -> Option<Point2> {
    match shape {
        Shape::Polyline(line) => line.points.first().copied(),
        Shape::Polygon(polygon) => polygon.outer.first().copied(),
        Shape::Circle(circle) => Some(circle.center),
        Shape::Arc(arc) => Some(arc.center),
        Shape::Text(text) => Some(text.anchor),
    }
}
/// Bytes per [`FlatVertex`] in the vertex buffer.
pub(crate) const FLAT_VERTEX_SIZE: u64 = 80;

#[derive(Debug, Default)]
pub(crate) struct FlatGeometry {
    pub vertices: Vec<FlatVertex>,
    pub indices: Vec<u32>,
    /// Items (by index in the layer) the tessellator failed on; they are left out, nothing else is.
    pub skipped: Vec<usize>,
}

impl FlatGeometry {
    pub fn vertex_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.vertices.len() * FLAT_VERTEX_SIZE as usize);
        for vertex in &self.vertices {
            push_f32s(&mut bytes, &vertex.position);
            bytes.extend_from_slice(&rgba_bytes(vertex.color));
            bytes.extend_from_slice(&vertex.pick.to_le_bytes());
            push_f32s(&mut bytes, &vertex.origin);
            bytes.extend_from_slice(&rgba_bytes(vertex.hatch));
            push_f32s(&mut bytes, &vertex.segment);
            push_f32s(&mut bytes, &vertex.around);
            push_f32s(&mut bytes, &vertex.size);
            bytes.extend_from_slice(&vertex.kind.bits().to_le_bytes());
        }
        bytes
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.indices.len() * 4);
        for index in &self.indices {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes
    }
}

/// Triangles for every item of `layer`, in item order, so later items blend over earlier ones. Degenerate
/// items (fewer points than the shape needs, zero radius or width, empty text) are skipped. An item the
/// tessellator fails on is left out and listed in [`FlatGeometry::skipped`]; the other items are kept, so
/// one bad item never takes the layer with it. `tolerance_mm` is the largest distance between a curve and
/// its flattening. `pick` maps an item's id to the index written to the pick target; items without an id
/// get 0.
/// The same as [`tessellate_layer_cached`] with an empty cache.
#[cfg(test)]
pub(crate) fn tessellate_layer(
    layer: &crate::Layer,
    tolerance_mm: f32,
    pick: &dyn Fn(PickId) -> u32,
) -> FlatGeometry {
    tessellate_layer_cached(
        layer.items.iter(),
        layer.color,
        tolerance_mm,
        pick,
        &mut TessCache::default(),
        &mut Atlas::default(),
    )
}

/// The triangles of one item, relative vertices with its origin, colors and pick index written in; empty for
/// a degenerate item, `None` when the tessellator failed on it.
type ItemGeometry = Option<(Vec<FlatVertex>, Vec<u32>)>;

/// The triangles of items tessellated before, by the item, its color, pick index and tolerance: a changed
/// layer (one part moved on a board) costs its changed items only, not its large unchanged ones (zones).
/// [`TessCache::sweep`] drops what is no longer used, a little at a time.
#[derive(Debug, Default)]
pub(crate) struct TessCache {
    items: HashMap<u64, Vec<CachedItem>>,
    /// The hash of every item in `items` at least once, the longest unlooked at first.
    queue: VecDeque<u64>,
    len: usize,
    generation: u64,
}

/// How many items one [`TessCache::sweep`] looks at: more than a preparation while something is dragged adds, and few
/// enough not to be noticed in a frame.
const PER_SWEEP: usize = 512;
/// Kept beside twice the items that are shown, so that small scenes are never swept.
const SPARE: usize = 1024;

#[derive(Debug)]
struct CachedItem {
    item: Item,
    color: Rgba,
    pick: u32,
    tolerance: u32,
    geometry: ItemGeometry,
    used: u64,
}

impl TessCache {
    fn geometry(
        &mut self,
        item: &Item,
        color: Rgba,
        pick: u32,
        tolerance_mm: f32,
        make: impl FnOnce() -> ItemGeometry,
    ) -> &ItemGeometry {
        let tolerance = tolerance_mm.to_bits();
        let mut hasher = std::hash::DefaultHasher::new();
        (item, color, pick, tolerance).hash(&mut hasher);
        let generation = self.generation;
        let key = hasher.finish();
        let bucket = self.items.entry(key).or_default();
        let found = bucket
            .iter()
            .position(|c| c.pick == pick && c.tolerance == tolerance && c.color == color && c.item == *item);
        let index = match found {
            Some(i) => i,
            None => {
                self.queue.push_back(key);
                self.len += 1;
                bucket.push(CachedItem {
                    item: item.clone(),
                    color,
                    pick,
                    tolerance,
                    geometry: make(),
                    used: generation,
                });
                bucket.len() - 1
            }
        };
        let cached = &mut bucket[index];
        cached.used = generation;
        &cached.geometry
    }

    /// Ends a preparation of a scene of `shown` items. Once there are many more than that, forgets of the oldest those
    /// that neither it nor the one before used; dropping all at once would stop a drag for a tenth of a second.
    pub(crate) fn sweep(&mut self, shown: usize) {
        let keep = self.generation.saturating_sub(1);
        for _ in 0..PER_SWEEP {
            if self.len <= shown.saturating_mul(2).saturating_add(SPARE) {
                break;
            }
            let Some(key) = self.queue.pop_front() else {
                break;
            };
            let Some(bucket) = self.items.get_mut(&key) else {
                continue;
            };
            let before = bucket.len();
            bucket.retain(|c| c.used >= keep);
            self.len -= before - bucket.len();
            if bucket.is_empty() {
                self.items.remove(&key);
            } else {
                self.queue.push_back(key);
            }
        }
        self.generation += 1;
    }
}

/// The triangles of items of a layer of `color`, each from `cache` when it has them.
pub(crate) fn tessellate_layer_cached<'a>(
    items: impl Iterator<Item = &'a Item>,
    color: Rgba,
    tolerance_mm: f32,
    pick: &dyn Fn(PickId) -> u32,
    cache: &mut TessCache,
    atlas: &mut Atlas,
) -> FlatGeometry {
    let mut skipped = Vec::new();
    let mut out: VertexBuffers<FlatVertex, u32> = VertexBuffers::new();
    let mut fill = FillTessellator::new();
    for (index, item) in items.enumerate() {
        let color = item.style.color.unwrap_or(color);
        let pick = item.pick.map_or(0, pick);
        let geometry = cache.geometry(item, color, pick, tolerance_mm, || {
            item_geometry(item, color, pick, tolerance_mm, &mut fill, atlas)
        });
        match geometry {
            Some((vertices, indices)) => {
                let base = u32::try_from(out.vertices.len()).unwrap_or(u32::MAX);
                out.vertices.extend_from_slice(vertices);
                out.indices.extend(indices.iter().map(|i| i.saturating_add(base)));
            }
            None => skipped.push(index),
        }
    }
    FlatGeometry {
        vertices: out.vertices,
        indices: out.indices,
        skipped,
    }
}

/// The triangles of one item as they are collected.
struct Sink {
    buffers: VertexBuffers<FlatVertex, u32>,
    /// What every vertex of the item shares.
    base: FlatVertex,
}

impl Sink {
    fn fill(
        &mut self,
        path: &Path,
        options: &FillOptions,
        fill: &mut FillTessellator,
        kind: Kind,
    ) -> Option<()> {
        let base = FlatVertex { kind, ..self.base };
        let vertex = move |v: FillVertex| FlatVertex {
            position: v.position().to_array(),
            ..base
        };
        fill.tessellate_path(path, options, &mut BuffersBuilder::new(&mut self.buffers, vertex))
            .ok()
    }

    fn quad(&mut self, corners: [FlatVertex; 4]) {
        let first = u32::try_from(self.buffers.vertices.len()).unwrap_or(u32::MAX);
        self.buffers.vertices.extend(corners);
        self.buffers
            .indices
            .extend([0, 1, 2, 0, 2, 3].map(|i| first.saturating_add(i)));
    }

    /// The line through `points`, one quad per segment.
    fn stroke(&mut self, points: &[Point], closed: bool, width: Nm, cap: Cap) {
        if width.0 <= 0 || points.len() < 2 {
            return;
        }
        let half_width = (width.to_mm_f64() / 2.0) as f32;
        let mut path: Vec<Point> = Vec::with_capacity(points.len());
        for p in points {
            if path.last().is_none_or(|last| apart(*last, *p)) {
                path.push(*p);
            }
        }
        if closed {
            while path.len() > 1 && !apart(path[0], path[path.len() - 1]) {
                path.pop();
            }
        }
        let n = path.len();
        if n == 1 {
            // All points in one place: a dot of the cap's shape.
            if cap != Cap::Butt {
                self.segment([path[0]; 4], half_width, cap.into(), cap.into());
            }
            return;
        }
        // Back and forth between two points is the line between them.
        let closed = closed && n > 2;
        let segments = if closed { n } else { n - 1 };
        for i in 0..segments {
            let (a, b) = (path[i], path[(i + 1) % n]);
            let end_of = |goes_on: bool| {
                if closed || goes_on { End::Joint } else { cap.into() }
            };
            let (start, end) = (end_of(i > 0), end_of(i + 1 < segments));
            let before = if start == End::Joint {
                path[(i + n - 1) % n]
            } else {
                a
            };
            let after = if end == End::Joint { path[(i + 2) % n] } else { b };
            self.segment([before, a, b, after], half_width, start, end);
        }
    }

    fn segment(&mut self, [before, a, b, after]: [Point; 4], half_width: f32, start: End, end: End) {
        let base = FlatVertex {
            segment: [a.x, a.y, b.x, b.y],
            around: [before.x, before.y, after.x, after.y],
            size: [half_width, 0.0],
            kind: Kind::Stroke(start, end),
            ..self.base
        };
        let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        self.quad(corners.map(|position| FlatVertex { position, ..base }));
    }
}

fn apart(a: Point, b: Point) -> bool {
    let d = b - a;
    d.x.abs() > 0.0 || d.y.abs() > 0.0
}

fn item_geometry(
    item: &Item,
    color: Rgba,
    pick: u32,
    tolerance_mm: f32,
    fill: &mut FillTessellator,
    atlas: &mut Atlas,
) -> ItemGeometry {
    let Some(o) = item_origin(&item.shape) else {
        return Some((Vec::new(), Vec::new()));
    };
    let (hx, lx) = split_f32(o.x.to_mm_f64());
    let (hy, ly) = split_f32(o.y.to_mm_f64());
    let mut out = Sink {
        // `new` makes room for 512 vertices, 43 KB: of the 108,000 items of a large board more than a browser has.
        buffers: VertexBuffers::with_capacity(0, 0),
        base: FlatVertex {
            position: [0.0; 2],
            color,
            pick,
            origin: [hx, hy, lx, ly],
            hatch: item.style.hatch.map_or(Rgba::TRANSPARENT, |(c, _)| c),
            segment: [0.0; 4],
            around: [0.0; 4],
            size: [0.0; 2],
            kind: Kind::Fill,
        },
    };
    let relative = |points: &[Point2]| points.iter().map(|p| to_point(*p, o)).collect::<Vec<Point>>();
    match &item.shape {
        Shape::Polyline(line) => out.stroke(&relative(&line.points), line.closed, line.width, line.cap),
        Shape::Polygon(polygon) if polygon.outer.len() >= 3 => match item.style.fill {
            Fill::Solid => {
                let options = FillOptions::tolerance(tolerance_mm).with_fill_rule(FillRule::EvenOdd);
                out.fill(&polygon_path(polygon, o), &options, fill, Kind::Fill)?;
            }
            Fill::Outline { width } => {
                for ring in rings(polygon) {
                    out.stroke(&relative(ring), true, width, Cap::Butt);
                }
            }
        },
        Shape::Polygon(_) => {}
        Shape::Circle(circle) if circle.radius.0 > 0 => match item.style.fill {
            Fill::Solid => {
                let radius = circle.radius.to_mm_f64() as f32;
                out.segment([to_point(circle.center, o); 4], radius, End::Round, End::Round);
            }
            Fill::Outline { width } => {
                let turn = Angle::FULL_TURN;
                let mut points = arc_points(circle.center, circle.radius, Angle::ZERO, turn, tolerance_mm, o);
                // The first point again, up to rounding.
                points.pop();
                out.stroke(&points, true, width, Cap::Butt);
            }
        },
        Shape::Circle(_) => {}
        Shape::Arc(arc) => out.stroke(&arc_line(arc, tolerance_mm, o), false, arc.width, arc.cap),
        // Glyph outlines filled like polygons (TrueType contours wind non-zero).
        Shape::Text(text) => {
            if let Some(path) = text_path(text) {
                out.base.size = [0.0, text.height.to_mm_f64().abs() as f32];
                let quads = text_quads(text, atlas);
                let kind = if quads.is_some() {
                    Kind::Outline
                } else {
                    Kind::OutlineOnly
                };
                let options = FillOptions::tolerance(tolerance_mm).with_fill_rule(FillRule::NonZero);
                out.fill(&path, &options, fill, kind)?;
                let base = FlatVertex {
                    kind: Kind::Glyph,
                    ..out.base
                };
                for quad in quads.unwrap_or_default() {
                    out.quad(quad.map(|(position, [u, v])| FlatVertex {
                        position,
                        segment: [u, v, 0.0, 0.0],
                        ..base
                    }));
                }
            }
        }
    }
    let (mut vertices, mut indices) = (out.buffers.vertices, out.buffers.indices);
    vertices.shrink_to_fit();
    indices.shrink_to_fit();
    Some((vertices, indices))
}

fn rgba_bytes(c: Rgba) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

fn to_point(p: Point2, origin: Point2) -> Point {
    let (x, y) = relative_mm(p, origin);
    point(x as f32, y as f32)
}

/// The outline and the holes that enclose an area.
fn rings(polygon: &Polygon) -> impl Iterator<Item = &Ring> {
    std::iter::once(&polygon.outer).chain(polygon.holes.iter().filter(|hole| hole.len() >= 3))
}

fn polygon_path(polygon: &Polygon, origin: Point2) -> Path {
    let mut builder = Path::builder();
    for ring in rings(polygon) {
        let mut points = ring.iter().map(|p| to_point(*p, origin));
        if let Some(first) = points.next() {
            builder.begin(first);
            for p in points {
                builder.line_to(p);
            }
            builder.end(true);
        }
    }
    builder.build()
}

/// The points of an arc's line; none for one without length.
fn arc_line(arc: &Arc, tolerance_mm: f32, origin: Point2) -> Vec<Point> {
    if arc.radius.0 <= 0 || arc.sweep.0 == 0 {
        return Vec::new();
    }
    arc_points(arc.center, arc.radius, arc.start, arc.sweep, tolerance_mm, origin)
}

/// The arc as a polyline relative to `origin` (mm) whose chords stay within `tolerance_mm` of it; first
/// and last points are the exact end points. A sweep beyond a full turn is cut to one turn, and at most
/// 4096 segments are used: beyond that (a radius above about 100 m at the default tolerance) the chords
/// deviate more than `tolerance_mm`.
pub(crate) fn arc_points(
    center: Point2,
    radius: Nm,
    start: Angle,
    sweep: Angle,
    tolerance_mm: f32,
    origin: Point2,
) -> Vec<Point> {
    let r = radius.to_mm_f64();
    let full = core::f64::consts::TAU;
    let sweep = radians_signed(sweep).clamp(-full, full);
    let start = start.to_radians_f64();
    let tolerance = f64::from(tolerance_mm).max(1e-9);
    // Chord of angle `step` deviates by r * (1 - cos(step / 2)) from the arc.
    let step = if tolerance >= r {
        core::f64::consts::FRAC_PI_2
    } else {
        let c = 1.0 - tolerance / r;
        2.0 * zap_base::num::math::atan2(zap_base::num::math::sqrt(1.0 - c * c), c)
    };
    let segments = (sweep.abs() / step).ceil().clamp(1.0, 4096.0) as u32;
    let (cx, cy) = relative_mm(center, origin);
    (0..=segments)
        .map(|i| {
            let a = start + sweep * f64::from(i) / f64::from(segments);
            point(
                (cx + r * zap_base::num::math::cos(a)) as f32,
                (cy + r * zap_base::num::math::sin(a)) as f32,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
