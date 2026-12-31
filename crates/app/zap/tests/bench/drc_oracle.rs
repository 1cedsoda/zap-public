//! The design rule check's clearance findings against an independent oracle: every pair of copper
//! elements (pads, track segments as capsules, vias as discs, zone areas as polygons with holes) of two
//! nets on one layer is measured by brute force, edge against edge, with no index, no polygon offsetting and
//! no union; the pairs it finds closer than the profile's clearance must be the pairs the rules of std report
//! (`drc.clearance`, `drc.short`), on the sensor node, on the benchmark's generated board and on every board of the
//! corpus. KiCad is not needed for the tests: this second checker stands in for its DRC.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::copper::CopperGeometry;
use zap_geom::board::{Board, Footprints};
use zap_geom::layers::FabProfile;
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::outcome::Elaborated;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_test::designs::routed;
use zap_test::{CASE_PATH, discover};

use crate::boards::sensor_node_build;
use crate::suite::run::Size;

/// Within this of the limit the two checkers may disagree: the DRC flattens arcs (round pads, track
/// caps, vias) to 5 µm inside the true outline; the oracle measures round copper exactly.
const SLACK: f64 = 6_000.0;

#[derive(Clone, Debug)]
enum Prim {
    /// A segment of round width: a track piece, or a disc when both ends are equal.
    Capsule((f64, f64), (f64, f64), f64),
    /// A filled polygon: its outer ring and its holes.
    Area(Vec<(f64, f64)>, Vec<Vec<(f64, f64)>>),
}

#[derive(Debug)]
struct Element {
    net: String,
    layers: Vec<usize>,
    prims: Vec<Prim>,
    /// (min x, min y, max x, max y), grown by the round copper's radius.
    bbox: (f64, f64, f64, f64),
}

fn f(p: Point2) -> (f64, f64) {
    (p.x.0 as f64, p.y.0 as f64)
}

fn point_seg(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

fn seg_seg(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> f64 {
    let cross =
        |o: (f64, f64), p: (f64, f64), q: (f64, f64)| (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) {
        return 0.0;
    }
    point_seg(a, c, d)
        .min(point_seg(b, c, d))
        .min(point_seg(c, a, b))
        .min(point_seg(d, a, b))
}

fn in_ring(p: (f64, f64), ring: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    inside
}

fn in_area(p: (f64, f64), outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>]) -> bool {
    in_ring(p, outer) && !holes.iter().any(|h| in_ring(p, h))
}

fn edges(outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>]) -> Vec<((f64, f64), (f64, f64))> {
    std::iter::once(outer)
        .chain(holes.iter().map(Vec::as_slice))
        .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
        .collect()
}

/// The distance between two primitives' copper (0 when they overlap); stops early once below `enough`, and is any number
/// above `limit` when it is above it.
fn distance(a: &Prim, b: &Prim, enough: f64, limit: f64) -> f64 {
    match (a, b) {
        (Prim::Capsule(p, q, r), Prim::Capsule(s, t, u)) => seg_seg(*p, *q, *s, *t) - r - u,
        (Prim::Capsule(p, q, r), Prim::Area(outer, holes))
        | (Prim::Area(outer, holes), Prim::Capsule(p, q, r)) => {
            if in_area(*p, outer, holes) || in_area(*q, outer, holes) {
                return 0.0;
            }
            let mut best = f64::INFINITY;
            for (c, d) in edges(outer, holes) {
                best = best.min(seg_seg(*p, *q, c, d) - r);
                if best < enough {
                    break;
                }
            }
            best
        }
        (Prim::Area(o1, h1), Prim::Area(o2, h2)) => {
            if o1.iter().any(|p| in_area(*p, o2, h2)) || o2.iter().any(|p| in_area(*p, o1, h1)) {
                return 0.0;
            }
            let (e1, e2) = (edges(o1, h1), edges(o2, h2));
            let mut best = f64::INFINITY;
            for (a, b) in &e1 {
                let (lo_x, hi_x) = (a.0.min(b.0) - limit, a.0.max(b.0) + limit);
                let (lo_y, hi_y) = (a.1.min(b.1) - limit, a.1.max(b.1) + limit);
                for (c, d) in &e2 {
                    if c.0.max(d.0) < lo_x
                        || c.0.min(d.0) > hi_x
                        || c.1.max(d.1) < lo_y
                        || c.1.min(d.1) > hi_y
                    {
                        continue;
                    }
                    best = best.min(seg_seg(*a, *b, *c, *d));
                    if best < enough {
                        return best;
                    }
                }
            }
            best
        }
    }
}

fn bbox(prims: &[Prim]) -> (f64, f64, f64, f64) {
    let mut b = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut add = |p: (f64, f64), r: f64| {
        b = (
            b.0.min(p.0 - r),
            b.1.min(p.1 - r),
            b.2.max(p.0 + r),
            b.3.max(p.1 + r),
        );
    };
    for prim in prims {
        match prim {
            Prim::Capsule(p, q, r) => {
                add(*p, *r);
                add(*q, *r);
            }
            Prim::Area(outer, _) => outer.iter().for_each(|p| add(*p, 0.0)),
        }
    }
    b
}

/// Every piece of netted copper on the board, as the oracle sees it.
fn elements(e: &Elaborated, board: &Board, footprints: &Footprints) -> Vec<Element> {
    let mut out = Vec::new();
    let mut push = |net: Option<&String>, layers: Vec<usize>, prims: Vec<Prim>| {
        if let Some(net) = net {
            let bbox = bbox(&prims);
            out.push(Element {
                net: net.clone(),
                layers,
                prims,
                bbox,
            });
        }
    };
    let areas = |shape: &zap_geom::poly::Shape| -> Vec<Prim> {
        shape
            .polygons()
            .iter()
            .map(|p| {
                Prim::Area(
                    p.outer().points().iter().map(|q| f(*q)).collect(),
                    p.holes()
                        .iter()
                        .map(|h| h.points().iter().map(|q| f(*q)).collect())
                        .collect(),
                )
            })
            .collect()
    };
    for pad in zap_geom::board::zones::pad_copper(&e.design, board, footprints) {
        let prims = areas(&pad.shape);
        push(pad.net.as_ref(), pad.layers.clone(), prims);
    }
    for item in &board.copper {
        let prims = match &item.geometry {
            CopperGeometry::Track { points, width } => points
                .windows(2)
                .map(|w| Prim::Capsule(f(w[0]), f(w[1]), width.0 as f64 / 2.0))
                .collect(),
            CopperGeometry::Area(shape) => areas(shape),
        };
        push(item.net.as_ref(), vec![item.layer], prims);
    }
    let copper = board.stackup.copper();
    for via in &board.vias {
        let layers = copper
            .iter()
            .copied()
            .filter(|l| (via.from..=via.to).contains(l))
            .collect();
        push(
            via.net.as_ref(),
            layers,
            vec![Prim::Capsule(f(via.at), f(via.at), via.diameter.0 as f64 / 2.0)],
        );
    }
    out
}

/// Pairs of nets as (layer name, net, net).
type Pairs = BTreeSet<(String, String, String)>;

/// The pairs of nets closer than the clearance, by brute force: those that are so for sure, and with them those within
/// [`SLACK`] of the limit, where either answer is right.
fn oracle(e: &Elaborated, board: &Board, footprints: &Footprints, profile: &FabProfile) -> (Pairs, Pairs) {
    let clearance = profile.min_clearance.0 as f64;
    let (sure, limit) = (clearance - SLACK, clearance + SLACK);
    let els = elements(e, board, footprints);
    let name = |l: usize| board.stackup.layers()[l].name.clone();
    let (mut found, mut near) = (BTreeSet::new(), BTreeSet::new());
    for (i, a) in els.iter().enumerate() {
        for b in &els[i + 1..] {
            if a.net == b.net {
                continue;
            }
            let Some(layer) = a.layers.iter().find(|l| b.layers.contains(l)) else {
                continue;
            };
            let g = limit;
            if a.bbox.2 + g < b.bbox.0
                || b.bbox.2 + g < a.bbox.0
                || a.bbox.3 + g < b.bbox.1
                || b.bbox.3 + g < a.bbox.1
            {
                continue;
            }
            let mut is_near = false;
            let is_close = a.prims.iter().any(|p| {
                b.prims.iter().any(|q| {
                    let d = distance(p, q, sure, limit);
                    is_near |= d < limit;
                    d < sure
                })
            });
            if is_near {
                let (n1, n2) = if a.net < b.net {
                    (&a.net, &b.net)
                } else {
                    (&b.net, &a.net)
                };
                let pair = (name(*layer), n1.clone(), n2.clone());
                if is_close {
                    found.insert(pair.clone());
                }
                near.insert(pair);
            }
        }
    }
    (found, near)
}

/// The clearance and short findings of the rules of std as (layer name, net, net).
fn drc(build: &Build) -> Pairs {
    let report = build.drc().expect("a target");
    report
        .violations
        .iter()
        .filter(|v| v.code == zap_rules::drc::codes::CLEARANCE || v.code == zap_rules::drc::codes::SHORT)
        .filter(|v| v.nets.len() == 2)
        .map(|v| {
            (
                v.layer.clone().unwrap_or_default(),
                v.nets[0].clone(),
                v.nets[1].clone(),
            )
        })
        .collect()
}

/// The pairs on whatever layer.
fn on_any_layer(found: Pairs) -> BTreeSet<(String, String)> {
    found.into_iter().map(|(_, a, b)| (a, b)).collect()
}

/// A process nobody has: the boards keep the clearance of theirs, so only a wider one gives pairs to find.
static WIDE: LazyLock<FabProfile> = LazyLock::new(|| FabProfile {
    min_clearance: Nm(400_000),
    ..JLCPCB_STANDARD_2L.clone()
});

/// Every board of the corpus, the one of the sensor node among them, and the one of `hdi-flex`: name and files.
fn corpus_boards() -> Vec<(String, Vec<(String, String)>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut boards = Vec::new();
    for file in discover(&root.join("spec/corpus")).0 {
        for case in &file.cases {
            let files = case.all_files().into_iter();
            let mut files: Vec<(String, String)> = files.map(|(p, t)| (p.to_owned(), t.to_owned())).collect();
            if !files.iter().any(|(_, t)| t.contains("board_outline(")) {
                continue;
            }
            if !files.iter().any(|(p, _)| p == "zap.toml") {
                let manifest = format!("[package]\nname = \"case\"\nmain = \"{CASE_PATH}\"\n");
                files.push(("zap.toml".to_owned(), manifest));
            }
            boards.push((format!("{}::{}", file.stem(), case.name), files));
        }
    }
    let dir = root.join("examples/hdi-flex");
    let mut files = zap_test::read_files(&dir.join("src"), "src").unwrap();
    let manifest = std::fs::read_to_string(dir.join("zap.toml")).unwrap();
    files.push(("zap.toml".to_owned(), manifest));
    boards.push(("hdi-flex".to_owned(), files));
    boards
}

#[test]
fn the_boards_of_the_corpus_have_the_oracles_clearance_findings() {
    let (mut boards, mut close) = (0, 0);
    let mut wrong = Vec::new();
    for (name, files) in corpus_boards() {
        let main = match files.iter().any(|(p, _)| p == CASE_PATH) {
            true => CASE_PATH,
            false => "src/main.zap",
        };
        let world = files
            .into_iter()
            .fold(MemoryWorld::builder(), |b, (p, t)| b.file(p, t));
        let world = ProjectWorld::new(world.build().unwrap(), embedded());
        let id = world.resolve(&Root::Project, &VPath::new(main).unwrap()).unwrap();
        let world = Arc::new(world);
        for wide in [None, Some(&*WIDE)] {
            let options = BuildOptions {
                target: wide,
                fallback_target: Some(&JLCPCB_STANDARD_2L),
                ..BuildOptions::default()
            };
            let build = Build::new(world.clone(), id, options);
            let Some(target) = build.target().filter(|_| build.drc().is_some()) else {
                continue;
            };
            boards += 1;
            let board = &build.layout().board;
            let (sure, may) = oracle(build.elaborated(), board, &build.setup().footprints, target);
            let (sure, may) = (on_any_layer(sure), on_any_layer(may));
            let said = on_any_layer(drc(&build));
            close += sure.len();
            let limit = target.min_clearance.0;
            let missed = sure.difference(&said);
            wrong.extend(missed.map(|p| format!("{name} at {limit} nm: not reported {p:?}")));
            let invented = said.difference(&may);
            wrong.extend(invented.map(|p| format!("{name} at {limit} nm: not that close {p:?}")));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(boards > 40 && close > 50, "{boards} boards, {close} pairs");
}

#[test]
fn the_sensor_node_has_no_clearance_finding_and_the_oracle_none_either() {
    let build = sensor_node_build().expect("examples/sensor-node");
    let board = &build.layout().board;
    assert!(!board.copper.is_empty() && !board.vias.is_empty());
    let profile = build.target().expect("a target");
    let (found, _) = oracle(build.elaborated(), board, &build.setup().footprints, profile);
    assert_eq!(found, drc(&build));
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_board_with_parts_too_close_has_the_oracles_clearance_findings() {
    let mut design = routed(&Size::small().shape);
    // One pull-up on the pads of the other, and a capacitor close to a resistor.
    for (path, from, to) in [
        (
            "main.pcb.zap",
            "place(r_sda, at: (15mm",
            "place(r_sda, at: (17.8mm",
        ),
        (
            "group_0.pcb.zap",
            "place(lp.c, at: (0mm, 3mm))",
            "place(lp.c, at: (0mm, 1mm))",
        ),
    ] {
        let (_, text) = design
            .files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("the file");
        assert!(text.contains(from), "`{from}` in {path}");
        *text = text.replacen(from, to, 1);
    }
    let build = crate::suite::run::build(&design, false, Some(&JLCPCB_STANDARD_2L)).unwrap();
    assert!(build.elaborated().elaborated);
    let board = &build.layout().board;
    let (found, _) = oracle(
        build.elaborated(),
        board,
        &build.setup().footprints,
        &JLCPCB_STANDARD_2L,
    );
    assert_eq!(found, drc(&build));
    assert!(!found.is_empty(), "the parts are too close");
}
