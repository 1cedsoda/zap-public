use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};

use crate::{Body, Item, Layer, LayerId, Mesh, MeshId, Shape};
use zap_base::color::Rgba;
use zap_geom::cad::Pose;

/// Everything a view draws. Maps keep a stable, sorted order, so building the same design twice gives the
/// same iteration order and equal layers, and the scenes compare equal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Scene {
    pub background: Rgba,
    pub layers: BTreeMap<LayerId, Layer>,
    /// Shared by the scenes that show the same body.
    pub meshes: BTreeMap<MeshId, Arc<Mesh>>,
    /// Drawn after the layers in 3D; order does not matter for opaque bodies.
    pub bodies: Vec<Body>,
    /// The font family text is set in, most preferred first; empty: the consumer's default sans-serif.
    pub fonts: Vec<String>,
    /// The weight text is set in (400 regular, 700 bold); `None`: the consumer's default.
    pub font_weight: Option<u16>,
    /// A grid behind the 2D layers; not part of the bounds.
    pub grid: Option<Grid>,
}

/// A square grid behind the 2D layers: lines (or dots at their crossings) at every multiple of `pitch`
/// from `origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Grid {
    pub pitch: Nm,
    pub origin: Point2,
    pub color: Rgba,
    /// Line width, or dot radius.
    pub width: Nm,
    pub dots: bool,
}

impl Scene {
    pub fn new(background: Rgba) -> Scene {
        Scene {
            background,
            ..Scene::default()
        }
    }

    /// Layers bottom to top: by `z`, ties by id.
    pub fn draw_order(&self) -> Vec<(LayerId, &Layer)> {
        let mut order: Vec<(LayerId, &Layer)> = self.layers.iter().map(|(id, layer)| (*id, layer)).collect();
        order.sort_by_key(|(id, layer)| (layer.z, *id));
        order
    }

    /// A box containing everything drawn on visible layers, as `(min, max)`; `None` if nothing is. Exact
    /// for polygons, circles and round-capped strokes; square caps count with half the width times √2 (a
    /// diagonal cap's corner), arcs with their full circle and text with a box of `height` per character,
    /// so for those it may be larger than the smallest box.
    pub fn bounds_2d(&self) -> Option<(Point2, Point2)> {
        let mut bounds = Bounds::default();
        for layer in self.layers.values().filter(|layer| layer.visible) {
            for item in &layer.items {
                bounds.add_item(item);
            }
        }
        bounds.finish()
    }

    /// A box around the bodies in view, as `(min, max)`; larger than the smallest one where a body is turned.
    pub fn bounds_3d(&self) -> Option<([Nm; 3], [Nm; 3])> {
        let shown = self.bodies.iter().filter(|b| b.visible);
        shown
            .filter_map(|body| self.reach(body))
            .reduce(|(a, b), (c, d)| {
                (
                    [0, 1, 2].map(|k| a[k].min(c[k])),
                    [0, 1, 2].map(|k| b[k].max(d[k])),
                )
            })
    }

    /// The box of [`Scene::bounds_3d`] around one body: around the corners of the box that its mesh has.
    pub(crate) fn reach(&self, body: &Body) -> Option<([Nm; 3], [Nm; 3])> {
        let mesh = self.meshes.get(&body.mesh)?.whole();
        let (low, high) = mesh
            .positions
            .iter()
            .fold(None, |found: Option<([f32; 3], [f32; 3])>, p| {
                let (a, b) = found.unwrap_or((*p, *p));
                Some((
                    [0, 1, 2].map(|k| a[k].min(p[k])),
                    [0, 1, 2].map(|k| b[k].max(p[k])),
                ))
            })?;
        let pose = Pose {
            at: body.transform.translation,
            rot: body.transform.rotation,
        };
        let nm = |v: f32| Nm((f64::from(v) * 1e6) as i64);
        let corners = (0..8usize)
            .map(|i| pose.apply([0, 1, 2].map(|k| nm(if i >> k & 1 == 0 { low[k] } else { high[k] }))));
        corners.map(|p| (p, p)).reduce(|(a, b), (c, d)| {
            (
                [0, 1, 2].map(|k| a[k].min(c[k])),
                [0, 1, 2].map(|k| b[k].max(d[k])),
            )
        })
    }
    /// The lowest and highest point of everything in view along the height.
    pub fn heights(&self) -> Option<(Nm, Nm)> {
        let layers = self.layers.values().filter(|l| l.visible && !l.items.is_empty());
        let planes = layers.map(|l| (l.elevation.0, l.elevation.0));
        let bodies = self
            .bodies
            .iter()
            .filter_map(|body| crate::explode::reach(self.meshes.get(&body.mesh)?, body));
        let (low, high) = planes
            .chain(bodies)
            .reduce(|(low, high), (l, h)| (low.min(l), high.max(h)))?;
        Some((Nm(low), Nm(high)))
    }
}

impl Item {
    /// The box of the item alone, as exact as [`Scene::bounds_2d`].
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        let mut bounds = Bounds::default();
        bounds.add_item(self);
        bounds.finish()
    }
}

/// The margin a stroke end needs: half the width, and for a square cap the reach of its corner on a
/// diagonal stroke (`half * √2`, rounded up through `4143/10000 > √2 - 1`).
fn cap_margin(width: Nm, cap: crate::Cap) -> i64 {
    let h = half(width);
    match cap {
        crate::Cap::Square => h.saturating_add(h.saturating_mul(4143) / 10_000 + 1),
        crate::Cap::Round | crate::Cap::Butt => h,
    }
}
fn half(width: Nm) -> i64 {
    width.0.saturating_abs() / 2 + width.0.saturating_abs() % 2
}

#[derive(Default)]
struct Bounds {
    min: Option<(i64, i64)>,
    max: (i64, i64),
}

impl Bounds {
    fn add_item(&mut self, item: &Item) {
        match &item.shape {
            Shape::Polyline(line) => {
                let half = cap_margin(line.width, line.cap);
                for point in &line.points {
                    self.add(*point, half);
                }
            }
            Shape::Polygon(polygon) => {
                let half = match item.style.fill {
                    crate::Fill::Solid => 0,
                    crate::Fill::Outline { width } => half(width),
                };
                for point in polygon.outer.iter() {
                    self.add(*point, half);
                }
            }
            Shape::Circle(circle) => {
                let extra = match item.style.fill {
                    crate::Fill::Solid => 0,
                    crate::Fill::Outline { width } => half(width),
                };
                self.add(
                    circle.center,
                    circle.radius.0.saturating_abs().saturating_add(extra),
                );
            }
            Shape::Arc(arc) => {
                self.add(
                    arc.center,
                    arc.radius
                        .0
                        .saturating_abs()
                        .saturating_add(cap_margin(arc.width, arc.cap)),
                );
            }
            Shape::Text(text) => {
                let (lo, hi) = text.bounds();
                self.add(lo, 0);
                self.add(hi, 0);
            }
        }
    }

    fn add(&mut self, point: Point2, margin: i64) {
        let lo = (point.x.0.saturating_sub(margin), point.y.0.saturating_sub(margin));
        let hi = (point.x.0.saturating_add(margin), point.y.0.saturating_add(margin));
        match self.min {
            None => {
                self.min = Some(lo);
                self.max = hi;
            }
            Some(min) => {
                self.min = Some((min.0.min(lo.0), min.1.min(lo.1)));
                self.max = (self.max.0.max(hi.0), self.max.1.max(hi.1));
            }
        }
    }

    fn finish(self) -> Option<(Point2, Point2)> {
        let min = self.min?;
        Some((
            Point2 {
                x: Nm(min.0),
                y: Nm(min.1),
            },
            Point2 {
                x: Nm(self.max.0),
                y: Nm(self.max.1),
            },
        ))
    }
}

#[cfg(test)]
mod tests;
