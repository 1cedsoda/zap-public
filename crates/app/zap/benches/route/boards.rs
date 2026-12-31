//! The boards the interactive router is measured on: a generated one with 500 nets on six layers, and the
//! sensor node.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_base::world::{FileId, MANIFEST, MemoryWorld, Root, VPath, World as _};
use zap_build::{Build, BuildOptions};
use zap_geom::layers::FabProfile;
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{Manifest, ProjectWorld};
use zap_solvers::route::interactive::{
    Copper, Hole, Kind, Line, Parts, Rules, Solid, SolidShape, Vertex, Via, World, from_board,
};
use zap_solvers::route::{Edge, GridRouter, Obstacle, Problem, Request, Router, Shape, ViaChoice, ViaRule};

pub const NETS: usize = 500;
pub const LAYERS: usize = 6;

/// A pad a drag can start from.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub at: Point2,
    pub layer: usize,
    pub net: Option<u32>,
}

pub struct Bench {
    pub name: &'static str,
    pub world: World,
    pub rules: Distances,
    /// Width of a new line, via diameter and drill.
    pub width: Nm,
    pub via: (Nm, Nm),
    pub starts: Vec<Start>,
    pub summary: String,
}

/// The distances of a fab profile, as the rule engine would answer them.
#[derive(Clone, Copy, Debug)]
pub struct Distances {
    pub copper: Nm,
    pub edge: Nm,
    pub hole: Nm,
    pub via_hole: Nm,
}

impl Rules for Distances {
    fn clearance(&self, a: &Copper, b: &Copper, _layer: usize) -> Nm {
        if a.kind == Kind::Edge || b.kind == Kind::Edge {
            self.edge
        } else {
            self.copper
        }
    }

    fn max_clearance(&self) -> Nm {
        self.copper.max(self.edge).max(self.hole)
    }

    fn hole_to_hole(&self, a: &Copper, b: &Copper) -> Nm {
        let vias = a.kind == Kind::Via && b.kind == Kind::Via;
        if vias && a.net.is_some() && a.net == b.net {
            self.via_hole
        } else {
            self.hole
        }
    }
}

/// xorshift64*: the same board on every machine.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed.max(1))
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let high = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33;
        usize::try_from(high).unwrap_or(0) % n.max(1)
    }
}

fn um(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000), Nm(y * 1_000))
}

#[derive(Clone, Copy)]
struct Pin {
    at: (i64, i64),
    size: (i64, i64),
    layer: usize,
}

const CELL: i64 = 12_000;
const COLUMNS: i64 = 10;
const ROWS: i64 = 8;
const WIDTH: Nm = Nm(150_000);
const GAP: Nm = Nm(150_000);
const VIA: (Nm, Nm) = (Nm(500_000), Nm(250_000));

/// Quad packages with 32 pins at 0.5 mm in every third cell, eight two-pad parts in the others, some of
/// them on the bottom.
fn pins() -> Vec<Pin> {
    let mut out = Vec::new();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let (x, y) = (column * CELL + CELL / 2, row * CELL + CELL / 2);
            if (row + column) % 3 == 0 {
                for side in 0..4 {
                    for k in 0..8 {
                        let (along, out_by) = (k * 500 - 1_750, 3_400);
                        let (dx, dy, size) = match side {
                            0 => (along, -out_by, (300, 1_000)),
                            1 => (out_by, along, (1_000, 300)),
                            2 => (along, out_by, (300, 1_000)),
                            _ => (-out_by, along, (1_000, 300)),
                        };
                        out.push(Pin {
                            at: (x + dx, y + dy),
                            size,
                            layer: 0,
                        });
                    }
                }
            } else {
                let layer = if (row * COLUMNS + column) % 4 == 1 {
                    LAYERS - 1
                } else {
                    0
                };
                for k in 0..8 {
                    let (px, py) = (x + (k % 4) * 2_600 - 3_900, y + (k / 4) * 4_000 - 2_000);
                    for dx in [-500, 500] {
                        out.push(Pin {
                            at: (px + dx, py),
                            size: (500, 600),
                            layer,
                        });
                    }
                }
            }
        }
    }
    out
}

/// Every net has two to four pins that lie near each other.
fn nets(pins: &[Pin]) -> Vec<Vec<usize>> {
    let mut random = Random::new(0x5a41_5031);
    let mut free: Vec<usize> = (0..pins.len()).collect();
    let mut out = Vec::new();
    while out.len() < NETS && free.len() > 1 {
        let first = free.swap_remove(random.below(free.len()));
        let mut net = vec![first];
        let count = 2 + random.below(3) / 2 + random.below(8) / 7;
        let reach = 12_000 + 1_000 * i64::try_from(random.below(28)).unwrap_or(0);
        for _ in 0..count * 40 {
            if net.len() >= count || free.is_empty() {
                break;
            }
            let i = random.below(free.len());
            let (a, b) = (pins[first].at, pins[free[i]].at);
            if (a.0 - b.0).abs() + (a.1 - b.1).abs() <= reach {
                net.push(free.swap_remove(i));
            }
        }
        if net.len() > 1 {
            out.push(net);
        } else {
            free.push(first);
        }
    }
    out
}

fn ring(pin: &Pin) -> Vec<Point2> {
    let ((x, y), (w, h)) = (pin.at, (pin.size.0 / 2, pin.size.1 / 2));
    vec![
        um(x - w, y - h),
        um(x + w, y - h),
        um(x + w, y + h),
        um(x - w, y + h),
    ]
}

/// The reference board: 120 x 96 mm, six signal layers, 500 nets, routed by the batch router. No planes, so
/// every layer is as full as the routing makes it.
pub fn reference() -> Bench {
    let pins = pins();
    let nets = nets(&pins);
    let mut net_of: BTreeMap<usize, u32> = BTreeMap::new();
    for (n, net) in (0u32..).zip(&nets) {
        net_of.extend(net.iter().map(|p| (*p, n)));
    }
    let outline = vec![
        um(0, 0),
        um(COLUMNS * CELL, 0),
        um(COLUMNS * CELL, ROWS * CELL),
        um(0, ROWS * CELL),
    ];
    let obstacles: Vec<Obstacle> = pins
        .iter()
        .enumerate()
        .map(|(i, p)| Obstacle {
            layer: p.layer,
            net: net_of.get(&i).map(|n| format!("n{n:03}")),
            shape: Shape::Polygon(ring(p)),
            pad: true,
            vias_only: false,
            clearance: Nm::ZERO,
        })
        .collect();
    let mut requests = Vec::new();
    for (n, net) in nets.iter().enumerate() {
        for w in net.windows(2) {
            let (a, b) = (pins[w[0]], pins[w[1]]);
            requests.push(Request {
                from: um(a.at.0, a.at.1),
                to: um(b.at.0, b.at.1),
                from_layers: vec![a.layer],
                to_layers: vec![b.layer],
                layers: (0..LAYERS).collect(),
                via: Some(ViaRule {
                    choices: vec![ViaChoice {
                        from: 0,
                        to: LAYERS - 1,
                        drill: VIA.1,
                        diameter: VIA.0,
                        micro: false,
                    }],
                    elsewhere: Vec::new(),
                    cost: 60,
                    spacing: Nm(VIA.1.0 + 250_000),
                }),
                width: WIDTH,
                clearance: GAP,
                nets: vec![format!("n{n:03}")],
                priority: 0,
                neck: None,
                confined: Vec::new(),
                related: Default::default(),
            });
        }
    }
    let problem = Problem {
        distances: None,
        edge: Edge::new(&outline),
        obstacles: &obstacles,
    };
    let routes = GridRouter::default().route_all(&problem, &requests);
    let mut parts = Parts {
        layers: LAYERS,
        ..Parts::default()
    };
    for (i, pin) in pins.iter().enumerate() {
        parts.solids.push(Solid {
            key: i as u64,
            kind: Kind::Pad,
            net: net_of.get(&i).copied(),
            layers: vec![pin.layer],
            shape: SolidShape::Polygon(ring(pin)),
            hole: None::<Hole>,
        });
    }
    for (i, a) in outline.iter().enumerate() {
        parts.solids.push(Solid {
            key: 0,
            kind: Kind::Edge,
            net: None,
            layers: (0..LAYERS).collect(),
            shape: SolidShape::Segment {
                a: *a,
                b: outline[(i + 1) % 4],
                width: Nm(0),
            },
            hole: None,
        });
    }
    let mut routed = 0;
    for (key, (request, route)) in requests.iter().zip(&routes).enumerate() {
        let Ok(route) = route else { continue };
        routed += 1;
        let net = request.nets[0][1..].parse().ok();
        for piece in route.pieces.iter().filter(|p| p.points.len() > 1) {
            parts.lines.push(Line {
                key: key as u64,
                net,
                layer: piece.layer,
                width: WIDTH,
                path: piece.points.iter().copied().map(Vertex::from).collect(),
                fixed: false,
            });
        }
        for via in &route.vias {
            // Two connections of a net may share a via.
            if parts.vias.iter().any(|v| v.at == via.at) {
                continue;
            }
            parts.vias.push(Via {
                key: parts.vias.len() as u64,
                net,
                at: via.at,
                diameter: VIA.0,
                drill: VIA.1,
                from: 0,
                to: LAYERS - 1,
                fixed: false,
            });
        }
    }
    let summary = format!(
        "{} nets, {LAYERS} layers, {} pads, {routed} of {} connections routed, {} vias",
        nets.len(),
        pins.len(),
        requests.len(),
        parts.vias.len()
    );
    let starts = pins
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            Some(Start {
                at: um(p.at.0, p.at.1),
                layer: p.layer,
                net: Some(*net_of.get(&i)?),
            })
        })
        .collect();
    let world = World::new(parts);
    Bench {
        name: "reference",
        summary: format!("{summary}, {} lines", world.line_ids().count()),
        world,
        rules: Distances {
            copper: GAP,
            edge: Nm(200_000),
            hole: Nm(250_000),
            via_hole: Nm(250_000),
        },
        width: WIDTH,
        via: VIA,
        starts,
    }
}

/// The text files below `dir`, by their paths from `root`.
fn texts(root: &Path, dir: &Path, into: &mut Vec<(String, String)>) -> Option<()> {
    let entries = std::fs::read_dir(root.join(dir)).ok()?;
    let mut paths: Vec<_> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    for path in paths.iter().filter(|p| p.is_file()) {
        let name = path.strip_prefix(root).ok()?.to_str()?.to_owned();
        into.push((name, std::fs::read_to_string(path).ok()?));
    }
    Some(())
}

/// `examples/sensor-node` with its pins, as `zap` builds it.
pub fn sensor_node_build() -> Option<Build> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let mut files = Vec::new();
    for dir in ["", "src", "zap.lock", "zap.lock/place", "zap.lock/route"] {
        texts(&root, Path::new(dir), &mut files)?;
    }
    let (_, manifest) = files.iter().find(|(name, _)| name == MANIFEST)?;
    let manifest = Manifest::parse(FileId(0), manifest).0;
    let files = files
        .into_iter()
        .fold(MemoryWorld::builder(), |b, (path, text)| b.file(path, text));
    let world = ProjectWorld::new(files.build().ok()?, embedded());
    let main = zap_lang::project::discover::root_file(&manifest, None);
    let root = world.resolve(&Root::Project, &VPath::new(&main).ok()?).ok()?;
    Some(Build::new(Arc::new(world), root, BuildOptions::default()))
}

/// The sensor node with its pinned wires. All its areas are poured zones.
pub fn sensor_node() -> Option<Bench> {
    let build = sensor_node_build()?;
    let board = &build.layout().board;
    let profile: &FabProfile = build.target().unwrap_or(&JLCPCB_STANDARD_2L);
    let footprints = &build.setup().footprints;
    let (parts, _) = from_board(
        &build.elaborated().design,
        board,
        &build.elaborated().layout,
        footprints,
        &build.setup().rules,
        |_| true,
    );
    let starts: Vec<Start> = parts
        .solids
        .iter()
        .filter(|s| s.kind == Kind::Pad && s.net.is_some())
        .filter_map(|s| {
            let SolidShape::Polygon(ring) = &s.shape else {
                return None;
            };
            let far = ring.get(ring.len() / 2)?;
            Some(Start {
                at: ring.first()?.midpoint(*far),
                layer: *s.layers.first()?,
                net: s.net,
            })
        })
        .collect();
    let world = World::new(parts);
    Some(Bench {
        name: "sensor-node",
        summary: format!(
            "{} layers, {} pads, {} lines, {} vias",
            world.layers(),
            starts.len(),
            world.line_ids().count(),
            world.vias().len()
        ),
        world,
        rules: Distances {
            copper: profile.min_clearance,
            edge: profile.min_edge_clearance,
            hole: profile.min_hole_to_hole,
            via_hole: profile.min_via_hole_to_hole,
        },
        width: profile.track,
        via: (profile.via_diameter, profile.via_drill),
        starts,
    })
}
