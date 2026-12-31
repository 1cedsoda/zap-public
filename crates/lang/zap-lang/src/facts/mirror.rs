//! Copper that no longer meets its pads in a mirrored copy of a module (spec section 12.7).
//!
//! A package has no mirror image, so in a copy its pads lie where a mirror about its own x axis puts them, seen from the
//! module. Everything here is compared in the frame of the module: the copper is the same there in every copy.

use std::collections::BTreeMap;

use zap_base::diag::Severity;
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_geom::board::{PartFootprint, Placement, Placements};
use zap_geom::footprint::{Pad, PadKind};
use zap_geom::poly::Shape;
use zap_geom::sketch::Frame;
use zap_model::{NodePos, Path, SpanMode, TrackNode, ZoneLayer};

use super::super::query::fragment::Finding;
use super::read::Read;
use super::{Lowered, codes, layout, track};

/// A part as it lies in the frame of a module.
struct Lying<'p> {
    part: &'p PartFootprint,
    /// From the part to the module, in the module itself and in its mirrored copy.
    module: Frame,
    copy: Frame,
    /// On the other side of the board than the module.
    turned: bool,
}

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    // A layout lies mirrored only below a pose that says so.
    if !out.placements.values().any(|p| p.mirror.is_some() || p.bottom) {
        return;
    }
    let placements = Placements::from_placed(&out.placements);
    let mirrored = |at: usize| {
        // A module without a pose lies in the frame around it.
        let mut placed = read.around(at).map(|i| read.path_of(i));
        let placed = placed.find(|path| placements.get(path).is_some());
        placed.is_some_and(|path| placements.is_mirrored(&path))
    };
    let copies: Vec<bool> = (0..read.design.instances.len()).map(mirrored).collect();
    let is_copy = |at: &usize| copies.get(*at) == Some(&true);
    if !copies.contains(&true) {
        return;
    }
    let mut found = Vec::new();
    let parts: BTreeMap<Path, usize> = (0..copies.len())
        .filter(|i| read.is_component(*i))
        .map(|i| (read.path_of(i), i))
        .collect();
    let check = Check { out, parts };
    for (at, fact) in read.facts("layout", "Track").filter(|(at, _)| is_copy(at)) {
        let path = track::track_path(read, at, fact);
        let Some(spec) = out.layout.tracks.iter().find(|t| t.path == path) else {
            continue;
        };
        let manual = spec.spans.iter().zip(spec.nodes.windows(2));
        let manual = manual.filter(|(span, _)| matches!(span.mode, SpanMode::Manual(_)));
        let ends = manual.filter_map(|(_, ends)| match ends {
            [a, b] => Some([(a, b), (b, a)]),
            _ => None,
        });
        let missed = ends
            .flatten()
            .find_map(|(end, next)| check.missed(read, at, end, next));
        if let Some((pin, part)) = missed {
            let message =
                format!("in this mirrored copy the pad of `{pin}` lies elsewhere than this track ends");
            found.push((at, fact, part, message));
        }
    }
    for (at, fact) in read.facts("layout", "Copper").filter(|(at, _)| is_copy(at)) {
        let field = |name| fact.value.field(name);
        let (Some(on), Some(shape)) = (
            layout::layer(read, field("layer")),
            read.shape(at, field("shape")),
        ) else {
            continue;
        };
        let nets = field("net").map(|v| read.nets(at, v)).unwrap_or_default();
        if let Some((pin, part)) = check.left(read, at, &nets, &on, &shape) {
            let message = format!("in this mirrored copy the pad of `{pin}` lies elsewhere than this copper");
            found.push((at, fact, part, message));
        }
    }
    for (at, fact, part, message) in found {
        let finding =
            Finding::error(codes::LAYOUT_MIRROR_PAD, fact.loc, message).with_severity(Severity::Warning);
        let finding = finding.with_hint("state it differently for the copy with `override`");
        let finding = match read.design.written_at(read.w, part) {
            Some(place) => finding.with_label(place, "its package has no mirror image"),
            None => finding,
        };
        out.found(read, at, finding);
    }
}

struct Check<'o> {
    out: &'o Lowered,
    parts: BTreeMap<Path, usize>,
}

impl<'o> Check<'o> {
    /// The part `part` in the module `at`; `None` where a pose between them is not known.
    fn lying(&self, read: &Read<'_, '_>, part: usize, at: usize) -> Option<Lying<'o>> {
        let module = layout::frame_in(read, self.out, part, at)?;
        let between = read.around(part).take_while(|i| *i != at);
        let bottoms = between.filter(|i| {
            let placed = self.out.placements.get(&read.path_of(*i));
            placed.is_some_and(|p| Placement::from_placed(p).side.is_bottom())
        });
        let turned = bottoms.count() % 2 == 1;
        let half = Angle(Angle::FULL_TURN.0 / 2);
        let flipped = Frame::new(Vec2::new(Nm::ZERO, Nm::ZERO), half, true).then(&module)?;
        // A module inside may be mirrored itself; then the copy puts its parts back.
        let (module, copy) = if module.mirror == turned {
            (module, flipped)
        } else {
            (flipped, module)
        };
        Some(Lying {
            part: self.out.parts.get(&read.path_of(part))?,
            module,
            copy,
            turned,
        })
    }

    /// The pin of the track end `end` and its part, if its pad is not met in the copy. `next` is the other end of the span.
    fn missed(
        &self,
        read: &Read<'_, '_>,
        at: usize,
        end: &TrackNode,
        next: &TrackNode,
    ) -> Option<(Path, usize)> {
        let NodePos::Pad { part, pin } = &end.pos else {
            return None;
        };
        let index = *self.parts.get(part)?;
        let lying = self.lying(read, index, at)?;
        let towards = match &next.pos {
            NodePos::Fixed(point) => Some(*point),
            NodePos::Pad { part, pin } => self
                .lying(read, *self.parts.get(part)?, at)
                .and_then(|l| l.module.apply_point(l.pads(pin).next()?.center)),
            _ => None,
        };
        let centers = lying
            .pads(pin)
            .filter_map(|pad| lying.module.apply_point(pad.center));
        // Of several pads of a pin the router takes the nearest, too.
        let center = match towards {
            Some(to) => centers.min_by_key(|c| square(*c, to)),
            None => centers.into_iter().next(),
        }?;
        let on_pad = |pad: &Pad| area(pad, &lying.copy).is_some_and(|shape| shape.contains(center));
        (!lying.pads(pin).any(on_pad)).then(|| (pin.clone(), index))
    }

    /// A pin whose pad `shape` touches in the module and not in the copy, and its part.
    fn left(
        &self,
        read: &Read<'_, '_>,
        at: usize,
        nets: &[Path],
        on: &ZoneLayer,
        shape: &Shape,
    ) -> Option<(Path, usize)> {
        let below = (at + 1..read.design.instances.len()).take_while(|i| read.depth(*i) > read.depth(at));
        for index in below.filter(|i| read.is_component(*i)) {
            let Some(lying) = self.lying(read, index, at) else {
                continue;
            };
            let touches = |pin: &Path, frame: &Frame| {
                let mut pads = lying.pads(pin).filter(|pad| lying.is_on(pad, on));
                pads.any(|pad| area(pad, frame).is_some_and(|a| a.intersection(shape).area() > 0))
            };
            let mut pins: Vec<&Path> = lying.part.pins.iter().flatten().collect();
            pins.sort();
            pins.dedup();
            let of_net = |pin: &&&Path| {
                let net = self.out.nets.iter().find(|n| n.pins.contains(pin));
                net.is_some_and(|n| nets.contains(&n.name))
            };
            let lost = |pin: &&&Path| touches(pin, &lying.module) && !touches(pin, &lying.copy);
            if let Some(pin) = pins.iter().filter(of_net).find(lost) {
                return Some(((*pin).clone(), index));
            }
        }
        None
    }
}

impl Lying<'_> {
    fn pads(&self, pin: &Path) -> impl Iterator<Item = &Pad> {
        let pads = self.part.footprint.pads.iter().zip(&self.part.pins);
        pads.filter(move |(_, p)| p.as_ref() == Some(pin))
            .map(|(pad, _)| pad)
    }

    /// Whether a pad has copper on a layer the module names.
    fn is_on(&self, pad: &Pad, layer: &ZoneLayer) -> bool {
        let far = match pad.kind {
            PadKind::Plated(_) => return true,
            PadKind::Hole(_) => return false,
            PadKind::Smd => self.turned,
            PadKind::SmdFar => !self.turned,
        };
        match layer {
            ZoneLayer::Top => !far,
            ZoneLayer::Bottom => far,
            ZoneLayer::Inner(_) | ZoneLayer::Named(_) => false,
        }
    }
}

fn square(a: Point2, b: Point2) -> i128 {
    let (x, y) = (
        i128::from(a.x.0) - i128::from(b.x.0),
        i128::from(a.y.0) - i128::from(b.y.0),
    );
    x * x + y * y
}

/// The copper of a pad through `frame`.
fn area(pad: &Pad, frame: &Frame) -> Option<Shape> {
    let ring: Option<Vec<Point2>> = pad.copper().iter().map(|p| frame.apply_point(*p)).collect();
    Shape::from_contours(&[ring?]).ok()
}
