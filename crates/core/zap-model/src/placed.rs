//! Placement as written in source (`place(x, at: (12.5mm, 3mm), rot: 90deg)`, `docs/07-layout.typ`, "Three ways
//! to place"), as plain data. The front end produces it per instance path; the board view turns it into its
//! own placement type (this crate cannot know board sides or frames). The schematic counterpart
//! ([`SchLayout`]) holds what schematic files (`<stem>.sch.zap`) state: symbol placements, wires, labels.

use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};

use crate::{Path, PlaceAxis};

/// Where one instance sits in its parent's frame, as stated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Placed {
    /// The instance's origin in the parent frame.
    pub position: Point2,
    /// Counterclockwise, seen from the top.
    pub rotation: Angle,
    /// Mirrored about its own axis before it is turned over, turned and moved: `Y` left to right, `X` top to
    /// bottom. A symbol, or the layout of a module, which stays on its side of the board; parts have no mirror
    /// image and flip with `bottom` instead.
    pub mirror: Option<PlaceAxis>,
    /// On the bottom side of the board.
    pub bottom: bool,
    /// Tools must not move it.
    pub locked: bool,
    /// The statement that placed it.
    pub span: Span,
}

impl Placed {
    /// At `position`, unrotated, unmirrored, on the top, not locked.
    pub fn at(position: Point2, span: Span) -> Placed {
        Placed {
            position,
            rotation: Angle::ZERO,
            mirror: None,
            bottom: false,
            locked: false,
            span,
        }
    }
}

/// A wire as stated in a schematic file: from one pin to another through `via`, each leg orthogonal; between interface
/// ports, a bus.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SchWire {
    pub from: Path,
    pub to: Path,
    pub via: Vec<Point2>,
    /// The `wire` statement.
    pub span: Span,
}

/// How a net label is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LabelStyle {
    /// The net name only (`name`).
    Name,
    /// `in`.
    Input,
    /// `out`.
    Output,
    /// `bidir`.
    Bidirectional,
    /// `nc`.
    NoConnect,
    /// `ground`.
    Ground,
    /// `power`.
    Power,
}

impl LabelStyle {
    /// The style a schematic file names with `word` (`label x as in`).
    pub fn from_word(word: &str) -> Option<LabelStyle> {
        Some(match word {
            "name" => LabelStyle::Name,
            "in" => LabelStyle::Input,
            "out" => LabelStyle::Output,
            "bidir" => LabelStyle::Bidirectional,
            "nc" => LabelStyle::NoConnect,
            "ground" => LabelStyle::Ground,
            "power" => LabelStyle::Power,
            _ => return None,
        })
    }
}

/// `label target as style`: a net (drawn so at every pin of the net) or one pin (drawn so there only).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SchLabel {
    pub target: Path,
    pub style: LabelStyle,
    /// The `label` statement.
    pub span: Span,
}

/// `near(x, anchor)` in a schematic file: the symbol goes by the anchor (a pin, or an instance) once that is placed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SchNear {
    pub anchor: Path,
    /// A stated turn, a multiple of 90 degrees.
    pub rotation: Option<Angle>,
    /// Mirrored left to right before it is turned (`mirror`).
    pub mirror: bool,
    /// The `near` fact.
    pub span: Span,
}

/// The look of one symbol, as stated.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SchSymbolStyle {
    /// A CSS color.
    pub color: Option<String>,
    pub width: Option<Nm>,
}

/// What relates the origins of symbols on one canvas; the rest of the sheet is arranged around them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SchRule {
    /// On one line along an axis. `listed`: in the order of the list, along +x or down a column.
    Align {
        parts: Vec<Path>,
        along: PlaceAxis,
        listed: bool,
        pitch: Option<Nm>,
    },
    /// Ascending positions along the axis.
    Order { parts: Vec<Path>, along: PlaceAxis },
    /// Equal gaps along the axis.
    Distribute { parts: Vec<Path>, along: PlaceAxis },
    /// The offset from `a` to `b` along an axis.
    Offset {
        a: Path,
        b: Path,
        axis: PlaceAxis,
        min: Option<Nm>,
        max: Option<Nm>,
    },
    /// How far the origins are from each other.
    Dist {
        a: Path,
        b: Path,
        min: Option<Nm>,
        max: Option<Nm>,
    },
    /// The gap between the drawn symbols.
    Gap {
        a: Path,
        b: Path,
        min: Option<Nm>,
        max: Option<Nm>,
    },
    /// Mirror images of each other about the line that runs `along` an axis at `at` on the other one.
    Mirror {
        a: Path,
        b: Path,
        along: PlaceAxis,
        at: Nm,
    },
    /// On a square grid, row by row downwards ([`grid_cell`]).
    Grid { parts: Vec<Path>, pitch: Option<Nm> },
}

/// The column and the row of place `i` of `count` on a square grid.
pub fn grid_cell(i: usize, count: usize) -> (usize, usize) {
    let columns = (1..=count).find(|c| c * c >= count).unwrap_or(1);
    (i % columns, i / columns)
}

impl SchRule {
    pub fn parts(&self) -> Vec<&Path> {
        match self {
            SchRule::Align { parts, .. }
            | SchRule::Order { parts, .. }
            | SchRule::Distribute { parts, .. }
            | SchRule::Grid { parts, .. } => parts.iter().collect(),
            SchRule::Offset { a, b, .. }
            | SchRule::Dist { a, b, .. }
            | SchRule::Gap { a, b, .. }
            | SchRule::Mirror { a, b, .. } => vec![a, b],
        }
    }
    /// Whether the symbols that `at` has a position for can meet the rule, each coordinate within `slack`. Gaps depend on
    /// the size of the symbols and are not looked at.
    pub fn admits(&self, at: impl Fn(&Path) -> Option<Point2>, slack: Nm) -> bool {
        let on = |p: Point2, axis: PlaceAxis| match axis {
            PlaceAxis::X => p.x.0,
            PlaceAxis::Y => p.y.0,
        };
        let known = |parts: &[Path]| -> Vec<(usize, Point2)> {
            let places = parts.iter().enumerate();
            places.filter_map(|(i, p)| Some((i, at(p)?))).collect()
        };
        let same = |a: i64, b: i64| (a - b).abs() <= slack.0;
        let within = |v: i64, min: &Option<Nm>, max: &Option<Nm>| {
            min.is_none_or(|m| m.0 <= v + slack.0) && max.is_none_or(|m| v - slack.0 <= m.0)
        };
        match self {
            SchRule::Align {
                parts,
                along,
                listed,
                pitch,
            } => {
                let (across, sign) = match along {
                    PlaceAxis::X => (PlaceAxis::Y, 1),
                    PlaceAxis::Y => (PlaceAxis::X, -1),
                };
                known(parts).windows(2).all(|w| {
                    let ((i, a), (j, b)) = (w[0], w[1]);
                    let step = (on(b, *along) - on(a, *along)) * sign;
                    same(on(a, across), on(b, across))
                        && match pitch {
                            Some(pitch) => same(step, (j - i) as i64 * pitch.0),
                            None => !listed || step > 0,
                        }
                })
            }
            SchRule::Order { parts, along } => {
                let known = known(parts);
                known.windows(2).all(|w| on(w[0].1, *along) < on(w[1].1, *along))
            }
            SchRule::Distribute { .. } | SchRule::Gap { .. } => true,
            SchRule::Offset { a, b, axis, min, max } => {
                let (Some(a), Some(b)) = (at(a), at(b)) else {
                    return true;
                };
                within(on(b, *axis) - on(a, *axis), min, max)
            }
            SchRule::Dist { a, b, min, max } => {
                let (Some(a), Some(b)) = (at(a), at(b)) else {
                    return true;
                };
                let far = zap_base::num::math::hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
                let far = zap_base::num::round::round_f64_to_i64(far);
                far.is_some_and(|far| within(far, min, max))
            }
            SchRule::Mirror {
                a,
                b,
                along,
                at: line,
            } => {
                let (Some(a), Some(b)) = (at(a), at(b)) else {
                    return true;
                };
                let across = along.other();
                same(on(a, *along), on(b, *along)) && same(on(a, across) + on(b, across), 2 * line.0)
            }
            SchRule::Grid { parts, pitch } => {
                // In steps of the grid, y down.
                let known: Vec<_> = known(parts)
                    .into_iter()
                    .map(|(i, p)| (grid_cell(i, parts.len()), p))
                    .collect();
                let steps = |w: &[((usize, usize), Point2)]| {
                    let ((c, r), (d, s)) = (w[0].0, w[1].0);
                    let (p, q) = (w[0].1, w[1].1);
                    let cells = [d as i64 - c as i64, r as i64 - s as i64];
                    [(cells[0], q.x.0 - p.x.0), (cells[1], q.y.0 - p.y.0)]
                };
                let mut all = known.windows(2).flat_map(steps);
                let stated = pitch.map(|p| p.0);
                let found = || {
                    known
                        .windows(2)
                        .flat_map(steps)
                        .find(|(n, _)| *n != 0)
                        .map(|(n, by)| by / n)
                };
                let step = stated.or_else(found).unwrap_or(0);
                (known.len() < 2 || step > 0) && all.all(|(n, by)| same(by, n * step))
            }
        }
    }
}
/// Schematic presentation as stated: positions of symbols, routes of wires and label styles. Coordinates are
/// in the sheet of the instance that states them (the parent instance), y up. What is not stated is arranged
/// and routed automatically.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchLayout {
    /// Symbol placements by instance path (`bottom` and `locked` unused).
    pub placements: BTreeMap<Path, Placed>,

    /// Those of the placements that state a turn: `rot: 0deg` is one, no `rot` leaves it to the arrangement.
    pub turned: std::collections::BTreeSet<Path>,
    /// Wires in source order.
    pub wires: Vec<SchWire>,
    /// Labels in source order.
    pub labels: Vec<SchLabel>,
    /// Symbols placed by an anchor, by instance path.
    pub near: BTreeMap<Path, SchNear>,
    /// The modules drawn inline on the canvas around them.
    pub expanded: Vec<Path>,
    /// Colors of nets by name, as stated: a CSS color.
    pub colors: BTreeMap<Path, String>,
    /// Widths of the lines of nets by name, as stated.
    pub widths: BTreeMap<Path, Nm>,
    /// How single symbols are drawn, by instance path.
    pub symbol_styles: BTreeMap<Path, SchSymbolStyle>,
    /// Relations between symbols of one canvas, in source order, each where it is stated.
    pub relations: Vec<(SchRule, Span)>,
}
