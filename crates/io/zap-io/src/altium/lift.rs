//! An Altium design as a Zap project: the sheets as the netlist, the board in the terms of KiCad's, and everything else
//! that a board states (stackup, cutouts, copper of any shape, keepouts, silkscreen, rules, classes, variants, 3D
//! models) beside it. [`crate::kicad::lift`] writes both.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;

use zap_base::num::{Angle, Nm, Point2};
use zap_model::ViaKind;

use crate::altium::connect::{Design, connect};
use crate::altium::pcb::{
    self, BOTTOM, Common, Corner, Expansion, KEEPOUT, MULTI, Purpose, Stacked, TOP, is_plane, on_circle,
};
use crate::altium::project::Fitting;
use crate::altium::record::Units;
use crate::altium::sch::At;
use crate::kicad::geom;
use crate::kicad::lift::{
    ARC_TOLERANCE, Area, Keepout, More, On, Override, SheetOf, Source, Stroke, Waived, Words, write_project,
};
use crate::kicad::names::string;
use crate::kicad::pcb::{Board, Edge, PcbVia, Track, Zone};
use crate::kicad::sch::Pt;
use crate::kicad::units::{zap_deg, zap_mm};
use crate::kicad::{Loss, Netlist, Output};

pub(super) use footprint::footprint;
use land::{Drawings, Drawn, Lands, Placed, file_name, pt};

mod footprint;
mod land;
mod letters;
mod rules;
#[cfg(test)]
mod tests;

/// What to import: the sheets of a project, its board, or both.
#[derive(Clone, Debug, Default)]
pub struct Input {
    /// The project name (`zap.toml`).
    pub name: String,
    /// The file that is imported, as the written files name it.
    pub file: String,
    pub design: Option<Design>,
    pub board: Option<pcb::Board>,
}

const WORDS: Words = Words {
    tool: "Altium",
    command: "zap import altium",
    report: "altium-import.md",
};

pub fn lift(input: &Input) -> Output {
    let mut netlist = input.design.as_ref().map(connect);
    let variants = match (&input.design, &netlist) {
        (Some(design), Some(netlist)) => variants(design, netlist),
        _ => Vec::new(),
    };
    let sheets = input
        .design
        .iter()
        .flat_map(|d| {
            d.instances.iter().map(|i| SheetOf {
                names: i.path.clone(),
                parent: i.parent,
                file: d.sheets[i.sheet].0.clone(),
            })
        })
        .collect();
    let mut losses = Vec::new();
    let mut more = More::default();
    let board = input.board.as_ref().map(|board| {
        let mut lifter = Lifter::new(board);
        let out = lifter.board();
        lifter.bodies(&out, netlist.as_mut());
        losses = lifter.losses;
        more = lifter.more;
        out
    });
    more.variants = variants;
    let mut out = write_project(&Source {
        words: &WORDS,
        name: &input.name,
        file: input.file.clone(),
        netlist,
        sheets,
        board: board.as_ref(),
        more,
        losses,
    });
    out.losses.dedup();
    out
}

fn variants(design: &Design, netlist: &Netlist) -> Vec<(String, Vec<(String, Override)>)> {
    let mut out = Vec::new();
    for variant in &design.project.variants {
        let mut parts: BTreeMap<&str, Override> = BTreeMap::new();
        for change in &variant.changes {
            let part = parts.entry(&change.designator).or_default();
            match change.fitting {
                Fitting::Fitted => {}
                Fitting::NotFitted => part.not_fitted = true,
                Fitting::Alternate => part.value = Some(change.part.clone()).filter(|p| !p.is_empty()),
            }
        }
        for (designator, name, value) in &variant.parameters {
            // A value `=Capacitance` is that of another parameter, which the variant can change as well.
            let of_variant = |wanted: &str| {
                let own = variant
                    .parameters
                    .iter()
                    .find(|(d, n, _)| d == designator && n.eq_ignore_ascii_case(wanted));
                own.map(|(_, _, value)| value.as_str())
            };
            let of_part = |wanted: &str| {
                let fields = &netlist.parts.get(designator)?.fields;
                fields
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(wanted))
                    .map(|(_, value)| value.as_str())
            };
            let value = match value.strip_prefix('=') {
                Some(wanted) => of_variant(wanted).or_else(|| of_part(wanted)),
                None => Some(value.as_str()),
            };
            let Some(value) = value.filter(|v| !v.eq_ignore_ascii_case("<no parameter>")) else {
                continue;
            };
            let part = parts.entry(designator).or_default();
            if name.eq_ignore_ascii_case("Comment") {
                part.value = Some(value.to_owned());
            } else {
                part.fields.push((name.clone(), value.to_owned()));
            }
        }
        let parts = parts
            .into_iter()
            .map(|(part, change)| (part.to_owned(), change))
            .collect();
        out.push((variant.name.clone(), parts));
    }
    out
}

struct Lifter<'b> {
    board: &'b pcb::Board,
    /// The copper layers of the stack, from the top.
    copper: Vec<u8>,
    /// What is drawn on the planes.
    cuts: Vec<(u8, Vec<Pt>)>,
    more: More,
    losses: Vec<Loss>,
}

/// What a stroke covers: a line with round ends as a polygon.
fn band(points: &[Pt], width: i64) -> Vec<Pt> {
    let normal = |a: Pt, b: Pt| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let length = zap_base::num::math::hypot(dx, dy).max(1.0);
        let half = width as f64 / 2.0;
        (-dy / length * half, dx / length * half)
    };
    let round = |v: f64| zap_base::num::round::round_f64_to_i64(v).unwrap_or(0);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let before = i
            .checked_sub(1)
            .and_then(|i| points.get(i))
            .map(|q| normal(*q, *p));
        let after = points.get(i + 1).map(|q| normal(*p, *q));
        let (nx, ny) = match (before, after) {
            (Some(a), Some(b)) => {
                // Along the middle of the two, as far out as both sides reach.
                let (x, y) = (a.0 + b.0, a.1 + b.1);
                let (square, half) = (x * x + y * y, width as f64 / 2.0);
                let reach = if square > 1.0 {
                    2.0 * half * half / square
                } else {
                    0.0
                };
                (x * reach, y * reach)
            }
            (Some(n), None) | (None, Some(n)) => n,
            (None, None) => return Vec::new(),
        };
        left.push(Pt {
            x: p.x + round(nx),
            y: p.y + round(ny),
        });
        right.push(Pt {
            x: p.x - round(nx),
            y: p.y - round(ny),
        });
    }
    // The round ends of the pen.
    let cap = |from: Option<&Pt>, to: Option<&Pt>, end: Option<&Pt>, inner: Option<&Pt>| -> Vec<Pt> {
        let (Some(from), Some(to), Some(end), Some(inner)) = (from, to, end, inner) else {
            return Vec::new();
        };
        let (nx, ny) = normal(*inner, *end);
        let tip = Pt {
            x: end.x + round(ny),
            y: end.y - round(nx),
        };
        geom::arc(*from, tip, *to, 10_000)
    };
    let last = points.len().saturating_sub(1);
    let end = cap(
        left.last(),
        right.last(),
        points.last(),
        last.checked_sub(1).and_then(|i| points.get(i)),
    );
    let start = cap(right.first(), left.first(), points.first(), points.get(1));
    left.extend(end);
    left.extend(right.into_iter().rev().skip(1));
    left.extend(start);
    left.pop();
    left
}

/// What a pen leaves that is put down and not moved: a polygon around its circle, so that it is as wide everywhere.
fn dot(center: At, radius: i64) -> Vec<Pt> {
    const CORNERS: i64 = 32;
    // One over the cosine of half the angle between two corners.
    let around = radius + radius * 484 / 100_000 + 1;
    (0..CORNERS)
        .map(|n| pt(on_circle(center, around, Angle(FULL_TURN / CORNERS * n))))
        .collect()
}

/// What areas are joined and grown with.
mod geometry {
    pub(super) use zap_geom::poly::{Contour, Join, Shape};
    pub(super) const TOLERANCE: zap_base::num::Nm = zap_base::num::Nm(5_000);
}

fn point(p: Pt) -> Point2 {
    Point2::new(Nm(p.x), Nm(p.y))
}

/// The points of an outline, its arcs as polylines.
fn flat(outline: &[Corner]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    for (i, corner) in outline.iter().enumerate() {
        out.push(pt(corner.at));
        let next = &outline[(i + 1) % outline.len()];
        if let Some(through) = corner.through {
            out.extend(geom::arc(pt(corner.at), pt(through), pt(next.at), ARC_TOLERANCE));
            out.pop();
        }
    }
    out.dedup();
    out
}

fn bounds(points: &[Pt]) -> Option<(Pt, Pt)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(a, b), p| {
        (
            Pt {
                x: a.x.min(p.x),
                y: a.y.min(p.y),
            },
            Pt {
                x: b.x.max(p.x),
                y: b.y.max(p.y),
            },
        )
    }))
}

fn overlap(a: &[Pt], b: &[Pt]) -> bool {
    let (Some((a0, a1)), Some((b0, b1))) = (bounds(a), bounds(b)) else {
        return false;
    };
    a0.x < b1.x && b0.x < a1.x && a0.y < b1.y && b0.y < a1.y
}

const FULL_TURN: i64 = 360_000_000;

/// Twice the area of a square of ten micrometers: less than that is a point somebody left there.
const LEAST: i128 = 200_000_000;

/// Twice the area.
fn area(points: &[Pt]) -> i128 {
    let next = points.iter().cycle().skip(1);
    let cross = |(p, q): (&Pt, &Pt)| i128::from(p.x) * i128::from(q.y) - i128::from(q.x) * i128::from(p.y);
    points.iter().zip(next).map(cross).sum::<i128>().abs()
}

fn contains(ring: &[Pt], p: Pt) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crossed = ring.iter().zip(next).filter(|(a, b)| {
        (a.y > p.y) != (b.y > p.y) && {
            let (dx, dy) = (i128::from(b.x - a.x), i128::from(b.y - a.y));
            let (px, py) = (i128::from(p.x - a.x), i128::from(p.y - a.y));
            (px * dy < dx * py) == (dy > 0)
        }
    });
    crossed.count() % 2 == 1
}

/// A figure of any kind: strokes stay strokes where a layer has them.
enum Shape {
    /// Two points, or an arc by its ends and middle.
    Stroke {
        points: Vec<Pt>,
        width: i64,
    },
    Area {
        outline: Vec<Pt>,
        holes: Vec<Vec<Pt>>,
    },
}

impl Shape {
    /// It as a part of a footprint, where an area has no holes.
    fn drawn(self) -> Drawn {
        match self {
            Shape::Stroke { points, width } => Drawn::Line { points, width },
            Shape::Area { outline, .. } => Drawn::Area { points: outline },
        }
    }

    /// The points it is drawn through.
    fn points(&self) -> &[Pt] {
        match self {
            Shape::Stroke { points, .. } | Shape::Area { outline: points, .. } => points,
        }
    }

    /// The points of the figure's outline.
    fn filled(self) -> (Vec<Pt>, Vec<Vec<Pt>>) {
        match self {
            Shape::Stroke { points, width } => {
                let points = match points[..] {
                    [a, b, c] => {
                        let mut out = vec![a];
                        out.extend(geom::arc(a, b, c, 10 * ARC_TOLERANCE));
                        out
                    }
                    _ => points,
                };
                (band(&points, width), Vec::new())
            }
            Shape::Area { outline, holes } => (outline, holes),
        }
    }
}

struct Drawing {
    common: Common,
    /// The kind of figure and its place among those of the file.
    of: (&'static str, usize),
    shape: Shape,
}

impl<'b> Lifter<'b> {
    fn new(board: &'b pcb::Board) -> Lifter<'b> {
        Lifter {
            board,
            copper: board.copper(),
            cuts: Vec::new(),
            more: More::default(),
            losses: Vec::new(),
        }
    }

    fn lose(&mut self, kind: &'static str, message: impl Into<String>) {
        let loss = Loss::new(kind, message.into());
        if !self.losses.contains(&loss) {
            self.losses.push(loss);
        }
    }

    fn count(&mut self, kind: &'static str, count: usize, what: &str) {
        if count > 0 {
            self.lose(kind, format!("{count} {what}"));
        }
    }

    fn layers(&self) -> u8 {
        u8::try_from(self.copper.len()).unwrap_or(u8::MAX).max(2)
    }

    /// Where a layer is in the stack, from the top.
    fn position(&self, layer: u8) -> Option<u8> {
        if layer == BOTTOM {
            return Some(self.layers() - 1);
        }
        self.copper
            .iter()
            .position(|l| *l == layer)
            .and_then(|n| u8::try_from(n).ok())
    }

    fn layer_name(&self, position: u8) -> String {
        match position {
            0 => "F.Cu".to_owned(),
            n if n + 1 == self.layers() => "B.Cu".to_owned(),
            n => format!("In{n}.Cu"),
        }
    }

    /// The copper layers a figure is on, by position.
    fn positions(&self, layer: u8) -> Vec<u8> {
        match layer {
            MULTI => (0..self.layers()).collect(),
            _ => self.position(layer).into_iter().collect(),
        }
    }

    fn drawings(&mut self) -> Vec<Drawing> {
        let board = self.board;
        let mut out = Vec::new();
        let mut thin = 0;
        for (n, t) in board.tracks.iter().enumerate() {
            let ends = t.ends.map(pt);
            // The nanometers between two ends that mean one place are lost where lines are written.
            let is_dot = (ends[0].x - ends[1].x).abs() < 1_000 && (ends[0].y - ends[1].y).abs() < 1_000;
            if t.width <= 0 {
                thin += 1;
                continue;
            }
            let width = Units(t.width).nm().0;
            let shape = if is_dot {
                Shape::Area {
                    outline: dot(t.ends[0], t.width / 2),
                    holes: Vec::new(),
                }
            } else {
                Shape::Stroke {
                    points: ends.to_vec(),
                    width,
                }
            };
            out.push(Drawing {
                common: t.common,
                of: ("Track", n),
                shape,
            });
        }
        for (n, a) in board.arcs.iter().enumerate() {
            if a.width <= 0 || a.radius <= 0 {
                thin += 1;
                continue;
            }
            let on = |angle: i64| pt(on_circle(a.center, a.radius, Angle(angle)));
            // A stroke has two ends: a full circle is two of them.
            let halves = if a.sweep.0 >= FULL_TURN { 2 } else { 1 };
            let sweep = a.sweep.0 / halves;
            for half in 0..halves {
                let from = a.start.0 + half * sweep;
                let points = vec![on(from), on(from + sweep / 2), on(from + sweep)];
                let shape = Shape::Stroke {
                    points,
                    width: Units(a.width).nm().0,
                };
                out.push(Drawing {
                    common: a.common,
                    of: ("Arc", n),
                    shape,
                });
            }
        }
        for (n, f) in board.fills.iter().enumerate() {
            let [a, c] = f.corners.map(pt);
            let middle = Pt {
                x: (a.x + c.x) / 2,
                y: (a.y + c.y) / 2,
            };
            let turned = |p: Pt| {
                let (x, y) = crate::kicad::pcb::rotate((p.x - middle.x, p.y - middle.y), f.angle);
                Pt {
                    x: middle.x + x,
                    y: middle.y + y,
                }
            };
            let outline = [a, Pt { x: c.x, y: a.y }, c, Pt { x: a.x, y: c.y }]
                .map(turned)
                .to_vec();
            if area(&outline) > 0 {
                let shape = Shape::Area {
                    outline,
                    holes: Vec::new(),
                };
                out.push(Drawing {
                    common: f.common,
                    of: ("Fill", n),
                    shape,
                });
            }
        }
        for r in board.regions.iter().filter(|r| r.kind == 0 && !r.through_board) {
            let outline = flat(&r.outline);
            // The copper of a pour is poured again.
            let poured = r.common.polygon.is_some_and(|p| p < board.polygons.len());
            if outline.len() < 3 || poured {
                continue;
            }
            let holes = r
                .holes
                .iter()
                .map(|h| h.iter().copied().map(pt).collect())
                .collect();
            out.push(Drawing {
                common: r.common,
                of: ("Region", r.index),
                shape: Shape::Area { outline, holes },
            });
        }
        self.count(
            "board.track_width",
            thin,
            "tracks or arcs without a width are left out",
        );
        out
    }

    /// The board, and in `more` what goes beside it.
    fn board(&mut self) -> Board {
        let board = self.board;
        let rules = rules::lift(board);
        self.more.classes = rules.classes;
        self.more.matched = rules.matched;
        self.more.longest = rules.longest;
        self.more.notes = rules.notes;
        self.more.pullback = rules::edge(board);
        let mut target = rules.target;
        if let Some(thickness) = self.stack() {
            target.insert(0, format!("board_thickness: {}", zap_mm(thickness)));
        }
        self.more.target = Some(target);

        let mut drawn: BTreeMap<usize, Drawings> = BTreeMap::new();
        let mut copper = Vec::new();
        let mut mechanical = 0;
        let mut far_silk = 0;
        let mut against_pads = 0;
        for drawing in self.drawings() {
            let common = drawing.common;
            let part = common
                .component
                .and_then(|c| board.components.get(c).map(|p| (c, p)));
            if common.keepout || common.layer == KEEPOUT {
                let layers = if common.layer == KEEPOUT {
                    (0..self.layers()).collect()
                } else {
                    self.positions(common.layer)
                };
                let (outline, _) = drawing.shape.filled();
                if common.against & (pcb::COPPER | pcb::VIAS) == 0 {
                    against_pads += 1;
                } else if area(&outline) > LEAST && !layers.is_empty() {
                    let only_vias = common.against & pcb::COPPER == 0;
                    self.more.keepouts.push(Keepout {
                        only_vias,
                        layers,
                        outline,
                        holes: Vec::new(),
                    });
                }
                continue;
            }
            let bottom = matches!(common.layer, 34 | 36 | 38);
            match (common.layer, part) {
                (33 | 34, Some((n, part))) => {
                    if part.bottom != bottom {
                        far_silk += 1;
                        self.draw(On::Silk { bottom }, drawing.shape);
                        continue;
                    }
                    drawn.entry(n).or_default().silk.push(drawing.shape.drawn());
                }
                (33 | 34, None) => self.draw(On::Silk { bottom }, drawing.shape),
                (35 | 36, _) => self.draw(On::Paste { bottom }, drawing.shape),
                (37 | 38, _) => self.draw(On::Mask { bottom }, drawing.shape),
                // What is drawn on a plane is taken out of it.
                (layer, _) if is_plane(layer) => copper.push(drawing),
                (layer, _) if !self.positions(layer).is_empty() => copper.push(drawing),
                (layer, part) => match (board.purposes.get(&layer), part) {
                    (Some(Purpose::Assembly { bottom }), Some((n, part))) if part.bottom == *bottom => {
                        drawn.entry(n).or_default().fab.push(drawing.shape.drawn());
                    }
                    (Some(Purpose::Assembly { bottom }), None) => {
                        self.draw(On::Assembly { bottom: *bottom }, drawing.shape);
                    }
                    _ => mechanical += 1,
                },
            }
        }
        self.count(
            "board.mechanical",
            mechanical,
            "lines and areas on mechanical and drill drawing layers are not imported: they are no assembly drawing of the \
             parts there",
        );
        self.count(
            "board.keepout",
            against_pads,
            "keepouts are against pads or tracks alone and are not imported",
        );
        self.count(
            "board.far_silk",
            far_silk,
            "drawings of parts are on the silkscreen of the other side; they are the board's",
        );
        self.texts();

        let mut out = Board {
            version: 0,
            copper: (0..self.layers()).map(|n| self.layer_name(n)).collect(),
            zap_layers: self.layers(),
            ..Board::default()
        };
        let outline = flat(&board.outline);
        if outline.len() >= 3 {
            out.edges.push(Edge::Poly(outline));
        } else {
            self.lose(
                "board.outline_open",
                "the board has no outline; it gets one around the parts",
            );
        }
        let cutouts = board
            .regions
            .iter()
            .filter(|r| r.through_board)
            .map(|r| flat(&r.outline));
        self.more.cutouts = cutouts.filter(|c| c.len() >= 3).collect();

        let mut lands = Lands::default();
        let mut placed_losses = Vec::new();
        for placed in land::placed(board, &mut drawn, &mut placed_losses) {
            let nets: Vec<Option<String>> = placed
                .pads
                .iter()
                .map(|p| board.net(&p.common).map(str::to_owned))
                .collect();
            out.footprints.push(lands.place(&placed, &nets));
        }
        self.losses.extend(placed_losses);
        self.losses.append(&mut lands.losses);
        for larger in lands.more.drain(..) {
            let last = self.layers() - 1;
            let positions = match larger.side {
                0 => 0..1,
                1 => 1..last,
                _ => last..last + 1,
            };
            let area = |on, grown| Area {
                net: larger.net.clone(),
                on,
                outline: larger.outline.clone(),
                holes: Vec::new(),
                grown: Nm(grown),
            };
            self.more.areas.extend(positions.map(|n| area(On::Copper(n), 0)));
            if let Some(mask) = larger.mask {
                self.more.areas.push(Area {
                    net: None,
                    ..area(
                        On::Mask {
                            bottom: larger.side == 2,
                        },
                        mask,
                    )
                });
            }
        }
        self.vias(&mut out, &lands.moved);
        self.copper(copper, &mut out, &lands.moved);
        self.within_keepouts();
        self.ties(&out);
        self.pours(&mut out);
        out
    }

    /// A ring around a hole keeps pours off the copper that is drawn there. What is drawn is meant to be there.
    fn within_keepouts(&mut self) {
        let mut within = 0;
        for area in &self.more.areas {
            let On::Copper(position) = area.on else { continue };
            for keepout in &mut self.more.keepouts {
                if keepout.layers.contains(&position) && overlap(&area.outline, &keepout.outline) {
                    keepout.holes.push(area.outline.clone());
                    within += 1;
                }
            }
        }
        self.count(
            "board.in_keepout",
            within,
            "areas of copper reach into a keepout, which does not hold there",
        );
    }

    /// Parts whose copper joins nets on purpose, which a check calls a short.
    fn ties(&mut self, out: &Board) {
        let least = rules::least(self.board, "min_clearance").unwrap_or_default();
        for (component, footprint) in self.board.components.iter().zip(&out.footprints) {
            let mut nets: Vec<&str> = footprint.pads.iter().filter_map(|p| p.net.as_deref()).collect();
            nets.sort_unstable();
            nets.dedup();
            if !component.net_tie || nets.len() < 2 {
                continue;
            }
            let corners = footprint.pads.iter().flat_map(|p| {
                let at = footprint.pad_center(p);
                let reach = p.size.0.0.max(p.size.1.0);
                [
                    Pt {
                        x: at.x - reach,
                        y: at.y - reach,
                    },
                    Pt {
                        x: at.x + reach,
                        y: at.y + reach,
                    },
                ]
            });
            let Some((a, b)) = bounds(&corners.collect::<Vec<_>>()) else {
                continue;
            };
            let why = format!(
                "the net tie {} joins {} on purpose",
                footprint.reference,
                nets.join(" and ")
            );
            // A via of one net beside the copper of the tie, which has the other.
            let near = out
                .vias
                .iter()
                .filter(|v| v.net.as_deref().is_some_and(|n| nets.contains(&n)))
                .any(|via| {
                    self.more.areas.iter().any(|area| {
                        let Some((p, q)) = bounds(&area.outline) else {
                            return false;
                        };
                        let of_tie = a.x <= p.x && a.y <= p.y && q.x <= b.x && q.y <= b.y;
                        let of_other =
                            area.net.as_deref().is_some_and(|n| nets.contains(&n)) && area.net != via.net;
                        let out_of = |v: i64, low: i64, high: i64| (low - v).max(v - high).max(0) as f64;
                        let (dx, dy) = (out_of(via.at.x, p.x, q.x), out_of(via.at.y, p.y, q.y));
                        let gap = zap_base::num::math::hypot(dx, dy) - via.size.0 as f64 / 2.0;
                        of_tie && of_other && gap > 0.0 && gap < least.0 as f64
                    })
                });
            if near {
                let grown = (
                    Pt {
                        x: a.x - least.0,
                        y: a.y - least.0,
                    },
                    Pt {
                        x: b.x + least.0,
                        y: b.y + least.0,
                    },
                );
                self.more.waived.push(Waived {
                    code: "drc.clearance",
                    within: grown,
                    why: why.clone(),
                });
            }
            self.more.waived.push(Waived {
                code: "drc.short",
                within: (a, b),
                why,
            });
        }
    }

    fn draw(&mut self, on: On, shape: Shape) {
        match (shape, on) {
            (Shape::Stroke { points, width }, On::Silk { .. } | On::Assembly { .. }) => {
                let points = match points[..] {
                    [a, b, c] => std::iter::once(a)
                        .chain(geom::arc(a, b, c, ARC_TOLERANCE))
                        .collect(),
                    _ => points,
                };
                self.more.strokes.push(Stroke {
                    on,
                    points,
                    width: Nm(width),
                });
            }
            (shape, _) => {
                let (outline, holes) = shape.filled();
                self.more.areas.push(Area {
                    net: None,
                    on,
                    outline,
                    holes,
                    grown: Nm::ZERO,
                });
            }
        }
    }

    /// The stackup, and how thick the board is by it.
    fn stack(&mut self) -> Option<Nm> {
        let mut layers = Vec::new();
        let mut thickness = 0;
        let mut dielectric = true;
        let mut complete = true;
        for layer in &self.board.stack {
            match layer {
                Stacked::Copper {
                    thickness: weight, ..
                } => {
                    complete &= dielectric && *weight > 0;
                    dielectric = false;
                    let weight = rules::neat(Units(*weight).nm());
                    thickness += weight.0;
                    layers.push(format!("copper(weight: {})", zap_mm(weight)));
                }
                Stacked::Dielectric { kind: 3, .. } => {}
                Stacked::Dielectric {
                    name,
                    height,
                    constant,
                    material,
                    kind,
                } => {
                    // Under the lowest copper there is nothing.
                    if *height <= 0 || layers.is_empty() {
                        continue;
                    }
                    dielectric = true;
                    let height = rules::neat(Units(*height).nm());
                    thickness += height.0;
                    let word = if *kind == 2 { "prepreg" } else { "core" };
                    let name = if material.is_empty() { name } else { material };
                    let er = if *constant > 0 {
                        format!(", er: {}", crate::kicad::units::kicad_mm(Nm(constant * 1000)))
                    } else {
                        String::new()
                    };
                    layers.push(format!(
                        "{word}(name: {}, thickness: {}{er})",
                        string(name),
                        zap_mm(height)
                    ));
                }
            }
        }
        if !complete || self.copper.len() < 2 {
            self.lose(
                "board.stackup",
                "the layer stack does not state every thickness; the board has that of the target",
            );
            return None;
        }
        self.more.stack = Some(format!("Stackup {{ layers: [\n  {}] }}", layers.join(",\n  ")));
        Some(Nm(thickness))
    }

    fn vias(&mut self, out: &mut Board, moved: &BTreeMap<Pt, Pt>) {
        let last = self.layers() - 1;
        let mut layered = 0;
        for via in &self.board.vias {
            let (Some(a), Some(b)) = (self.position(via.span.0), self.position(via.span.1)) else {
                self.lose(
                    "board.via_layer",
                    "a via between layers that the stack does not have is not imported",
                );
                continue;
            };
            let (a, b) = (a.min(b), a.max(b));
            layered += usize::from(via.layered);
            let at = pt(via.at);
            // One through one dielectric only, as thin as a laser drills it, is said to be drilled by one.
            let kind = match (a == 0, b == last) {
                (true, true) => ViaKind::Through,
                _ if b == a + 1 && (a == 0 || b == last) && via.hole <= 60_000 => ViaKind::Micro,
                (false, false) => ViaKind::Buried,
                _ => ViaKind::Blind,
            };
            let tented = via.common.tented.0 && via.common.tented.1 || 2 * via.mask + via.diameter <= 0;
            out.vias.push(PcbVia {
                at: moved.get(&at).copied().unwrap_or(at),
                size: Units(via.diameter).nm(),
                drill: Units(via.hole).nm(),
                kind,
                layers: (self.layer_name(a), self.layer_name(b)),
                net: self.board.net(&via.common).map(str::to_owned),
                open: !tented,
            });
        }
        self.count(
            "board.via_diameter",
            layered,
            "vias have another diameter on other layers; they have the one of the top",
        );
    }

    /// The net of a figure of copper: its own, or that of the pad of its part that it covers.
    fn net_of(&self, common: &Common, shape: &Shape) -> Option<String> {
        if let Some(net) = self.board.net(common) {
            return Some(net.to_owned());
        }
        let component = common.component?;
        let Shape::Area { outline, .. } = shape else {
            return None;
        };
        let pads = self
            .board
            .pads
            .iter()
            .filter(|p| p.common.component == Some(component));
        let mut nets: Vec<&str> = pads
            .filter(|p| contains(outline, pt(p.at)))
            .filter_map(|p| self.board.net(&p.common))
            .collect();
        nets.sort_unstable();
        nets.dedup();
        match nets[..] {
            [net] => Some(net.to_owned()),
            _ => None,
        }
    }

    /// Copper of no net that a part has over pads of no net belongs to them, which a check cannot know. A pad has one
    /// waiver over all of its copper.
    fn over_pads(&mut self, common: &Common, shape: &Shape, out: &Board) {
        let Shape::Area { outline, .. } = shape else {
            return;
        };
        let Some(footprint) = common.component.and_then(|c| out.footprints.get(c)) else {
            return;
        };
        for pad in footprint
            .pads
            .iter()
            .filter(|p| p.net.is_none() && contains(outline, footprint.pad_center(p)))
        {
            let Some((a, b)) = bounds(outline) else { continue };
            let why = format!(
                "this copper is part of the pad {} of {}",
                pad.number, footprint.reference
            );
            if let Some(known) = self.more.waived.iter_mut().find(|w| w.why == why) {
                let (c, d) = known.within;
                known.within = bounds(&[a, b, c, d]).unwrap_or(known.within);
            } else {
                self.more.waived.push(Waived {
                    code: "drc.short",
                    within: (a, b),
                    why,
                });
            }
        }
    }

    /// Tracks, areas and the openings over them; what is drawn on a plane keeps its copper away.
    fn copper(&mut self, drawings: Vec<Drawing>, out: &mut Board, moved: &BTreeMap<Pt, Pt>) {
        let openings: BTreeMap<(&str, usize), &pcb::Opening> = self
            .board
            .openings
            .iter()
            .map(|o| ((o.object.as_str(), o.index), o))
            .collect();
        let by_rule = ["SolderMaskExpansion", "PasteMaskExpansion"].map(|k| rules::expansion(self.board, k));
        let mut ends = Ends::default();
        for at in out
            .footprints
            .iter()
            .flat_map(|f| f.pads.iter().map(|p| f.pad_center(p)))
        {
            ends.add(at);
        }
        for via in &out.vias {
            ends.add(via.at);
        }
        for drawing in &drawings {
            if let ("Track", Shape::Stroke { points, .. }) = (drawing.of.0, &drawing.shape) {
                for p in points {
                    ends.add(moved.get(p).copied().unwrap_or(*p));
                }
            }
        }
        let mut hatched = 0;
        for drawing in drawings {
            let common = drawing.common;
            if common.polygon.is_some_and(|p| p < self.board.polygons.len()) {
                hatched += 1;
                continue;
            }
            if is_plane(common.layer) {
                self.cuts.push((common.layer, drawing.shape.filled().0));
                continue;
            }
            let net = self.net_of(&common, &drawing.shape);
            if net.is_none() {
                self.over_pads(&common, &drawing.shape, out);
            }
            if let Some(opening) = openings.get(&drawing.of) {
                let bottom = common.layer == BOTTOM;
                let sides = [
                    (opening.mask, On::Mask { bottom }, by_rule[0]),
                    (opening.paste, On::Paste { bottom }, by_rule[1]),
                ];
                for (by, on, rule) in sides {
                    let Some(by) = by.filter(|_| matches!(common.layer, TOP | BOTTOM)) else {
                        continue;
                    };
                    let by = match by {
                        Expansion::Rule => rule,
                        Expansion::By(by) => by,
                    };
                    let (outline, holes) = match &drawing.shape {
                        Shape::Stroke { points, width } => Shape::Stroke {
                            points: points.clone(),
                            width: *width,
                        }
                        .filled(),
                        Shape::Area { outline, holes } => (outline.clone(), holes.clone()),
                    };
                    self.more.areas.push(Area {
                        net: None,
                        on,
                        outline,
                        holes,
                        grown: Units(by).nm(),
                    });
                }
            }
            for position in self.positions(common.layer) {
                match &drawing.shape {
                    // Copper of no net is a drawing.
                    Shape::Stroke { points, width } if net.is_none() => {
                        let (outline, holes) = Shape::Stroke {
                            points: points.clone(),
                            width: *width,
                        }
                        .filled();
                        let on = On::Copper(position);
                        self.more.areas.push(Area {
                            net: None,
                            on,
                            outline,
                            holes,
                            grown: Nm::ZERO,
                        });
                    }
                    Shape::Stroke { points, width } => {
                        let place = |p: Pt| ends.near(moved.get(&p).copied().unwrap_or(p));
                        let (Some(start), Some(end)) = (points.first(), points.last()) else {
                            continue;
                        };
                        let (start, end) = (place(*start), place(*end));
                        let mid = (points.len() == 3).then(|| points[1]);
                        if start == end && mid.is_none() {
                            continue;
                        }
                        out.tracks.push(Track {
                            start,
                            end,
                            mid,
                            width: Nm(*width),
                            layer: self.layer_name(position),
                            net: net.clone(),
                        });
                    }
                    Shape::Area { outline, holes } => self.more.areas.push(Area {
                        net: net.clone(),
                        on: On::Copper(position),
                        outline: outline.clone(),
                        holes: holes.clone(),
                        grown: Nm::ZERO,
                    }),
                }
            }
        }
        self.count(
            "board.hatched",
            hatched,
            "lines of hatched pours are left out; the pours are solid",
        );
    }

    /// How far a plane keeps from the copper of a hole. Altium counts from the wall of the hole.
    fn off_planes(&self) -> Nm {
        let vias = self
            .board
            .vias
            .iter()
            .map(|v| (v.plane.clearance, v.diameter - v.hole));
        let pads = self.board.pads.iter().filter(|p| p.hole > 0 && p.plated);
        let pads = pads.map(|p| {
            (
                p.plane.clearance,
                p.figures[1].size.0.min(p.figures[1].size.1) - p.hole,
            )
        });
        let least = vias
            .chain(pads)
            .map(|(clearance, ring)| clearance - ring / 2)
            .min()
            .unwrap_or(0);
        Units(least)
            .nm()
            .max(rules::least(self.board, "min_clearance").unwrap_or(Nm(100_000)))
    }

    /// What a pour keeps out of because a rule keeps it further from some nets than its own clearance, as from pairs of
    /// a certain impedance. A zone has one clearance to everything.
    fn further_off(
        &self,
        pour: rules::Subject<'_>,
        clearance: Nm,
        outline: &[Pt],
    ) -> Vec<(Vec<Pt>, Vec<Vec<Pt>>)> {
        let board = self.board;
        let (Some(layer), Some(position)) = (pour.layer, pour.layer.and_then(|l| self.position(l))) else {
            return Vec::new();
        };
        let far: BTreeMap<usize, &pcb::Rule> = (board.nets.iter().enumerate())
            .filter(|(_, net)| pour.net != Some(net.as_str()))
            .filter_map(|(n, net)| Some((n, rules::beside(board, pour, net)?)))
            .collect();
        let mut near: BTreeMap<Nm, Vec<geometry::Shape>> = BTreeMap::new();
        let mut add = |common: &Common, kind: &str, outline: &dyn Fn() -> Vec<Pt>| {
            let rule = common.net.and_then(|n| far.get(&n));
            if let Some(by) = rule
                .and_then(|r| rules::off(r, kind))
                .filter(|by| *by > clearance)
                && let Ok(shape) =
                    geometry::Shape::from_contours(&[outline().into_iter().map(point).collect()])
            {
                near.entry(by).or_default().push(shape);
            }
        };
        let stroke = |points: Vec<Pt>, width: i64| {
            Shape::Stroke {
                points,
                width: Units(width).nm().0,
            }
            .filled()
            .0
        };
        for t in board
            .tracks
            .iter()
            .filter(|t| t.common.layer == layer && t.width > 0)
        {
            add(&t.common, "Track", &|| match t.ends {
                [a, b] if a == b => dot(a, t.width / 2),
                ends => stroke(ends.map(pt).to_vec(), t.width),
            });
        }
        for a in board
            .arcs
            .iter()
            .filter(|a| a.common.layer == layer && a.width > 0)
        {
            let on = |part: i64| {
                pt(on_circle(
                    a.center,
                    a.radius,
                    Angle(a.start.0 + a.sweep.0 * part / 2),
                ))
            };
            add(&a.common, "Arc", &|| stroke(vec![on(0), on(1), on(2)], a.width));
        }
        for via in &board.vias {
            let span = [via.span.0, via.span.1].map(|l| self.position(l));
            if let [Some(a), Some(b)] = span
                && (a.min(b)..=a.max(b)).contains(&position)
            {
                add(&via.common, "Via", &|| dot(via.at, via.diameter / 2));
            }
        }
        let side = if position == 0 {
            0
        } else if position == self.layers() - 1 {
            2
        } else {
            1
        };
        for pad in board
            .pads
            .iter()
            .filter(|p| p.common.layer == layer || p.common.layer == MULTI)
        {
            let kind = if pad.hole > 0 { "THPad" } else { "SMDPad" };
            add(&pad.common, kind, &|| land::on_layer(pad, side));
        }
        let mut grown = Vec::new();
        for (by, shapes) in &near {
            let all = geometry::Shape::union_all(shapes);
            let by = Nm(by.0 + geometry::TOLERANCE.0);
            grown.extend(all.offset(by, geometry::Join::Round, geometry::TOLERANCE).ok());
        }
        let Ok(area) = geometry::Shape::from_contours(&[outline.iter().copied().map(point).collect()]) else {
            return Vec::new();
        };
        let ring = |c: &geometry::Contour| {
            c.points()
                .iter()
                .map(|p| Pt { x: p.x.0, y: p.y.0 })
                .collect::<Vec<_>>()
        };
        let off = geometry::Shape::union_all(&grown).intersection(&area);
        off.polygons()
            .iter()
            .map(|p| (ring(p.outer()), p.holes().iter().map(ring).collect()))
            .collect()
    }

    fn pours(&mut self, out: &mut Board) {
        let board = self.board;
        let holes: Vec<(u8, Vec<Pt>)> = (board.regions.iter())
            .filter(|r| r.kind == 1 && !r.through_board)
            .map(|r| (r.common.layer, flat(&r.outline)))
            .chain(std::mem::take(&mut self.cuts))
            .filter(|(_, outline)| outline.len() >= 3)
            .collect();
        let last = board.polygons.iter().map(|p| p.order).max().unwrap_or(0);
        let mut zones: Vec<(i64, Zone)> = Vec::new();
        for polygon in &board.polygons {
            let outline = flat(&polygon.outline);
            let layers = self.positions(polygon.layer);
            if outline.len() < 3 || layers.is_empty() {
                continue;
            }
            let net = polygon.net.and_then(|n| board.nets.get(n)).cloned();
            let subject = rules::Subject {
                net: net.as_deref(),
                pour: Some(&polygon.name),
                layer: Some(polygon.layer),
            };
            let mut pour = rules::pour(board, subject);
            if polygon.plane {
                pour = rules::plane(board, self.off_planes());
            }
            let off = if polygon.plane {
                Vec::new()
            } else {
                self.further_off(subject, pour.clearance, &outline)
            };
            let relief = pour.relief.unwrap_or((Nm(254_000), Nm(254_000)));
            zones.push((
                // Of planes the inner one, of pours the one that is poured first.
                if polygon.plane {
                    -i64::try_from(area(&outline) >> 40).unwrap_or(i64::MAX)
                } else {
                    last - polygon.order
                },
                Zone {
                    net,
                    layers: layers.iter().map(|l| self.layer_name(*l)).collect(),
                    holes: (holes.iter())
                        .filter(|(l, hole)| (*l == polygon.layer || *l == MULTI) && overlap(hole, &outline))
                        .map(|(_, hole)| hole.clone())
                        .collect(),
                    outline,
                    off,
                    clearance: pour.clearance,
                    pads: match (pour.apart, pour.relief) {
                        (true, _) => Some("no".to_owned()),
                        (false, None) => Some("yes".to_owned()),
                        _ => None,
                    },
                    thermal_gap: relief.1,
                    thermal_width: relief.0,
                    priority: 0,
                    islands: polygon.islands,
                    keepout: false,
                },
            ));
        }
        // Only the order counts, and only among those that meet.
        let mut orders: Vec<i64> = zones.iter().map(|(order, _)| *order).collect();
        orders.sort_unstable();
        orders.dedup();
        for n in 0..zones.len() {
            let (order, zone) = &zones[n];
            let meets = zones.iter().enumerate().any(|(m, (_, other))| {
                m != n
                    && other.layers.iter().any(|l| zone.layers.contains(l))
                    && overlap(&other.outline, &zone.outline)
            });
            let place = orders.iter().position(|o| o == order).unwrap_or(0);
            let priority = if meets {
                i64::try_from(place).unwrap_or(0)
            } else {
                0
            };
            let mut zone = zone.clone();
            zone.priority = priority;
            out.zones.push(zone);
        }
        for layer in self.copper.clone() {
            if is_plane(layer) && !board.polygons.iter().any(|p| p.layer == layer) {
                self.lose("board.plane", "an internal plane states no area; it is empty");
            }
        }
    }

    /// The 3D models of the parts, and simple bodies where a part has no model.
    fn bodies(&mut self, out: &Board, netlist: Option<&mut Netlist>) {
        let board = self.board;
        let mut files: BTreeMap<usize, String> = BTreeMap::new();
        let mut taken = BTreeSet::new();
        // Of one footprint, the bodies of the first part count for all: the others differ by rounding.
        let mut of_land: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut unread = 0;
        for (n, component) in board.components.iter().enumerate() {
            let Some(footprint) = out.footprints.get(n) else {
                continue;
            };
            let bodies: Vec<&pcb::Body> = board.bodies.iter().filter(|b| b.component == Some(n)).collect();
            if bodies.is_empty() {
                continue;
            }
            let names: BTreeSet<&str> = bodies
                .iter()
                .filter_map(|b| b.model)
                .map(|m| board.models[m].name.as_str())
                .collect();
            let key = format!(
                "{}\u{0}{}",
                footprint.lib_id,
                names.into_iter().collect::<Vec<_>>().join("\u{0}")
            );
            if let Some(known) = of_land.get(&key) {
                self.more
                    .bodies
                    .insert(footprint.reference.clone(), known.clone());
                continue;
            }
            let placed = Placed {
                reference: String::new(),
                value: String::new(),
                pattern: String::new(),
                at: component.at,
                bottom: component.bottom,
                angle: component.angle,
                pads: Vec::new(),
                drawn: Drawings::default(),
            };
            let mut said = Vec::new();
            for body in bodies {
                let place = |p: Pt| format!("{}, {}", zap_mm(Nm(p.x)), zap_mm(Nm(-p.y)));
                let Some(model) = body.model else {
                    let (low, high) = (Units(body.heights.0).nm(), Units(body.heights.1).nm());
                    if body.outline.len() >= 3 && high > low {
                        let points = body
                            .outline
                            .iter()
                            .map(|p| format!("({})", place(placed.inside(pt(*p)))));
                        let points: Vec<String> = points.collect();
                        said.push(format!(
                            "extrude(polygon([{}]), height: {}), at: (0mm, 0mm, {})",
                            points.join(", "),
                            zap_mm(Nm(high.0 - low.0)),
                            zap_mm(low)
                        ));
                    }
                    continue;
                };
                if let Entry::Vacant(file) = files.entry(model) {
                    let Some(text) = inflate(&board.models[model].data) else {
                        unread += 1;
                        continue;
                    };
                    let name = &board.models[model].name;
                    let base = file_name(name.rsplit(['/', '\\']).next().unwrap_or(name));
                    let base = base
                        .rsplit_once('.')
                        .map_or(base.as_str(), |(stem, _)| stem)
                        .to_owned();
                    let names = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}_{n}")));
                    let name = names
                        .into_iter()
                        .find(|n| taken.insert(n.to_lowercase()))
                        .unwrap_or(base);
                    let path = format!("models/{name}.step");
                    self.more.files.push((path.clone(), text));
                    file.insert(path);
                }
                let at = placed.inside(pt(body.at));
                // The turn about z is counted on the board; from below it runs the other way.
                let flat = body.angle.0 + body.turns[2].0;
                let turn = if component.bottom {
                    flat + component.angle.0
                } else {
                    flat - component.angle.0
                };
                let turn = Angle(turn).normalized();
                let [x, y] = [body.turns[0], body.turns[1]].map(Angle::normalized);
                let mut text = format!(
                    "step({}), at: ({}, {})",
                    string(&format!("/{}", files[&model])),
                    place(at),
                    zap_mm(Units(body.up).nm())
                );
                if turn != Angle::ZERO {
                    text.push_str(&format!(", rot: {}", zap_deg(turn)));
                }
                if (x, y) != (Angle::ZERO, Angle::ZERO) {
                    text.push_str(&format!(", tilt: ({}, {})", zap_deg(x), zap_deg(y)));
                }
                said.push(text);
            }
            if !said.is_empty() {
                of_land.insert(key, said.clone());
                self.more.bodies.insert(footprint.reference.clone(), said);
            }
        }
        self.count(
            "board.model",
            unread,
            "3D models are not STEP files or cannot be read",
        );
        let free = board.bodies.iter().filter(|b| b.component.is_none()).count();
        self.count(
            "board.body",
            free,
            "3D bodies belong to no part; they are not imported",
        );
        if let Some(netlist) = netlist {
            split(netlist, &self.more.bodies);
        }
    }
}

/// A body belongs to a component here. A symbol whose parts have several gets a component for each.
fn split(netlist: &mut Netlist, bodies: &BTreeMap<String, Vec<String>>) {
    let mut kinds: BTreeMap<String, Vec<Option<&Vec<String>>>> = BTreeMap::new();
    for part in netlist.parts.values_mut() {
        let own = bodies.get(&part.reference);
        let kinds = kinds.entry(part.lib_id.clone()).or_default();
        let kind = kinds.iter().position(|k| *k == own).unwrap_or_else(|| {
            kinds.push(own);
            kinds.len() - 1
        });
        if kind == 0 {
            continue;
        }
        let id = format!("{}~{}", part.lib_id, kind + 1);
        if let Some(symbol) = netlist.lib.get(&part.lib_id) {
            let mut symbol = symbol.clone();
            symbol.id.clone_from(&id);
            netlist.lib.insert(id.clone(), symbol);
            part.lib_id = id;
        }
    }
}

fn inflate(data: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data).read_to_end(&mut out).ok()?;
    let text =
        String::from_utf8(out).unwrap_or_else(|e| e.as_bytes().iter().map(|b| char::from(*b)).collect());
    text.trim_start().starts_with("ISO-10303-21").then_some(text)
}

/// Where copper ends, to give an arc the ends of what it joins: Altium rounds both by themselves.
#[derive(Default)]
struct Ends(BTreeMap<(i64, i64), Vec<Pt>>);

impl Ends {
    const CELL: i64 = 2_000;

    fn cell(p: Pt) -> (i64, i64) {
        (p.x.div_euclid(Self::CELL), p.y.div_euclid(Self::CELL))
    }

    fn add(&mut self, p: Pt) {
        let points = self.0.entry(Self::cell(p)).or_default();
        if !points.contains(&p) {
            points.push(p);
        }
    }

    /// The nearest known point within a micrometer, or the point itself.
    fn near(&self, p: Pt) -> Pt {
        let (cx, cy) = Self::cell(p);
        let cells = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (cx + x, cy + y)));
        let near = cells.filter_map(|c| self.0.get(&c)).flatten().map(|q| {
            let (dx, dy) = (q.x - p.x, q.y - p.y);
            (dx * dx + dy * dy, *q)
        });
        near.min().filter(|(d, _)| *d <= 1_000_000).map_or(p, |(_, q)| q)
    }
}
