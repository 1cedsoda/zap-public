//! Footprints: the pads and drawings of every part, seen from the part, as KiCad footprints in a data file say them.
//!
//! Altium keeps every figure of a part where it lies on the board, rounded to its grid, so two parts of one footprint
//! differ by some nanometers. The pads of the first count for all of them, and what ends on a pad moves with it.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm};

use crate::altium::pcb::{BOTTOM, Board, Figure, MULTI, Pad, Shape, TOP};
use crate::altium::record::Units;
use crate::altium::sch::At;
use crate::kicad::Loss;
use crate::kicad::geom;
use crate::kicad::pcb::{PadType, PcbFootprint, PcbPad, rotate};
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::Sexpr;
use crate::kicad::units::{kicad_deg, kicad_mm};

const HALF_TURN: i64 = 180_000_000;
/// How far two placements of one point are apart by rounding alone.
const GRAIN: i64 = 15;
/// How far the copper of an octagon's corners is cut, of its shorter side: no source says, this is a regular one's.
const OCTAGON: (i64, i64) = (2_929, 10_000);

/// A place on the board, as KiCad counts: +y down.
pub(super) fn pt(at: At) -> Pt {
    Pt {
        x: Units(at.x).nm().0,
        y: -Units(at.y).nm().0,
    }
}

fn nm(units: i64) -> i64 {
    Units(units).nm().0
}

/// A pad as the footprint has it: on the top, not turned.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LandPad {
    name: String,
    at: Pt,
    angle: Angle,
    kind: PadType,
    figure: Figure,
    size: (i64, i64),
    drill: Option<(i64, i64)>,
    /// On the side away from the part.
    far: bool,
    mask: Option<i64>,
    paste: Option<i64>,
}

impl LandPad {
    fn like(&self, other: &LandPad) -> bool {
        let near = |a: i64, b: i64| (a - b).abs() <= GRAIN;
        near(self.at.x, other.at.x)
            && near(self.at.y, other.at.y)
            && LandPad {
                at: other.at,
                ..self.clone()
            } == *other
    }
}

/// What is drawn of a part on its own side.
#[derive(Clone, Debug, Default)]
pub(super) struct Drawings {
    pub silk: Vec<Drawn>,
    /// The assembly drawing.
    pub fab: Vec<Drawn>,
}

/// A stroke or area of a drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    Line { points: Vec<Pt>, width: i64 },
    Area { points: Vec<Pt> },
}

impl Drawn {
    fn points_mut(&mut self) -> &mut Vec<Pt> {
        match self {
            Drawn::Line { points, .. } | Drawn::Area { points } => points,
        }
    }
}

#[derive(Clone, Debug)]
struct Land {
    pattern: String,
    name: String,
    pads: Vec<LandPad>,
    drawn: Drawings,
}

/// A part on the board, or a pad without one.
pub(super) struct Placed<'b> {
    pub reference: String,
    pub value: String,
    pub pattern: String,
    pub at: At,
    pub bottom: bool,
    pub angle: Angle,
    pub pads: Vec<&'b Pad>,
    pub drawn: Drawings,
}

/// On the top, the inner layers or the bottom a pad is larger than elsewhere.
pub(super) struct Larger {
    /// The place in [`Pad::figures`].
    pub side: usize,
    pub net: Option<String>,
    pub outline: Vec<Pt>,
    /// How far the solder mask opens around it.
    pub mask: Option<i64>,
}

#[derive(Default)]
pub(super) struct Lands {
    lands: Vec<Land>,
    /// Where a point that pads stand on is now.
    pub moved: BTreeMap<Pt, Pt>,
    /// Copper of pads whose figure differs by layer, beyond the smallest of them.
    pub more: Vec<Larger>,
    pub losses: Vec<Loss>,
}

/// A file name: what others cannot have in theirs is an underscore.
pub(super) fn file_name(text: &str) -> String {
    let keep = |c: char| {
        if c.is_ascii_alphanumeric() || "-_.+".contains(c) {
            c
        } else {
            '_'
        }
    };
    let name: String = text.chars().map(keep).collect();
    if name.is_empty() {
        "footprint".to_owned()
    } else {
        name
    }
}

impl Placed<'_> {
    /// A point of the board in the frame of the footprint.
    pub fn inside(&self, at: Pt) -> Pt {
        let origin = pt(self.at);
        let (x, y) = rotate((at.x - origin.x, at.y - origin.y), Angle(-self.angle.0));
        Pt {
            x,
            y: if self.bottom { -y } else { y },
        }
    }

    /// A turn on the board as one of the footprint.
    fn turn_inside(&self, angle: Angle) -> Angle {
        let turn = if self.bottom {
            self.angle.0 - angle.0
        } else {
            angle.0 - self.angle.0
        };
        Angle(turn).normalized()
    }
}

impl Lands {
    fn lose(&mut self, kind: &'static str, message: String) {
        let loss = Loss::new(kind, message);
        if !self.losses.contains(&loss) {
            self.losses.push(loss);
        }
    }

    fn pad(&mut self, placed: &Placed<'_>, pad: &Pad, net: Option<&str>) -> Option<LandPad> {
        let what = || format!("footprint `{}`: pad {}", placed.pattern, pad.name);
        let through = pad.common.layer == MULTI && pad.hole > 0;
        if !matches!(pad.common.layer, TOP | BOTTOM | MULTI) {
            // One on a mechanical layer is a drawing.
            if pad.common.layer < BOTTOM {
                self.lose(
                    "footprint.inner_pad",
                    format!("{} is on an inner layer; it is not imported", what()),
                );
            }
            return None;
        }
        if pad.common.layer == MULTI && !through {
            self.lose(
                "footprint.pad_shape",
                format!("{} is on every layer without a hole; it is on one", what()),
            );
        }

        if pad.square && through {
            self.lose(
                "footprint.hole",
                format!("{} has a square hole; it is round", what()),
            );
        }
        let far = !through && (pad.common.layer == BOTTOM) != placed.bottom && pad.common.layer != MULTI;
        let side = match pad.common.layer {
            BOTTOM => 2,
            // The figure it has everywhere; where there is more, that is copper of the board.
            MULTI => (0..3)
                .filter(|n| pad.figures[*n].size.0 > 0 && pad.figures[*n].size.1 > 0)
                .min_by_key(|n| i128::from(pad.figures[*n].size.0) * i128::from(pad.figures[*n].size.1))
                .unwrap_or(0),
            _ => 0,
        };
        let figure = pad.figures[side];
        let hole = nm(pad.hole);
        let drill = through.then(|| match pad.slot {
            Some((length, turn)) if length > pad.hole => {
                if turn.quarter_turns().is_none() {
                    self.lose(
                        "footprint.hole",
                        format!("{} has a slot at an angle to it; it lies along it", what()),
                    );
                }
                let upright = (turn.0.rem_euclid(HALF_TURN) - HALF_TURN / 2).abs() < HALF_TURN / 4;
                if upright {
                    (hole, nm(length))
                } else {
                    (nm(length), hole)
                }
            }
            _ => (hole, hole),
        });
        let mut size = (nm(figure.size.0), nm(figure.size.1));
        if let Some((w, h)) = drill {
            size = (size.0.max(w), size.1.max(h));
        }
        if size.0 <= 0 || size.1 <= 0 {
            return None;
        }
        let kind = match (through, pad.plated) {
            (true, true) => PadType::ThruHole,
            (true, false) => PadType::NpThruHole,
            _ => PadType::Smd,
        };
        let shorter = pad.figures[side].size.0.min(pad.figures[side].size.1);
        let tented = if pad.common.layer == BOTTOM {
            pad.common.tented.1
        } else {
            pad.common.tented.0
        };
        let opens = |by: i64| (2 * by + shorter > 0).then(|| nm(by));
        for (n, larger) in pad.figures.iter().enumerate().filter(|_| pad.layered) {
            if *larger == figure || larger.size.0 <= 0 || larger.size.1 <= 0 {
                continue;
            }
            let center = pt(pad.at);
            let outline = outline_of(larger, (nm(larger.size.0), nm(larger.size.1)))
                .into_iter()
                .map(|p| {
                    let (x, y) = rotate((p.x, p.y), pad.angle);
                    Pt {
                        x: center.x + x,
                        y: center.y + y,
                    }
                });
            let covered = [pad.common.tented.0, true, pad.common.tented.1][n];
            self.more.push(Larger {
                side: n,
                net: net.map(str::to_owned),
                outline: outline.collect(),
                mask: (!covered).then(|| nm(pad.mask)),
            });
        }
        // A pad alone is a part here, and its net is on a pin.
        let alone = pad.common.component.is_none() && pad.name.trim().is_empty();
        Some(LandPad {
            name: if alone {
                "1".to_owned()
            } else {
                pad.name.trim().to_owned()
            },
            at: placed.inside(pt(pad.at)),
            angle: placed.turn_inside(pad.angle),
            kind,
            figure,
            size,
            drill,
            far,
            mask: opens(pad.mask).filter(|_| !tented),
            paste: opens(pad.paste).filter(|_| !through),
        })
    }

    /// The footprint of a part on the board, `nets` of its pads by their place in `placed.pads`.
    pub fn place(&mut self, placed: &Placed<'_>, nets: &[Option<String>]) -> PcbFootprint {
        let mut pads = Vec::new();
        let mut of = Vec::new();
        for (pad, net) in placed.pads.iter().zip(nets) {
            if let Some(land) = self.pad(placed, pad, net.as_deref()) {
                pads.push(land);
                of.push((pt(pad.at), net.clone()));
            }
        }
        let found = self.lands.iter().position(|l| {
            l.pattern == placed.pattern
                && l.pads.len() == pads.len()
                && l.pads.iter().zip(&pads).all(|(a, b)| b.like(a))
        });
        let found = found.unwrap_or_else(|| {
            let base = file_name(&placed.pattern);
            let taken = |name: &str| self.lands.iter().any(|l| l.name.eq_ignore_ascii_case(name));
            let mut name = base.clone();
            let mut n = 2;
            while taken(&name) {
                name = format!("{base}__{n}");
                n += 1;
            }
            let mut drawn = placed.drawn.clone();
            let all = drawn.silk.iter_mut().chain(&mut drawn.fab);
            for p in all.flat_map(Drawn::points_mut) {
                *p = placed.inside(*p);
            }
            self.lands.push(Land {
                pattern: placed.pattern.clone(),
                name,
                pads,
                drawn,
            });
            self.lands.len() - 1
        });
        let land = &self.lands[found];
        let mut out = PcbFootprint {
            lib_id: format!("altium:{}", land.name),
            reference: placed.reference.clone(),
            value: placed.value.clone(),
            at: pt(placed.at),
            angle: placed.angle.normalized(),
            bottom: placed.bottom,
            pads: Vec::new(),
            sexpr: Sexpr::List(Vec::new()),
            path: String::new(),
        };
        let mut items = vec![Sexpr::atom("footprint"), Sexpr::string(land.name.clone())];
        for (pad, (was, net)) in land.pads.iter().zip(of) {
            let placed_pad = on_board(pad, &out, net);
            let now = out.pad_center(&placed_pad);
            if now != was {
                self.moved.insert(was, now);
            }
            items.push(pad_node(pad, &placed_pad, placed.bottom));
            out.pads.push(placed_pad);
        }
        let (silk, fab) = match placed.bottom {
            true => ("B.SilkS", "B.Fab"),
            false => ("F.SilkS", "F.Fab"),
        };
        for (drawn, layer) in [(&land.drawn.silk, silk), (&land.drawn.fab, fab)] {
            items.extend(drawn.iter().map(|d| drawn_node(d, layer, placed.bottom)));
        }
        // Altium has no courtyard: it compares the parts themselves. Without this one there would be a margin.
        if let Some(points) = court(&land.pads) {
            let layer = if placed.bottom { "B.CrtYd" } else { "F.CrtYd" };
            items.push(drawn_node(&Drawn::Area { points }, layer, placed.bottom));
        }
        out.sexpr = Sexpr::List(items);
        out
    }
}

/// The box around the pads of a footprint.
fn court(pads: &[LandPad]) -> Option<Vec<Pt>> {
    let corners = pads.iter().flat_map(|pad| {
        let outline = outline_of(&pad.figure, pad.size).into_iter();
        outline.map(|p| {
            let (x, y) = rotate((p.x, p.y), pad.angle);
            Pt {
                x: pad.at.x + x,
                y: pad.at.y + y,
            }
        })
    });
    let (a, b) = super::bounds(&corners.collect::<Vec<_>>())?;
    Some(vec![a, Pt { x: b.x, y: a.y }, b, Pt { x: a.x, y: b.y }])
}

/// The pad as KiCad's board file has it.
fn on_board(pad: &LandPad, part: &PcbFootprint, net: Option<String>) -> PcbPad {
    let flip = |p: Pt| Pt {
        x: p.x,
        y: if part.bottom { -p.y } else { p.y },
    };
    let angle = if part.bottom {
        Angle(part.angle.0 + HALF_TURN - pad.angle.0)
    } else {
        Angle(part.angle.0 + pad.angle.0)
    };
    let (front, back) = if part.bottom != pad.far {
        ("B", "F")
    } else {
        ("F", "B")
    };
    let mut layers = Vec::new();
    if pad.kind == PadType::Smd {
        layers.push(format!("{front}.Cu"));
        if pad.paste.is_some() {
            layers.push(format!("{front}.Paste"));
        }
    } else {
        layers.push("*.Cu".to_owned());
    }
    if pad.mask.is_some() {
        layers.push(format!("{front}.Mask"));
        if pad.kind != PadType::Smd {
            layers.push(format!("{back}.Mask"));
        }
    }
    PcbPad {
        number: pad.name.clone(),
        kind: pad.kind,
        shape: shape_word(pad).to_owned(),
        at: flip(pad.at),
        angle: angle.normalized(),
        net,
        layers,
        size: (Nm(pad.size.0), Nm(pad.size.1)),
    }
}

fn shape_word(pad: &LandPad) -> &'static str {
    if pad.figure.offset != At::default() {
        return "custom";
    }
    match pad.figure.shape {
        Shape::Round if pad.size.0 == pad.size.1 => "circle",
        Shape::Round => "oval",
        Shape::Rect => "rect",
        Shape::Rounded(0) => "rect",
        Shape::Rounded(_) => "roundrect",
        Shape::Octagon => "custom",
    }
}

fn mm(v: i64) -> Sexpr {
    Sexpr::atom(kicad_mm(Nm(v)))
}

pub(super) fn point(head: &str, p: Pt) -> Sexpr {
    Sexpr::list(head, vec![mm(p.x), mm(p.y)])
}

fn pad_node(land: &LandPad, pad: &PcbPad, bottom: bool) -> Sexpr {
    let kind = match pad.kind {
        PadType::ThruHole => "thru_hole",
        PadType::NpThruHole => "np_thru_hole",
        PadType::Smd | PadType::Connect => "smd",
    };
    let mut at = vec![mm(pad.at.x), mm(pad.at.y)];
    if pad.angle != Angle::ZERO {
        at.push(Sexpr::atom(kicad_deg(pad.angle)));
    }
    // The size of a pad of its own shape is that of a circle at its hole, which its copper is joined with.
    let size = match pad.shape.as_str() {
        "custom" => [1_000; 2],
        _ => [pad.size.0.0, pad.size.1.0],
    };
    let mut rest = vec![
        Sexpr::string(pad.number.clone()),
        Sexpr::atom(kind),
        Sexpr::atom(pad.shape.clone()),
        Sexpr::list("at", at),
        Sexpr::list("size", size.map(mm).into()),
    ];
    match land.drill {
        Some((w, h)) if w == h => rest.push(Sexpr::list("drill", vec![mm(w)])),
        Some((w, h)) => rest.push(Sexpr::list("drill", vec![Sexpr::atom("oval"), mm(w), mm(h)])),
        None => {}
    }
    rest.push(Sexpr::list(
        "layers",
        pad.layers.iter().map(Sexpr::string).collect(),
    ));
    if let (Shape::Rounded(percent), "roundrect") = (land.figure.shape, pad.shape.as_str()) {
        // Of half the shorter side here, of the whole one in KiCad.
        let ratio = i64::from(percent) * 5_000;
        rest.push(Sexpr::list("roundrect_rratio", vec![mm(ratio)]));
    }
    if let Some(mask) = land.mask {
        rest.push(Sexpr::list("solder_mask_margin", vec![mm(mask)]));
    }
    if let Some(paste) = land.paste {
        rest.push(Sexpr::list("solder_paste_margin", vec![mm(paste)]));
    }
    if pad.shape == "custom" {
        let flip = |p: Pt| Pt {
            x: p.x,
            y: if bottom { -p.y } else { p.y },
        };
        let points = outline_of(&land.figure, land.size).into_iter();
        let points = points.map(|p| point("xy", flip(p))).collect();
        let poly = Sexpr::list("gr_poly", vec![Sexpr::list("pts", points)]);
        rest.push(Sexpr::list("primitives", vec![poly]));
    }
    Sexpr::list("pad", rest)
}

/// The outline of a pad on the board, by its figure on the top (0), inside (1) or on the bottom (2).
pub(super) fn on_layer(pad: &Pad, side: usize) -> Vec<Pt> {
    let Some(figure) = pad.figures.get(side) else {
        return Vec::new();
    };
    let at = pt(pad.at);
    let outline = outline_of(figure, (nm(figure.size.0), nm(figure.size.1))).into_iter();
    outline
        .map(|p| {
            let (x, y) = rotate((p.x, p.y), pad.angle);
            Pt {
                x: at.x + x,
                y: at.y + y,
            }
        })
        .collect()
}

/// The outline of a pad around its hole, not turned.
pub(super) fn outline_of(figure: &Figure, size: (i64, i64)) -> Vec<Pt> {
    let (hx, hy) = (size.0 / 2, size.1 / 2);
    let shorter = hx.min(hy);
    let (cut, round) = match figure.shape {
        Shape::Rect => (0, false),
        Shape::Octagon => (2 * shorter * OCTAGON.0 / OCTAGON.1, false),
        Shape::Round => (shorter, true),
        Shape::Rounded(percent) => (shorter * i64::from(percent) / 100, true),
    };
    let offset = pt(figure.offset);
    let mut out: Vec<Pt> = Vec::new();
    for (sx, sy) in [(1, 1), (-1, 1), (-1, -1), (1, -1)] {
        let along_x = Pt {
            x: sx * (hx - cut),
            y: sy * hy,
        };
        let along_y = Pt {
            x: sx * hx,
            y: sy * (hy - cut),
        };
        // Around the figure one way: every second corner is met from its other side.
        let (from, to) = if sx == sy {
            (along_y, along_x)
        } else {
            (along_x, along_y)
        };
        out.push(from);
        if round && cut > 0 {
            let reach = zap_base::num::round::round_f64_to_i64(cut as f64 * core::f64::consts::FRAC_1_SQRT_2);
            let reach = reach.unwrap_or(cut);
            let middle = Pt {
                x: sx * (hx - cut + reach),
                y: sy * (hy - cut + reach),
            };
            out.extend(geom::arc(from, middle, to, 1_000));
        } else {
            out.push(to);
        }
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out.into_iter()
        .map(|p| Pt {
            x: p.x + offset.x,
            y: p.y + offset.y,
        })
        .collect()
}

pub(super) fn drawn_node(drawn: &Drawn, layer: &str, bottom: bool) -> Sexpr {
    let flip = |p: &Pt| Pt {
        x: p.x,
        y: if bottom { -p.y } else { p.y },
    };
    let layer = Sexpr::list("layer", vec![Sexpr::string(layer)]);
    let stroke = |width: i64| Sexpr::list("stroke", vec![Sexpr::list("width", vec![mm(width)])]);
    match drawn {
        Drawn::Line { points, width } if points.len() == 2 => Sexpr::list(
            "fp_line",
            vec![
                point("start", flip(&points[0])),
                point("end", flip(&points[1])),
                stroke(*width),
                layer,
            ],
        ),
        Drawn::Line { points, width } => {
            // An arc by three of its points.
            let [first, middle, last] = [0, points.len() / 2, points.len().saturating_sub(1)]
                .map(|i| points.get(i).map(flip).unwrap_or(Pt { x: 0, y: 0 }));
            Sexpr::list(
                "fp_arc",
                vec![
                    point("start", first),
                    point("mid", middle),
                    point("end", last),
                    stroke(*width),
                    layer,
                ],
            )
        }
        Drawn::Area { points } => Sexpr::list(
            "fp_poly",
            vec![
                Sexpr::list("pts", points.iter().map(|p| point("xy", flip(p))).collect()),
                stroke(0),
                layer,
            ],
        ),
    }
}

/// The parts of a board and its pads without one, in the order of the file.
pub(super) fn placed<'b>(
    board: &'b Board,
    drawn: &mut BTreeMap<usize, Drawings>,
    losses: &mut Vec<Loss>,
) -> Vec<Placed<'b>> {
    let mut comments: BTreeMap<usize, &str> = BTreeMap::new();
    for text in board.texts.iter().filter(|t| t.is_comment) {
        if let Some(component) = text.common.component {
            comments.insert(component, &text.text);
        }
    }
    let mut out: Vec<Placed<'b>> = Vec::new();
    let mut taken: BTreeMap<String, usize> = BTreeMap::new();
    for (n, component) in board.components.iter().enumerate() {
        let mut reference = component.designator.trim().to_owned();
        let seen = taken.entry(reference.to_uppercase()).or_default();
        *seen += 1;
        if *seen > 1 && !reference.is_empty() {
            let own = format!("{reference}_{seen}");
            losses.push(Loss::new(
                "board.duplicate",
                format!("the board has `{reference}` more than once; this one is `{own}`"),
            ));
            reference = own;
        }
        out.push(Placed {
            reference,
            value: comments
                .get(&n)
                .filter(|c| !c.starts_with('.'))
                .copied()
                .unwrap_or("")
                .to_owned(),
            pattern: component.pattern.clone(),
            at: component.at,
            bottom: component.bottom,
            angle: component.angle,
            pads: Vec::new(),
            drawn: drawn.remove(&n).unwrap_or_default(),
        });
    }
    let parts = out.len();
    for pad in &board.pads {
        match pad.common.component.filter(|c| *c < parts) {
            Some(component) => out[component].pads.push(pad),
            None if matches!(pad.common.layer, TOP | BOTTOM | MULTI) => {
                let reference = (1..).map(|n| format!("PAD{n}")).find(|r| !taken.contains_key(r));
                let reference = reference.unwrap_or_default();
                taken.insert(reference.clone(), 1);
                let hole = Units(pad.hole).nm();
                let size = Units(pad.figures[0].size.0).nm();
                out.push(Placed {
                    reference,
                    value: String::new(),
                    pattern: match (pad.hole > 0, pad.plated) {
                        (true, false) => format!("Hole_{}mm", kicad_mm(hole)),
                        _ => format!("Pad_{}mm", kicad_mm(size)),
                    },
                    at: pad.at,
                    bottom: pad.common.layer == BOTTOM,
                    angle: pad.angle,
                    pads: vec![pad],
                    drawn: Drawings::default(),
                });
            }
            None => {}
        }
    }
    out
}
