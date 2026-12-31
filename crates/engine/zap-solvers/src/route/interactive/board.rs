//! A laid-out board as [`Parts`].

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::CopperGeometry;
use zap_geom::board::{Board, Footprints, resolve, zones};
use zap_geom::footprint::PadKind;
use zap_model::{BoardLayout, Design};

use super::{Hole, Kind, Line, Net, Parts, Solid, SolidShape, Vertex, Via, ViaSpec};
use crate::board::RouteRules;
use crate::board::tracks::simple_pieces;
use crate::board::vias::ViaMenu;

/// The numbers the router knows the nets by: an index into `names`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardNets {
    pub names: Vec<String>,
}

impl BoardNets {
    pub fn number(&self, name: &str) -> Net {
        self.names
            .binary_search_by(|n| n.as_str().cmp(name))
            .ok()
            .and_then(|i| u32::try_from(i).ok())
    }
}

/// The vias a line on `layer` may end with at a point: those the stackup allows there and the fab makes, the ones that
/// join the fewest layers first. All have the key `key`.
pub fn via_offers(board: &Board, menu: &ViaMenu, at: Point2, layer: usize, key: u64) -> Vec<ViaSpec> {
    let position = |l: usize| board.stackup.copper_position(l);
    let offers = menu.at(at).filter_map(|(_, via)| {
        let (from, to) = (position(via.from)?, position(via.to)?);
        (from..=to).contains(&layer).then_some(ViaSpec {
            key,
            diameter: via.diameter,
            drill: via.drill,
            from,
            to,
        })
    });
    offers.collect()
}
/// The key of an area that the regions of the board close, not a keepout of the layout.
pub const NO_KEEPOUT: u64 = u64::MAX;
/// The copper of `board` for the router. Layers are positions among the stackup's copper layers. The key of
/// a line is the index of its item in [`Board::copper`], the key of a via its index in [`Board::vias`], the
/// key of a pad its number in the order of parts by path and pads by footprint. `poured` tells which areas
/// of [`Board::copper`] are poured zones: they are left out, being poured again around what is routed. The areas of
/// `layout` that take no copper or no vias come with their index in [`BoardLayout::keepouts`] as the key.
/// `rules` say what the fab makes: no via comes where it drills no hole, nor across the border of two regions with
/// different vias.
pub fn from_board(
    design: &Design,
    board: &Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    rules: &RouteRules,
    poured: impl Fn(usize) -> bool,
) -> (Parts, BoardNets) {
    let copper = board.stackup.copper();
    let position: BTreeMap<usize, usize> = copper.iter().enumerate().map(|(i, l)| (*l, i)).collect();
    let netlist = design.netlist();
    let mut names: Vec<String> = board
        .copper
        .iter()
        .filter_map(|c| c.net.clone())
        .chain(board.vias.iter().filter_map(|v| v.net.clone()))
        .collect();
    let mut parts = Parts {
        layers: copper.len(),
        ..Parts::default()
    };
    let everywhere: Vec<usize> = (0..copper.len()).collect();
    let mut pads: Vec<(Solid, Option<String>)> = Vec::new();
    for path in design.instances().keys() {
        if !design.is_on_board(path) {
            continue;
        }
        let Some(world) = board.placements.world(path) else {
            continue;
        };
        let part = resolve(design, path, footprints);
        let place = |points: Vec<Point2>| -> Option<Vec<Point2>> {
            points.iter().map(|p| world.frame.apply_point(*p)).collect()
        };

        for (pad, pin) in part.footprint.pads.iter().zip(&part.pins) {
            let key = pads.len() as u64;
            let Some(center) = world.frame.apply_point(pad.center) else {
                continue;
            };
            let layers = board.pad_layers(pad.kind, world.side, center);
            let layers = layers.iter().filter_map(|l| position.get(l).copied()).collect();
            let kind = match pad.kind {
                PadKind::Hole(_) => Kind::Hole,
                _ => Kind::Pad,
            };
            let Some(ring) = place(pad.land_within(zones::TOLERANCE)) else {
                continue;
            };
            let hole = pad.bore().and_then(|(from, to, width)| {
                let ends = place(vec![from, to])?;
                Some(Hole {
                    a: ends[0],
                    b: ends[1],
                    width,
                })
            });
            let net = match pad.kind {
                PadKind::Hole(_) => None,
                _ => pin
                    .as_ref()
                    .and_then(|p| netlist.net_of(p))
                    .map(|n| n.name.clone()),
            };
            names.extend(net.clone());
            pads.push((
                Solid {
                    key,
                    kind,
                    net: None,
                    layers,
                    shape: SolidShape::Polygon(ring),
                    hole,
                },
                net,
            ));
        }
    }
    names.sort_unstable();
    names.dedup();
    let nets = BoardNets { names };
    let number = |name: &Option<String>| name.as_deref().and_then(|n| nets.number(n));
    parts.solids.extend(pads.into_iter().map(|(mut solid, net)| {
        solid.net = number(&net);
        solid
    }));
    // What is generated gives way to whatever is drawn, so it is in nobody's way.
    for (index, item) in board
        .copper
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.by.is_generated())
    {
        let Some(&layer) = position.get(&item.layer) else {
            continue;
        };
        let (key, net) = (index as u64, number(&item.net));
        match &item.geometry {
            CopperGeometry::Track { points, width } => parts.lines.push(Line {
                key,
                net,
                layer,
                width: *width,
                path: points.iter().copied().map(Vertex::from).collect(),
                fixed: false,
            }),
            CopperGeometry::Area(_) if poured(index) => {}
            CopperGeometry::Area(shape) => {
                for polygon in shape.polygons() {
                    // Holes in constructed copper are closed: nothing is routed inside them.
                    parts.solids.push(Solid {
                        key,
                        kind: Kind::Area,
                        net,
                        layers: vec![layer],
                        shape: SolidShape::Polygon(polygon.outer().points().to_vec()),
                        hole: None,
                    });
                }
            }
        }
    }
    for (index, via) in board
        .vias
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.by.is_generated())
    {
        let (Some(&from), Some(&to)) = (position.get(&via.from), position.get(&via.to)) else {
            continue;
        };
        parts.vias.push(Via {
            key: index as u64,
            net: number(&via.net),
            at: via.at,
            diameter: via.diameter,
            drill: via.drill,
            from,
            to,
            fixed: false,
        });
    }
    for (index, keepout) in layout.keepouts.iter().enumerate() {
        let shape = zones::placed_shape(&keepout.shape, &keepout.instance, &board.placements);
        let mut layers: Vec<usize> = keepout
            .layers
            .iter()
            .flat_map(|l| board.layers_of(l, |region| region.overlaps(&shape)))
            .filter_map(|l| position.get(&l).copied())
            .collect();
        layers.sort_unstable();
        layers.dedup();
        if layers.is_empty() {
            continue;
        }
        let mut kinds = Vec::new();
        if keepout.copper {
            kinds.push((Kind::Keepout, layers));
        }
        if keepout.copper || keepout.vias {
            kinds.push((Kind::NoVias, everywhere.clone()));
        }
        for ring in simple_pieces(&shape) {
            parts.solids.extend(kinds.iter().map(|(kind, layers)| Solid {
                key: index as u64,
                kind: *kind,
                net: None,
                layers: layers.clone(),
                shape: SolidShape::Polygon(ring.clone()),
                hole: None,
            }));
        }
    }
    let mut close = |kind: Kind, layers: Vec<usize>, area: &zap_geom::poly::Shape| {
        parts
            .solids
            .extend(simple_pieces(area).into_iter().map(|ring| Solid {
                key: NO_KEEPOUT,
                kind,
                net: None,
                layers: layers.clone(),
                shape: SolidShape::Polygon(ring),
                hole: None,
            }));
    };
    for (i, layer) in copper.iter().enumerate() {
        for region in board.regions_without(*layer) {
            close(Kind::Keepout, vec![i], &region.area);
        }
    }
    // A shape beyond the kernel's range is off the board; the design rules report it.
    for area in board
        .regions
        .closed_to_holes(rules.process.fab())
        .unwrap_or_default()
    {
        close(Kind::NoVias, everywhere.clone(), &area);
    }
    let borders = ViaMenu::of(board, rules);
    parts.solids.extend(borders.borders().map(|(a, b)| Solid {
        key: NO_KEEPOUT,
        kind: Kind::NoVias,
        net: None,
        layers: everywhere.clone(),
        shape: SolidShape::Segment {
            a,
            b,
            width: Nm::ZERO,
        },
        hole: None,
    }));
    for ring in std::iter::once(&board.outline.outer).chain(&board.outline.holes) {
        for (i, a) in ring.iter().enumerate() {
            parts.solids.push(Solid {
                key: 0,
                kind: Kind::Edge,
                net: None,
                layers: everywhere.clone(),
                shape: SolidShape::Segment {
                    a: *a,
                    b: ring[(i + 1) % ring.len()],
                    width: Nm::ZERO,
                },
                hole: None,
            });
        }
    }
    (parts, nets)
}
