//! Affinities on the board (`docs/04-fields.typ`, "Purpose and affinity"): where a part belongs, measured
//! on the placed footprints. [`terms`] lowers the elaborated affinities to plain anchors (a part and a pad
//! center in the part's frame), which a placement solver can evaluate for any candidate placement through
//! [`measure`] and [`soft_cost`]; [`evaluate`] measures them on the current placements.

use std::collections::BTreeMap;

use crate::sketch::Frame;
use zap_base::num::Point2;
use zap_model::{
    Affinity, AffinityEnd, AffinityKind, Design, NodeKind, Path, PlaceAnchor, Purpose, purpose_label,
};

use crate::board::Placements;
use crate::board::footprint::{Footprints, resolve};

#[cfg(test)]
mod tests;

/// A point on a part: the center of one of its pads, in the part's own frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub part: Path,
    pub offset: Point2,
    /// The copper of the pad, in the part's own frame, where a distance counts from its edge; empty where it counts
    /// from `offset`.
    pub outline: Vec<Point2>,
}

/// What a term measures, on anchors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermKind {
    /// The distance between the nearest anchors of the two sides.
    Distance { a: Vec<Anchor>, b: Vec<Anchor> },
    /// The area of the polygon through the anchors, in order.
    Loop { points: Vec<Anchor> },
    /// The area of the convex hull of the anchors.
    Hull { points: Vec<Anchor> },
}

/// One affinity lowered to anchors: plain data a placement solver can evaluate for candidate placements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AffinityTerm {
    /// The affinity's index in the elaborated list.
    pub index: usize,
    pub kind: TermKind,
}

impl AffinityTerm {
    /// The parts whose placement moves the term, in path order.
    pub fn parts(&self) -> Vec<&Path> {
        let mut parts: Vec<&Path> = match &self.kind {
            TermKind::Distance { a, b } => a.iter().chain(b).map(|x| &x.part).collect(),
            TermKind::Loop { points } | TermKind::Hull { points } => points.iter().map(|x| &x.part).collect(),
        };
        parts.sort();
        parts.dedup();
        parts
    }
}

/// A measured term: its value in SI units (meters, or square meters for a loop) and the points that show
/// it (the two nearest anchors, or the loop's corners), in board coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    pub value: f64,
    pub points: Vec<Point2>,
}

/// An affinity on the current placements. `measured` is `None` when a part of it has no placement or no
/// pad for the pin it names.
#[derive(Clone, Debug, PartialEq)]
pub struct AffinityStatus {
    pub index: usize,
    pub measured: Option<Measure>,
    /// From 0 to 1 ([`Affinity::score`]); 0 when violated.
    pub score: Option<f64>,
    pub violated: bool,
}

/// The pin on a pad, the center of the pad and its copper.
type PinPad = (Option<Path>, Point2, Vec<Point2>);
/// The pad centers of every pin of the parts at or below `part`, in the parts' own frames.
struct Pads<'a> {
    design: &'a Design,
    footprints: &'a Footprints,
    cache: BTreeMap<Path, Vec<PinPad>>,
}

impl Pads<'_> {
    fn of_part(&mut self, part: &Path) -> &[PinPad] {
        if !self.cache.contains_key(part) {
            let resolved = resolve(self.design, part, self.footprints);
            let pads = resolved
                .footprint
                .pads
                .iter()
                .enumerate()
                .map(|(i, pad)| (resolved.pins.get(i).cloned().flatten(), pad.center, pad.copper()))
                .collect();
            self.cache.insert(part.clone(), pads);
        }
        self.cache.get(part).map_or(&[], Vec::as_slice)
    }

    fn is_part(&self, path: &Path) -> bool {
        self.design.is_on_board(path)
    }

    /// Every pad of every part at or below `path`.
    fn part_anchors(&mut self, path: &Path) -> Vec<Anchor> {
        let mut out = Vec::new();
        for part in self.parts_below(path) {
            for (_, center, copper) in self.of_part(&part) {
                out.push(Anchor {
                    part: part.clone(),
                    offset: *center,
                    outline: copper.clone(),
                });
            }
        }
        out
    }

    fn parts_below(&self, path: &Path) -> Vec<Path> {
        self.design
            .instances()
            .range(path.clone()..)
            .take_while(|(p, _)| p.starts_with(path))
            .map(|(p, _)| p.clone())
            .filter(|p| self.is_part(p))
            .collect()
    }

    /// The corners of the courtyards of the parts at or below `path`.
    fn corners(&self, path: &Path) -> Vec<Anchor> {
        let mut out = Vec::new();
        for part in self.parts_below(path) {
            let resolved = resolve(self.design, &part, self.footprints);
            out.extend(resolved.footprint.courtyard.iter().map(|&offset| Anchor {
                part: part.clone(),
                offset,
                outline: Vec::new(),
            }));
        }
        out
    }

    /// The pad of `pin`, with its outline where its edges count.
    fn pin_anchor(&mut self, pin: &Path, edges: bool) -> Option<Anchor> {
        let node = self.design.nodes().get(pin)?;
        if node.kind != NodeKind::Pin {
            return None;
        }
        let part = node.scope.clone();
        let (_, offset, copper) = self
            .of_part(&part)
            .iter()
            .find(|(p, ..)| p.as_ref() == Some(pin))?;
        let (offset, outline) = (*offset, if edges { copper.clone() } else { Vec::new() });
        Some(Anchor {
            part,
            offset,
            outline,
        })
    }

    fn end(&mut self, end: &AffinityEnd) -> Vec<Anchor> {
        match end {
            AffinityEnd::Part(p) => self.part_anchors(p),
            AffinityEnd::Pins(pins) => pins.iter().filter_map(|p| self.pin_anchor(p, true)).collect(),
        }
    }

    /// An end as placement anchors: the courtyard center of a part, the pad of each pin that has one.
    fn place_anchors(&mut self, end: &AffinityEnd) -> Vec<PlaceAnchor> {
        match end {
            AffinityEnd::Part(p) if self.is_part(p) => vec![PlaceAnchor::Center(p.clone())],
            AffinityEnd::Part(_) => Vec::new(),
            AffinityEnd::Pins(pins) => pins
                .iter()
                .filter_map(|pin| {
                    let anchor = self.pin_anchor(pin, false)?;
                    Some(PlaceAnchor::Pin {
                        part: anchor.part,
                        pin: pin.clone(),
                    })
                })
                .collect(),
        }
    }
}

/// The affinities as anchor terms, with the design's footprints. An affinity none of whose pins has a pad
/// gets a term with an empty side and never measures.
pub fn terms(design: &Design, affinities: &[Affinity], footprints: &Footprints) -> Vec<AffinityTerm> {
    let mut pads = Pads {
        design,
        footprints,
        cache: BTreeMap::new(),
    };
    affinities
        .iter()
        .enumerate()
        .map(|(index, affinity)| {
            let kind = match &affinity.kind {
                AffinityKind::Distance { a, b } => TermKind::Distance {
                    a: pads.end(a),
                    b: pads.end(b),
                },
                AffinityKind::Loop { pins } => TermKind::Loop {
                    points: pins.iter().filter_map(|p| pads.pin_anchor(p, false)).collect(),
                },
                AffinityKind::Hull { of } => TermKind::Hull {
                    points: of.iter().flat_map(|p| pads.corners(p)).collect(),
                },
            };
            AffinityTerm { index, kind }
        })
        .collect()
}

/// The pairs of anchors that pull toward each other: of every distance affinity that prefers lower values
/// (the default), each anchor of one end with each of the other, on different parts. An end without a pad
/// has no anchor.
pub fn attractions(
    design: &Design,
    affinities: &[Affinity],
    footprints: &Footprints,
) -> Vec<(PlaceAnchor, PlaceAnchor)> {
    let mut pads = Pads {
        design,
        footprints,
        cache: BTreeMap::new(),
    };
    let mut pairs = Vec::new();
    for affinity in affinities {
        let AffinityKind::Distance { a, b } = &affinity.kind else {
            continue;
        };
        if !affinity.prefers_lower() {
            continue;
        }
        let (ends_a, ends_b) = (pads.place_anchors(a), pads.place_anchors(b));
        for x in &ends_a {
            for y in &ends_b {
                if x.instance() != y.instance() {
                    pairs.push((x.clone(), y.clone()));
                }
            }
        }
    }
    pairs
}

fn locate(anchor: &Anchor, frame_of: &dyn Fn(&Path) -> Option<Frame>) -> Option<Point2> {
    frame_of(&anchor.part)?.apply_point(anchor.offset)
}

/// The pads of a side on the board.
fn on_board(side: &[Anchor], frame_of: &dyn Fn(&Path) -> Option<Frame>) -> Option<Vec<super::relation::Pad>> {
    side.iter()
        .map(|x| {
            let frame = frame_of(&x.part)?;
            let outline = x.outline.iter().map(|p| frame.apply_point(*p));
            let center = frame.apply_point(x.offset)?;
            Some(super::relation::Pad::new(
                x.part.clone(),
                None,
                center,
                outline.collect::<Option<_>>()?,
            ))
        })
        .collect()
}

/// Meters between two board points (nanometers).
fn distance(a: Point2, b: Point2) -> f64 {
    let dx = (i128::from(a.x.0) - i128::from(b.x.0)) as f64;
    let dy = (i128::from(a.y.0) - i128::from(b.y.0)) as f64;
    zap_base::num::math::sqrt(dx * dx + dy * dy) * 1e-9
}

/// The term on the parts' frames (part frame to board frame); `None` when a part has no frame or a side
/// has no anchor.
pub fn measure(term: &AffinityTerm, frame_of: &dyn Fn(&Path) -> Option<Frame>) -> Option<Measure> {
    match &term.kind {
        TermKind::Distance { a, b } if a.iter().chain(b).any(|x| !x.outline.is_empty()) => {
            let (a, b) = (on_board(a, frame_of)?, on_board(b, frame_of)?);
            super::relation::nearest(&a, &b).map(|(far, p, q, ..)| Measure {
                value: far * 1e-9,
                points: vec![p, q],
            })
        }
        TermKind::Hull { points } => {
            let corners: Option<Vec<Point2>> = points.iter().map(|x| locate(x, frame_of)).collect();
            let points = super::relation::hull(&corners?);
            (!points.is_empty()).then(|| Measure {
                value: super::relation::area(&points) as f64 * 1e-18,
                points,
            })
        }
        TermKind::Distance { a, b } => {
            let a: Vec<Point2> = a.iter().map(|x| locate(x, frame_of)).collect::<Option<_>>()?;
            let b: Vec<Point2> = b.iter().map(|x| locate(x, frame_of)).collect::<Option<_>>()?;
            let mut best: Option<(f64, Point2, Point2)> = None;
            for p in &a {
                for q in &b {
                    let d = distance(*p, *q);
                    if best.is_none_or(|(e, _, _)| d < e) {
                        best = Some((d, *p, *q));
                    }
                }
            }
            best.map(|(value, p, q)| Measure {
                value,
                points: vec![p, q],
            })
        }
        TermKind::Loop { points } => {
            if points.len() < 3 {
                return None;
            }
            let corners: Vec<Point2> = points
                .iter()
                .map(|x| locate(x, frame_of))
                .collect::<Option<_>>()?;
            let mut twice = 0.0;
            for (i, p) in corners.iter().enumerate() {
                let q = corners[(i + 1) % corners.len()];
                twice += (p.x.0 as f64) * (q.y.0 as f64) - (q.x.0 as f64) * (p.y.0 as f64);
            }
            Some(Measure {
                value: (twice / 2.0).abs() * 1e-18,
                points: corners,
            })
        }
    }
}

/// The soft cost of a placement for a solver: per measurable term `1 - score`, and per violated hard bound
/// `1` more plus the relative excess over the bound. Terms that do not measure (an unplaced part) cost
/// nothing. Zero is ideal; the scale is one per affinity.
pub fn soft_cost(
    affinities: &[Affinity],
    terms: &[AffinityTerm],
    frame_of: &dyn Fn(&Path) -> Option<Frame>,
) -> f64 {
    let mut cost = 0.0;
    for term in terms {
        let (Some(affinity), Some(m)) = (affinities.get(term.index), measure(term, frame_of)) else {
            continue;
        };
        cost += 1.0 - affinity.score(m.value);
        if affinity.violates(m.value) {
            let hi = affinity.bound.as_ref().map_or(f64::INFINITY, |b| b.hi());
            let excess = if hi.is_finite() && hi > 0.0 {
                ((m.value - hi) / hi).max(0.0)
            } else {
                0.0
            };
            cost += 1.0 + excess;
        }
    }
    cost
}

/// Every affinity on `placements` (composed through placed blocks).
pub fn evaluate(
    design: &Design,
    affinities: &[Affinity],
    placements: &Placements,
    footprints: &Footprints,
) -> Vec<AffinityStatus> {
    let terms = terms(design, affinities, footprints);
    let frame_of = |p: &Path| placements.world(p).map(|w| w.frame);
    terms
        .iter()
        .map(|term| {
            let measured = measure(term, &frame_of);
            let affinity = affinities.get(term.index);
            let (score, violated) = match (&measured, affinity) {
                (Some(m), Some(a)) => (Some(a.score(m.value)), a.violates(m.value)),
                _ => (None, false),
            };
            AffinityStatus {
                index: term.index,
                measured,
                score,
                violated,
            }
        })
        .collect()
}

/// `1.2mm` or `3.5mm2`.
fn shown(value: f64, area: bool) -> String {
    let scaled = if area { value * 1e6 } else { value * 1e3 };
    let text = format!("{scaled:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{}", if area { "mm2" } else { "mm" })
}

/// The text of an affinity for hover: its purpose's label (`c3: decoupling of u1.vdd, 1.2 mm (good)`), or
/// the affinity with its value.
pub fn label(affinity: &Affinity, purposes: &[Purpose], status: &AffinityStatus) -> String {
    let measured = status
        .measured
        .as_ref()
        .zip(status.score)
        .map(|(m, s)| (m.value, s));
    match affinity.purpose.and_then(|i| purposes.get(i)) {
        Some(p) => purpose_label(p, Some(affinity), measured),
        None => match measured {
            Some((value, score)) => format!(
                "{}: {} ({})",
                affinity.text(),
                shown(value, affinity.is_area()),
                if status.violated {
                    affinity.trouble(value)
                } else {
                    zap_model::quality(score)
                }
            ),
            None => affinity.text(),
        },
    }
}
