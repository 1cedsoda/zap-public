//! What a footprint is (`docs/05-parts.typ`, "Symbol, footprint, part"): pads with their padstack, the
//! courtyard, silkscreen and fab drawings, and the 3D body, all in the footprint's own frame (origin at the
//! part origin, +y up, seen from the side it is mounted on) and written against layer roles, never layers.

use crate::layers::{BoardRole, Rel, Role, RoleRequest, SideKind};
use crate::poly::Shape;
use crate::sketch::Frame;
use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::cad::{PlacedModel, Pose};
use crate::footprint::geom::{Bounds, rounded_rect, rounded_rect_within};

#[cfg(test)]
mod tests;

/// The copper shape of a pad, before the pad's own rotation ([`Pad::rotation`]); a custom outline
/// ([`Pad::polygon`]) replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PadShape {
    Rect,
    /// A rectangle whose corner radius is `percent` of the shorter side (25 is the IPC-7351C default).
    RoundRect {
        percent: u8,
    },
    /// A stadium; a circle when both sides are equal.
    Oval,
    /// A rectangle with any other corner radius, below half the shorter side. It is a case of its own, and the last one,
    /// because pinned layouts carry the hash of their footprints, which has the percentages.
    Rounded {
        radius: Nm,
    },
}

impl PadShape {
    /// A rectangle of the shorter side `short` with corners of `radius`.
    pub fn rounded(short: Nm, radius: Nm) -> PadShape {
        if radius.0 <= 0 {
            return PadShape::Rect;
        }
        if 2 * radius.0 >= short.0 {
            return PadShape::Oval;
        }
        // A percentage gives a radius of whole nanometres, rounded either way.
        let percent = (radius.0 * 100 + short.0 / 2) / short.0;
        match u8::try_from(percent) {
            Ok(whole) if (short.0 * percent - 100 * radius.0).abs() < 100 => {
                PadShape::RoundRect { percent: whole }
            }
            _ => PadShape::Rounded { radius },
        }
    }

    /// The corner radius on a pad of the shorter side `short`.
    pub fn radius(self, short: Nm) -> Nm {
        match self {
            PadShape::Rect => Nm::ZERO,
            PadShape::RoundRect { percent } => Nm(short.0 * i64::from(percent) / 100),
            PadShape::Oval => Nm(short.0 / 2),
            PadShape::Rounded { radius } => radius,
        }
    }
}

/// A hole: round when both sides are equal, otherwise a slot along the longer side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Drill {
    pub size: (Nm, Nm),
}

impl Drill {
    pub const fn round(d: Nm) -> Drill {
        Drill { size: (d, d) }
    }

    /// The hole's outline in footprint coordinates around `center`.
    pub fn outline(&self, center: Point2) -> Vec<Point2> {
        let (hx, hy) = (Nm(self.size.0.0 / 2), Nm(self.size.1.0 / 2));
        rounded_rect(center, hx, hy, hx.min(hy))
    }
}

/// How a pad is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PadKind {
    /// Copper on the near side only, with mask and paste openings there.
    Smd,
    /// Copper on the far side only, with mask and paste openings there (an edge connector's fingers on the
    /// back of a top part).
    SmdFar,
    /// A plated hole with copper on every copper layer and mask openings on both sides.
    Plated(Drill),
    /// A non-plated hole without copper (mounting pegs, locating holes).
    Hole(Drill),
}

/// One pad: a port of the footprint for one pin (or several pads for one pin, as a connector's grounds).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pad {
    /// The pad number as printed in the datasheet (`1`, `A1B12`, `EP` is numbered `n + 1`).
    pub number: String,
    /// The pin name this pad is for, when the footprint belongs to a named pinout (`Gnd` on a USB-C
    /// receptacle). Pins are then assigned by name instead of by order ([`crate::footprint::assign`]).
    pub signal: Option<String>,
    pub center: Point2,
    /// Width (x) and height (y) of the copper.
    pub size: (Nm, Nm),
    pub shape: PadShape,
    pub kind: PadKind,
    /// Solder mask opening beyond the copper, per side.
    pub mask: Nm,
    /// Solder paste beyond the copper per side (negative: smaller than the copper); `None`: no paste.
    pub paste: Option<Nm>,
    /// The pad turned about its center (counterclockwise) in the footprint frame; `size` and `shape` are
    /// before the turn.
    pub rotation: Angle,
    /// A custom copper outline in footprint coordinates (a trapezoid, a KiCad custom pad): it replaces the
    /// shape of `size` and `shape`, which then only give the pad's nominal size.
    pub polygon: Option<Vec<Point2>>,
}

impl Pad {
    /// Where the tool that makes the hole runs, in the footprint frame: from one point to another, the same for a round
    /// hole, and its diameter.
    pub fn bore(&self) -> Option<(Point2, Point2, Nm)> {
        let (w, h) = self.drill()?.size;
        let along = Vec2::new(Nm(((w.0 - h.0) / 2).max(0)), Nm(((h.0 - w.0) / 2).max(0)));
        let half = along.rotate(self.rotation)?;
        let back = Vec2::new(Nm(-half.x.0), Nm(-half.y.0));
        let ends = (self.center.checked_add(back)?, self.center.checked_add(half)?);
        Some((ends.0, ends.1, w.min(h)))
    }

    /// The outline of the hole; empty without one.
    pub fn drill_outline(&self) -> Vec<Point2> {
        self.drill()
            .map_or_else(Vec::new, |drill| self.turned(drill.outline(self.center)))
    }

    /// [`Pad::drill_outline`] with arcs within `tolerance`.
    pub fn drill_within(&self, tolerance: Nm) -> Vec<Point2> {
        self.drill().map_or_else(Vec::new, |drill| {
            let (hx, hy) = (Nm(drill.size.0.0 / 2), Nm(drill.size.1.0 / 2));
            self.turned(rounded_rect_within(self.center, hx, hy, hx.min(hy), tolerance))
        })
    }

    /// Points of the pad before its own turn, after it.
    pub(crate) fn turned(&self, points: Vec<Point2>) -> Vec<Point2> {
        if self.rotation.0 == 0 {
            return points;
        }
        points
            .into_iter()
            .filter_map(|p| {
                let v = Vec2::new(Nm(p.x.0 - self.center.x.0), Nm(p.y.0 - self.center.y.0))
                    .rotate(self.rotation)?;
                Some(Point2::new(
                    Nm(self.center.x.0 + v.x.0),
                    Nm(self.center.y.0 + v.y.0),
                ))
            })
            .collect()
    }
    /// The copper box.
    pub fn bounds(&self) -> Bounds {
        if self.rotation.0 == 0 && self.polygon.is_none() {
            return Bounds::around(self.center, Nm(self.size.0.0 / 2), Nm(self.size.1.0 / 2));
        }
        let points = self.outline(Nm::ZERO);
        let (Some(min_x), Some(max_x)) = (points.iter().map(|p| p.x).min(), points.iter().map(|p| p.x).max())
        else {
            return Bounds::around(self.center, Nm::ZERO, Nm::ZERO);
        };
        let min_y = points.iter().map(|p| p.y).min().unwrap_or(min_x);
        let max_y = points.iter().map(|p| p.y).max().unwrap_or(max_x);
        Bounds {
            min: Point2::new(min_x, min_y),
            max: Point2::new(max_x, max_y),
        }
    }

    /// The pad's shape grown by `expansion` on every side (shrunk when negative); empty when nothing is
    /// left. Rectangles stay sharp, rounded corners grow with the shape.
    pub fn outline(&self, expansion: Nm) -> Vec<Point2> {
        self.outline_by(expansion, rounded_rect)
    }

    /// The copper as pours, routes and rules take it, with arcs within `tolerance`; of a hole without copper the hole.
    pub fn land_within(&self, tolerance: Nm) -> Vec<Point2> {
        let round = |c: Point2, hx: Nm, hy: Nm, r: Nm| rounded_rect_within(c, hx, hy, r, tolerance);
        match self.kind {
            PadKind::Hole(_) => self.drill_within(tolerance),
            PadKind::Smd | PadKind::SmdFar | PadKind::Plated(_) => self.outline_by(Nm::ZERO, round),
        }
    }

    fn outline_by(&self, expansion: Nm, round: impl Fn(Point2, Nm, Nm, Nm) -> Vec<Point2>) -> Vec<Point2> {
        let raw = match &self.polygon {
            Some(points) => grow_polygon(points, expansion),
            None => {
                let hx = Nm(self.size.0.0 / 2 + expansion.0);
                let hy = Nm(self.size.1.0 / 2 + expansion.0);
                if hx.0 <= 0 || hy.0 <= 0 {
                    return Vec::new();
                }
                let r = match self.shape {
                    PadShape::Rect => Nm::ZERO,
                    PadShape::RoundRect { .. } | PadShape::Rounded { .. } => {
                        let short = self.size.0.min(self.size.1);
                        Nm(self.shape.radius(short).0 + expansion.0)
                    }
                    PadShape::Oval => hx.min(hy),
                };
                round(self.center, hx, hy, r)
            }
        };
        self.turned(raw)
    }

    /// The copper outline; empty for a non-plated hole.
    pub fn copper(&self) -> Vec<Point2> {
        match self.kind {
            PadKind::Hole(_) => Vec::new(),
            PadKind::Smd | PadKind::SmdFar | PadKind::Plated(_) => self.outline(Nm::ZERO),
        }
    }

    pub fn drill(&self) -> Option<Drill> {
        match self.kind {
            PadKind::Smd | PadKind::SmdFar => None,
            PadKind::Plated(d) | PadKind::Hole(d) => Some(d),
        }
    }

    /// The layer roles this pad draws on. Copper is required; mask and paste openings are optional (a bare
    /// board without mask drops them with a warning).
    pub fn roles(&self) -> Vec<RoleRequest> {
        let mask_near = RoleRequest::optional(SideKind::Mask.near());
        match self.kind {
            PadKind::Smd => {
                let mut roles = vec![RoleRequest::required(Role::Near), mask_near];
                if self.paste.is_some() {
                    roles.push(RoleRequest::optional(SideKind::Paste.near()));
                }
                roles
            }
            PadKind::SmdFar => {
                let mut roles = vec![
                    RoleRequest::required(Role::Far),
                    RoleRequest::optional(Role::side(SideKind::Mask, Rel::Far)),
                ];
                if self.paste.is_some() {
                    roles.push(RoleRequest::optional(Role::side(SideKind::Paste, Rel::Far)));
                }
                roles
            }
            PadKind::Plated(_) => vec![
                RoleRequest::required(Role::AllCopper),
                mask_near,
                RoleRequest::optional(Role::side(SideKind::Mask, Rel::Far)),
                RoleRequest::required(Role::Board(BoardRole::DrillPlated)),
            ],
            PadKind::Hole(_) => vec![RoleRequest::required(Role::Board(BoardRole::DrillUnplated))],
        }
    }
}

/// `points` (a simple polygon, either orientation) with every edge moved outward by `d` (inward when
/// negative), corners mitred: exact for the convex outlines pads have. Empty when `d` shrinks it away.
fn grow_polygon(points: &[Point2], d: Nm) -> Vec<Point2> {
    let n = points.len();
    if d.0 == 0 || n < 3 {
        return points.to_vec();
    }
    let twice_area = |ring: &[Point2]| -> i128 {
        (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0)
            })
            .sum()
    };
    let area2 = twice_area(points);
    // Outward is to the right of a counterclockwise ring's edges.
    let d = if area2 >= 0 { d.0 as f64 } else { -(d.0 as f64) };
    let normal = |a: Point2, b: Point2| {
        let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        let len = zap_base::num::math::hypot(dx, dy);
        if len <= 0.0 {
            (0.0, 0.0)
        } else {
            (dy / len, -dx / len)
        }
    };
    let round = |v: f64| zap_base::num::round::round_f64_to_i64(v).map(Nm);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (prev, here, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let (ax, ay) = normal(prev, here);
        let (bx, by) = normal(here, next);
        let denom = 1.0 + ax * bx + ay * by;
        let (ox, oy) = if denom < 1e-9 {
            (ax * d, ay * d)
        } else {
            ((ax + bx) * d / denom, (ay + by) * d / denom)
        };
        if let (Some(x), Some(y)) = (round(here.x.0 as f64 + ox), round(here.y.0 as f64 + oy)) {
            out.push(Point2::new(x, y));
        }
    }
    // A shrink past the middle turns edges around (or the whole ring over).
    let turned = out.len() != n
        || (0..n).any(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            let (c, e) = (out[i], out[(i + 1) % n]);
            let dot = i128::from(b.x.0 - a.x.0) * i128::from(e.x.0 - c.x.0)
                + i128::from(b.y.0 - a.y.0) * i128::from(e.y.0 - c.y.0);
            dot <= 0
        });
    if turned || twice_area(&out).signum() != area2.signum() {
        return Vec::new();
    }
    out
}
/// A stroked line on silkscreen or fab.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Line {
    pub points: Vec<Point2>,
    pub width: Nm,
    /// Connects the last point back to the first.
    pub closed: bool,
}

/// A filled shape that a footprint draws itself: an opening of the mask or of the stencil beside those of its pads, or an
/// area of silkscreen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Area {
    /// `Mask`, `Paste` or `Silk`.
    pub kind: SideKind,
    pub rel: Rel,
    pub outer: Vec<Point2>,
    pub holes: Vec<Vec<Point2>>,
}

impl Area {
    /// One for each piece of `shape`.
    pub fn of(kind: SideKind, rel: Rel, shape: &Shape) -> impl Iterator<Item = Area> {
        shape.polygons().iter().map(move |piece| Area {
            kind,
            rel,
            outer: piece.outer().points().to_vec(),
            holes: piece.holes().iter().map(|h| h.points().to_vec()).collect(),
        })
    }

    /// `None` for an outline without an area.
    pub fn shape(&self) -> Option<Shape> {
        let rings: Vec<Vec<Point2>> = std::iter::once(&self.outer).chain(&self.holes).cloned().collect();
        Shape::from_contours(&rings).ok().filter(|s| !s.is_empty())
    }
    pub fn role(&self) -> Role {
        Role::side(self.kind, self.rel)
    }

    /// The outline and the holes on the board; `None` outside of the range of coordinates.
    pub fn placed(&self, frame: &Frame) -> Option<(Vec<Point2>, Vec<Vec<Point2>>)> {
        let ring = |points: &Vec<Point2>| -> Option<Vec<Point2>> {
            points.iter().map(|p| frame.apply_point(*p)).collect()
        };
        Some((
            ring(&self.outer)?,
            self.holes.iter().map(ring).collect::<Option<_>>()?,
        ))
    }
}

/// What a solid of a body is made of; the view picks the color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Material {
    /// Black molded plastic of IC packages and resistor tops.
    Epoxy,
    /// The tan body of a ceramic capacitor or inductor.
    Ceramic,
    /// Tin-plated leads, terminations, shells and tabs.
    Metal,
    /// Gold-plated contacts.
    Gold,
    /// Connector housings.
    Plastic,
    /// Windows and light pipes.
    Glass,
}

impl Material {
    /// The material of that name in `std::mech`. One without a color of its own looks like plastic.
    pub fn named(name: &str) -> Material {
        match name {
            "Epoxy" => Material::Epoxy,
            "Ceramic" => Material::Ceramic,
            "Metal" => Material::Metal,
            "Gold" => Material::Gold,
            "Glass" => Material::Glass,
            _ => Material::Plastic,
        }
    }
}
/// The axis a prism is extruded along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Axis {
    /// The profile is in the (y, z) plane.
    X,
    /// The profile is in the (x, z) plane.
    Y,
    /// The profile is in the (x, y) plane.
    Z,
}

/// A solid without a modeling kernel (`docs/08-bodies.typ`, stage 1b). Coordinates are in the footprint
/// frame, `z = 0` on the board surface the part sits on, `+z` away from the board.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Solid {
    Box {
        min: [Nm; 3],
        max: [Nm; 3],
    },
    /// A simple polygon (`profile`, in the plane named by [`Axis`]: its first coordinate in `x`, its second
    /// in `y`) extruded from `from` to `to` along `axis`.
    Prism {
        axis: Axis,
        profile: Vec<Point2>,
        from: Nm,
        to: Nm,
    },
    /// An outline with holes in the plane z = 0, extruded from `from` to `to` along z, then turned and moved.
    Cylinder {
        /// In the plane z = 0, like the disc around it that is extruded from `from` to `to` along z, then turned and moved.
        center: Point2,
        radius: Nm,
        from: Nm,
        to: Nm,
        pose: Pose,
    },
    /// An outline with holes in the plane z = 0, extruded from `from` to `to` along z, then turned and moved.
    Swept {
        outer: Vec<Point2>,
        holes: Vec<Vec<Point2>>,
        from: Nm,
        to: Nm,
        pose: Pose,
    },
}

impl Solid {
    pub fn cuboid(min: [Nm; 3], max: [Nm; 3]) -> Solid {
        Solid::Box { min, max }
    }

    /// The bounding box `(min, max)`.
    pub fn bounds(&self) -> ([Nm; 3], [Nm; 3]) {
        match self {
            Solid::Box { min, max } => (*min, *max),
            Solid::Swept {
                outer,
                from,
                to,
                pose,
                ..
            } => {
                let ends = outer
                    .iter()
                    .flat_map(|p| [*from, *to].map(|z| pose.apply([p.x, p.y, z])));
                crate::cad::bounds(ends).unwrap_or_default()
            }
            Solid::Cylinder {
                center,
                radius,
                from,
                to,
                pose,
            } => {
                let ends = [*from, *to].map(|z| pose.apply([center.x, center.y, z]));
                let (low, high) = crate::cad::bounds(ends.into_iter()).unwrap_or_default();
                // Across an axis the disc reaches as far as it does not lean along it.
                let lean = pose.matrix().map(|row| row[2]);
                let reach = lean.map(|a| {
                    let part = zap_base::num::math::sqrt((1.0 - a * a).max(0.0));
                    zap_base::num::round::round_f64_to_i64(radius.0 as f64 * part).unwrap_or(radius.0)
                });
                (
                    core::array::from_fn(|k| Nm(low[k].0 - reach[k])),
                    core::array::from_fn(|k| Nm(high[k].0 + reach[k])),
                )
            }
            Solid::Prism {
                axis,
                profile,
                from,
                to,
            } => {
                let b = Bounds::of(profile).unwrap_or(Bounds {
                    min: Point2::ORIGIN,
                    max: Point2::ORIGIN,
                });
                let (lo, hi) = ((*from).min(*to), (*from).max(*to));
                match axis {
                    Axis::X => ([lo, b.min.x, b.min.y], [hi, b.max.x, b.max.y]),
                    Axis::Y => ([b.min.x, lo, b.min.y], [b.max.x, hi, b.max.y]),
                    Axis::Z => ([b.min.x, b.min.y, lo], [b.max.x, b.max.y, hi]),
                }
            }
        }
    }
}

/// A solid and its material.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyPart {
    pub material: Material,
    pub solid: Solid,
}

/// The 3D body of a package: solids generated from the same numbers as its pads, imported models, or both.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Body3d {
    pub parts: Vec<BodyPart>,
    /// Models read from STEP files, posed in the footprint frame.
    pub models: Vec<PlacedModel>,
}
impl Body3d {
    /// One imported model.
    pub fn imported(model: PlacedModel) -> Body3d {
        Body3d {
            parts: Vec::new(),
            models: vec![model],
        }
    }
    pub fn push(&mut self, material: Material, solid: Solid) {
        self.parts.push(BodyPart { material, solid });
    }

    /// The bounding box of every solid and model; `None` for an empty body.
    pub fn bounds(&self) -> Option<([Nm; 3], [Nm; 3])> {
        self.parts
            .iter()
            .map(|p| p.solid.bounds())
            .chain(self.models.iter().map(PlacedModel::bounds))
            .reduce(|(a0, a1), (b0, b1)| {
                (
                    [a0[0].min(b0[0]), a0[1].min(b0[1]), a0[2].min(b0[2])],
                    [a1[0].max(b1[0]), a1[1].max(b1[1]), a1[2].max(b1[2])],
                )
            })
    }

    /// The height above the board (what mechanical checks read).
    pub fn height(&self) -> Nm {
        self.bounds().map_or(Nm::ZERO, |(_, max)| max[2])
    }
}

/// How the pins of a part are laid onto numbered pads when no pad carries a pin name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PinOrder {
    /// Pins in path order onto pads in footprint order.
    Sequential,
    /// Pins in path order form `rows` equal runs (`a[0..n]`, `b[0..n]`), taken alternately (`a[0]`, `b[0]`,
    /// `a[1]`, ..): a dual-row header whose pin `2i + 1` is `a[i]`.
    Interleaved { rows: u32 },
}

/// A generated footprint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Footprint {
    /// A descriptive name that differs whenever the geometry differs (`SOIC-8_3.9x4.9mm_P1.27mm_N`).
    pub name: String,
    /// In pad-number order (the order [`PinOrder::Sequential`] assigns in).
    pub pads: Vec<Pad>,
    /// A simple polygon on `Courtyard.near`.
    pub courtyard: Vec<Point2>,
    /// On `Silk.near`.
    pub silk: Vec<Line>,
    /// On `Fab.near`: the body outline with the pin-1 corner chamfered.
    pub fab: Vec<Line>,
    pub areas: Vec<Area>,
    pub body: Body3d,
    pub pin_order: PinOrder,
}

impl Footprint {
    /// Whether nobody puts it on the board: a mounting hole, whose pads are all unplated holes, or a fiducial. Such a part
    /// is made with the board and is in no placement file, BOM or assembly stage.
    pub fn is_mechanical(&self) -> bool {
        self.is_fiducial()
            || !self.pads.is_empty() && self.pads.iter().all(|p| matches!(p.kind, PadKind::Hole(_)))
    }

    /// Whether it is one bare land without paste, such as a test pad. Several lands without paste can be a part whose
    /// drawing left the paste out, so they count as one that somebody has to solder.
    pub fn is_bare(&self) -> bool {
        matches!(&*self.pads, [p] if matches!(p.kind, PadKind::Smd | PadKind::SmdFar) && p.paste.is_none())
    }

    /// Whether it is a mark for the camera of a machine: one round pad without paste, bare of solder mask for at least
    /// a quarter of its diameter around it. The opening of a test point is about as large as its copper.
    pub fn is_fiducial(&self) -> bool {
        let [mark] = self.pads.as_slice() else {
            return false;
        };
        let (w, h) = mark.size;
        mark.kind == PadKind::Smd
            && mark.shape == PadShape::Oval
            && w == h
            && mark.paste.is_none()
            && mark.mask.0 >= w.0 / 4
    }
    /// Every layer role the footprint draws on, sorted and without duplicates: what instantiating it binds
    /// (`docs/07-layout.typ`, "Layers are bound, not global").
    pub fn roles(&self) -> Vec<RoleRequest> {
        let mut roles: Vec<RoleRequest> = self.pads.iter().flat_map(Pad::roles).collect();
        roles.push(RoleRequest::required(SideKind::Courtyard.near()));
        if !self.silk.is_empty() {
            roles.push(RoleRequest::optional(SideKind::Silk.near()));
        }
        if !self.fab.is_empty() {
            roles.push(RoleRequest::required(SideKind::Fab.near()));
        }
        roles.extend(self.areas.iter().map(|a| RoleRequest::optional(a.role())));
        roles.sort();
        roles.dedup();
        roles
    }

    pub fn pad(&self, number: &str) -> Option<&Pad> {
        self.pads.iter().find(|p| p.number == number)
    }

    pub fn courtyard_bounds(&self) -> Bounds {
        Bounds::of(&self.courtyard).unwrap_or(Bounds {
            min: Point2::ORIGIN,
            max: Point2::ORIGIN,
        })
    }

    /// The body's footprint on the board (its x/y bounding box).
    pub fn body_bounds(&self) -> Option<Bounds> {
        let (min, max) = self.body.bounds()?;
        Some(Bounds {
            min: Point2::new(min[0], min[1]),
            max: Point2::new(max[0], max[1]),
        })
    }

    /// A named anchor (`docs/07-layout.typ`, anchor table): `origin`, `pad[N]` (the center of the pad
    /// numbered `N`), `courtyard.<a>` and `body.<a>` with `a` one of the box anchors of
    /// [`Bounds::anchor`].
    pub fn anchor(&self, name: &str) -> Option<Point2> {
        if name == "origin" {
            return Some(Point2::ORIGIN);
        }
        if let Some(number) = name.strip_prefix("pad[").and_then(|r| r.strip_suffix(']')) {
            return self.pad(number).map(|p| p.center);
        }
        if let Some(rest) = name.strip_prefix("courtyard.") {
            return self.courtyard_bounds().anchor(rest);
        }
        if let Some(rest) = name.strip_prefix("body.") {
            return self.body_bounds()?.anchor(rest);
        }
        None
    }
}
