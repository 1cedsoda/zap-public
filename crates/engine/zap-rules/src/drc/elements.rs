//! The board taken apart into what the rules look at: copper (pads, tracks, areas, vias) with its net and
//! layers, holes, solder mask openings, silkscreen strokes and courtyards, all placed in board coordinates.

use std::cell::OnceCell;
use std::collections::BTreeSet;

use zap_base::num::{Nm, Point2};
use zap_geom::board::apart::Prepared;
use zap_geom::board::copper::CopperGeometry;
use zap_geom::board::joins::{Terminal, terminals};
use zap_geom::board::zones::{TOLERANCE, item_shape, via_layers, via_shape};
use zap_geom::board::{Board, Footprints, resolve};
use zap_geom::footprint::PadKind;
use zap_geom::layers::{Side, SideKind};
use zap_geom::poly::{Rect, Shape, StrokeStyle};
use zap_geom::sketch::Frame;
use zap_model::{Design, Path};

pub use zap_geom::board::measure::Owner;

#[derive(Clone, Debug)]
pub struct Copper {
    pub owner: Owner,
    pub net: Option<String>,
    /// The pin on a pad.
    pub pin: Option<Path>,
    /// The pad as copper joins it; none without a pin.
    pub terminal: Option<Terminal>,
    /// Stackup indices of the copper layers it is on.
    pub layers: Vec<usize>,
    pub shape: Shape,
    pub bbox: Rect,
    /// A track's width and centre line.
    pub track: Option<(Nm, Vec<Point2>)>,
    /// `shape` ready for many tests, once one asks: a pour has thousands of edges and many neighbours.
    edges: OnceCell<Prepared>,
}

impl Copper {
    pub fn edges(&self) -> &Prepared {
        self.edges.get_or_init(|| Prepared::new(&self.shape))
    }
}

#[derive(Clone, Debug)]
pub struct Hole {
    pub owner: Owner,
    pub net: Option<String>,
    pub plated: bool,
    pub shape: Shape,
    pub bbox: Rect,
    /// The narrower side of the hole.
    pub size: Nm,
    pub center: Point2,
}

/// A plated pad's copper and hole sizes, for the annular ring.
#[derive(Debug)]
pub struct Ring {
    pub owner: Owner,
    pub center: Point2,
    pub ring: Nm,
}

/// An opening in the solder mask on one side.
#[derive(Debug)]
pub struct Opening {
    pub owner: Owner,
    pub net: Option<String>,
    pub bottom: bool,
    pub shape: Shape,
    pub bbox: Rect,
}

#[derive(Debug)]
pub struct Silk {
    /// A part or a marking.
    pub owner: Owner,
    pub bottom: bool,
    /// Of the line; `None` for a filled area.
    pub width: Option<Nm>,
    pub shape: Shape,
    pub bbox: Rect,
}

#[derive(Debug)]
pub struct Courtyard {
    /// A part or a marking.
    pub owner: Owner,
    pub bottom: bool,
    pub shape: Shape,
    pub bbox: Rect,
}

#[derive(Debug, Default)]
pub struct Elements {
    pub copper: Vec<Copper>,
    pub holes: Vec<Hole>,
    pub rings: Vec<Ring>,
    pub openings: Vec<Opening>,
    pub silk: Vec<Silk>,
    pub courtyards: Vec<Courtyard>,
    /// The pins whose pads their parts join inside.
    pub joined: BTreeSet<Path>,
    /// Where the board ends, once a rule asks; `None` for an outline without an area.
    pub(super) edge: OnceCell<Option<super::edge::Edge>>,
}

pub(super) fn place(frame: &Frame, points: &[Point2]) -> Option<Shape> {
    let placed = points
        .iter()
        .map(|p| frame.apply_point(*p))
        .collect::<Option<Vec<_>>>()?;
    Shape::polygon(&placed).ok().filter(|s| !s.is_empty())
}

fn with_box(shape: Shape) -> Option<(Shape, Rect)> {
    let bbox = shape.bbox()?;
    Some((shape, bbox))
}

/// The drawings that the layout states on the board itself.
fn markings(board: &Board, out: &mut Elements) {
    for m in &board.markings {
        let Some((shape, bbox)) = with_box(m.shape.clone()) else {
            continue;
        };
        let (owner, bottom) = (Owner::Marking { index: m.index }, m.side == Side::Bottom);
        match m.kind {
            SideKind::Silk => out.silk.push(Silk {
                owner,
                bottom,
                width: None,
                shape,
                bbox,
            }),
            SideKind::Courtyard => out.courtyards.push(Courtyard {
                owner,
                bottom,
                shape,
                bbox,
            }),
            SideKind::Mask => out.openings.push(Opening {
                owner,
                net: None,
                bottom,
                shape,
                bbox,
            }),
            _ => {}
        }
    }
}
/// Everything of `board` the rules check, in a deterministic order (parts by path, pads in footprint
/// order, then copper and vias in board order).
pub fn collect(design: &Design, board: &Board, footprints: &Footprints) -> Elements {
    let mut out = Elements::default();
    let copper = board.stackup.copper();

    let netlist = design.netlist();
    for path in design.instances().keys() {
        if !design.is_on_board(path) {
            continue;
        }
        let Some(world) = board.placements.world(path) else {
            continue;
        };
        let part = resolve(design, path, footprints);
        let frame = world.frame;
        let is_bottom = world.side.is_bottom();
        out.joined.extend(part.joined.iter().cloned());
        let pads = part.footprint.pads.iter().zip(&part.pins);
        for ((pad, pin), terminal) in pads.zip(terminals(&part)) {
            let Some(center) = frame.apply_point(pad.center) else {
                continue;
            };
            let owner = Owner::Pad {
                part: path.clone(),
                number: pad.number.clone(),
            };
            let net = match pad.kind {
                PadKind::Hole(_) => None,
                _ => pin
                    .as_ref()
                    .and_then(|p| netlist.net_of(p))
                    .map(|n| n.name.clone()),
            };
            let layers = match pad.kind {
                PadKind::Hole(_) => Vec::new(),
                kind => board.pad_layers(kind, world.side, center),
            };
            if !layers.is_empty()
                && let Some((shape, bbox)) = place(&frame, &pad.land_within(TOLERANCE)).and_then(with_box)
            {
                out.copper.push(Copper {
                    owner: owner.clone(),
                    net: net.clone(),
                    pin: pin.clone(),
                    terminal,
                    layers,
                    shape,
                    bbox,
                    track: None,
                    edges: OnceCell::new(),
                });
            }
            if let Some(drill) = pad.drill() {
                if let Some((shape, bbox)) = place(&frame, &pad.drill_within(TOLERANCE)).and_then(with_box) {
                    out.holes.push(Hole {
                        owner: owner.clone(),
                        net: net.clone(),
                        plated: matches!(pad.kind, PadKind::Plated(_)),
                        shape,
                        bbox,
                        size: drill.size.0.min(drill.size.1),
                        center,
                    });
                }
                if matches!(pad.kind, PadKind::Plated(_)) {
                    let ring =
                        Nm(((pad.size.0.0 - drill.size.0.0) / 2).min((pad.size.1.0 - drill.size.1.0) / 2));
                    out.rings.push(Ring {
                        owner: owner.clone(),
                        center,
                        ring,
                    });
                }
            }
            let sides: &[bool] = match pad.kind {
                PadKind::Smd => {
                    if is_bottom {
                        &[true]
                    } else {
                        &[false]
                    }
                }
                PadKind::SmdFar => {
                    if is_bottom {
                        &[false]
                    } else {
                        &[true]
                    }
                }
                _ => &[false, true],
            };
            if let Some((shape, bbox)) = place(&frame, &pad.outline(pad.mask)).and_then(with_box) {
                for &side in sides {
                    out.openings.push(Opening {
                        owner: owner.clone(),
                        net: net.clone(),
                        bottom: side,
                        shape: shape.clone(),
                        bbox,
                    });
                }
            }
        }
        for line in board
            .printed(path, &frame, &part.footprint.silk)
            .unwrap_or_default()
        {
            let points = line.points;
            let style = StrokeStyle::track(line.width);
            let stroked = if line.closed {
                zap_geom::poly::stroke_closed(&points, style, TOLERANCE)
            } else {
                zap_geom::poly::stroke(&points, style, TOLERANCE)
            };
            if let Some((shape, bbox)) = stroked.ok().and_then(with_box) {
                out.silk.push(Silk {
                    owner: Owner::Part { part: path.clone() },
                    bottom: is_bottom,
                    width: Some(line.width),
                    shape,
                    bbox,
                });
            }
        }
        let areas = part.footprint.areas.iter();
        for area in areas.flat_map(|a| board.filled(path, &frame, a).unwrap_or_default()) {
            let Some((shape, bbox)) = area.shape().and_then(with_box) else {
                continue;
            };
            let bottom = area.rel.on(world.side).is_bottom();
            let owner = Owner::Part { part: path.clone() };
            match area.kind {
                SideKind::Silk => out.silk.push(Silk {
                    owner,
                    bottom,
                    width: None,
                    shape,
                    bbox,
                }),
                SideKind::Mask => out.openings.push(Opening {
                    owner,
                    net: None,
                    bottom,
                    shape,
                    bbox,
                }),
                _ => {}
            }
        }
        if part.footprint.courtyard.len() >= 3
            && let Some((shape, bbox)) = place(&frame, &part.footprint.courtyard).and_then(with_box)
        {
            out.courtyards.push(Courtyard {
                owner: Owner::Part { part: path.clone() },
                bottom: is_bottom,
                shape,
                bbox,
            });
        }
    }
    for legend in &board.legends {
        for stroke in &legend.strokes {
            let stroked = zap_geom::poly::stroke(stroke, StrokeStyle::track(legend.width), TOLERANCE);
            if let Some((shape, bbox)) = stroked.ok().and_then(with_box) {
                out.silk.push(Silk {
                    owner: Owner::Part {
                        part: legend.part.clone(),
                    },
                    bottom: legend.side == zap_geom::layers::Side::Bottom,
                    width: Some(legend.width),
                    shape,
                    bbox,
                });
            }
        }
    }
    markings(board, &mut out);
    laid(board, &copper, &mut out);
    out
}

/// The tracks, areas and vias of `board`, whose copper layers are `copper`.
pub(super) fn laid(board: &Board, copper: &[usize], out: &mut Elements) {
    for (index, item) in board.copper.iter().enumerate() {
        let track = match &item.geometry {
            CopperGeometry::Track { points, width } => Some((*width, points.clone())),
            CopperGeometry::Area(_) => None,
        };
        if let Some((shape, bbox)) = item_shape(item).and_then(with_box) {
            out.copper.push(Copper {
                owner: Owner::Copper {
                    index,
                    track: track.is_some(),
                },
                net: item.net.clone(),
                pin: None,
                terminal: None,
                layers: vec![item.layer],
                shape,
                bbox,
                track,
                edges: OnceCell::new(),
            });
        }
    }
    for (index, via) in board.vias.iter().enumerate() {
        let owner = Owner::Via { index };
        if let Some((shape, bbox)) = via_shape(via).and_then(with_box) {
            out.copper.push(Copper {
                owner: owner.clone(),
                net: via.net.clone(),
                pin: None,
                terminal: None,
                layers: via_layers(via, copper),
                shape,
                bbox,
                track: None,
                edges: OnceCell::new(),
            });
        }
        if let Some((shape, bbox)) = Shape::circle(via.at, Nm(via.drill.0 / 2), TOLERANCE)
            .ok()
            .and_then(with_box)
        {
            out.holes.push(Hole {
                owner,
                net: via.net.clone(),
                plated: true,
                shape,
                bbox,
                size: via.drill,
                center: via.at,
            });
        }
    }
}
