//! Structural tests of realized sheets: connectivity of wires and labels, no overlapping symbols, grid
//! alignment and determinism. Exact coordinates are not asserted.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_model::schematic::{LabelKind, Options, PassiveKind, Side, SymbolKind};
use zap_model::{ComponentDef, Design, Path, PortType};
use zap_scene::schematic::{PickTarget, Schematic, layers};
use zap_session::schematic::realize;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

fn net() -> PortType {
    PortType::Net
}

fn two_pin(d: &mut Design, name: &str, a: &str, b: &str) {
    d.define_component(ComponentDef::new(name).part().port(a, net()).port(b, net()))
        .expect("define");
}

fn connect(d: &mut Design, a: &str, b: &str) {
    d.connect(p(a), p(b), S).expect("connect");
}

fn divider() -> Design {
    let mut d = Design::new();
    two_pin(&mut d, "Resistor", "a", "b");
    d.define_component(
        ComponentDef::new("Divider")
            .port("vin", net())
            .port("vout", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.instantiate(Path::root(), "Divider", S).expect("top");
    d.instantiate(p("r1"), "Resistor", S).expect("r1");
    d.instantiate(p("r2"), "Resistor", S).expect("r2");
    connect(&mut d, "vin", "r1.a");
    connect(&mut d, "r1.b", "vout");
    connect(&mut d, "r2.a", "vout");
    connect(&mut d, "r2.b", "gnd");
    d
}

fn at_origin(quarter_turns: Option<u8>) -> zap_model::schematic::Fixed {
    zap_model::schematic::Fixed {
        at: Point2::ORIGIN,
        quarter_turns,
        mirror: false,
    }
}

/// `r2` leads to ground: by itself it stands upright, with a stated turn it lies as that says.
#[test]
fn a_stated_turn_holds_alone() {
    let d = divider();
    let turned = |of: &str, quarter_turns: Option<u8>| {
        let mut options = Options::default();
        options.placements.insert(p(of), at_origin(quarter_turns));
        let sch = sheet_with(&d, &options);
        (side(&sch, &format!("{of}.a")), symbol(&sch, of).clone())
    };
    let sides = [Side::Left, Side::Bottom, Side::Right, Side::Top];
    for (quarter, expected) in (0u8..).zip(sides) {
        for of in ["r1", "r2"] {
            let (a, placed) = turned(of, Some(quarter));
            assert_eq!(a, expected, "{of} turned {quarter}");
            assert_eq!(placed.quarter_turns, quarter, "{of}");
        }
    }
    // Nothing stated: upright on ground, lying between two signals. The view tells which turn that is.
    let (a, placed) = turned("r2", None);
    assert_eq!((a, placed.quarter_turns, placed.automatic), (Side::Top, 3, true));
    let (a, placed) = turned("r1", None);
    assert_eq!((a, placed.quarter_turns, placed.automatic), (Side::Left, 0, true));
}

/// What the view says about a symbol, stated, keeps every symbol where it is, however the arrangement turned it.
#[test]
fn a_symbol_stays_as_it_is_with_the_pose_the_view_tells() {
    for name in ["divider", "hdi-flex", "sensor-node"] {
        let e = crate::designs::clean(&crate::designs::example(name));
        let options = zap_session::editor::views::schematic_options(&e, None);
        let realizer = zap_session::schematic::Realizer::new(&e.design);
        let before = realizer.realize(&Path::root(), &options);
        let mut stated = options.clone();
        for s in before.symbols.iter().filter(|s| s.kind != SymbolKind::Port) {
            stated.placements.insert(
                s.instance.clone(),
                zap_model::schematic::Fixed {
                    at: Point2::new(Nm(s.origin.x.0 - s.aside.x.0), Nm(s.origin.y.0 - s.aside.y.0)),
                    quarter_turns: (!s.automatic).then_some(s.quarter_turns),
                    mirror: s.mirror,
                },
            );
        }
        let after = realizer.realize(&Path::root(), &stated);
        for (a, b) in before.symbols.iter().zip(&after.symbols) {
            let pins = |s: &zap_scene::schematic::PlacedSymbol| -> Vec<_> {
                s.pins.iter().map(|q| (q.path.clone(), q.at, q.side)).collect()
            };
            assert_eq!(pins(a), pins(b), "{name}: {}", a.instance);
        }
    }
}
fn ldo_defs(d: &mut Design) {
    two_pin(d, "Capacitor", "a", "b");
    d.define_component(
        ComponentDef::new("Ldo")
            .part()
            .port("vin", net())
            .port("vout", net())
            .port("en", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Ldo3v3")
            .port("vin", net())
            .port("vout", net())
            .port("gnd", net()),
    )
    .expect("define");
}

/// The body of `Ldo3v3` inside the instance at `at` (empty for the top component).
fn ldo_body(d: &mut Design, at: &str) {
    let q = |name: &str| {
        if at.is_empty() {
            name.to_owned()
        } else {
            format!("{at}.{name}")
        }
    };
    d.instantiate(p(&q("u1")), "Ldo", S).expect("u1");
    d.instantiate(p(&q("cin")), "Capacitor", S).expect("cin");
    d.instantiate(p(&q("cout")), "Capacitor", S).expect("cout");
    for (a, b) in [
        ("vin", "u1.vin"),
        ("vin", "u1.en"),
        ("vin", "cin.a"),
        ("vout", "u1.vout"),
        ("vout", "cout.a"),
        ("gnd", "u1.gnd"),
        ("gnd", "cin.b"),
        ("gnd", "cout.b"),
    ] {
        connect(d, &q(a), &q(b));
    }
}

fn ldo() -> Design {
    let mut d = Design::new();
    ldo_defs(&mut d);
    d.instantiate(Path::root(), "Ldo3v3", S).expect("top");
    ldo_body(&mut d, "");
    d
}

fn board_with_ldo() -> Design {
    let mut d = Design::new();
    ldo_defs(&mut d);
    two_pin(&mut d, "Resistor", "a", "b");
    d.define_component(ComponentDef::new("Board").port("vbus", net()).port("gnd", net()))
        .expect("define");
    d.instantiate(Path::root(), "Board", S).expect("top");
    d.instantiate(p("ldo"), "Ldo3v3", S).expect("ldo");
    ldo_body(&mut d, "ldo");
    d.instantiate(p("load"), "Resistor", S).expect("load");
    connect(&mut d, "vbus", "ldo.vin");
    connect(&mut d, "ldo.vout", "load.a");
    connect(&mut d, "load.b", "gnd");
    connect(&mut d, "ldo.gnd", "gnd");
    d
}

fn led_bar() -> Design {
    let mut d = Design::new();
    two_pin(&mut d, "Resistor", "a", "b");
    two_pin(&mut d, "Led", "a", "k");
    d.define_component(
        ComponentDef::new("Driver")
            .part()
            .port("out", PortType::array(net(), 4))
            .port("vcc", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(ComponentDef::new("LedBar").port("vcc", net()).port("gnd", net()))
        .expect("define");
    d.instantiate(Path::root(), "LedBar", S).expect("top");
    d.instantiate(p("drv"), "Driver", S).expect("drv");
    d.instantiate_array(p("r"), "Resistor", 4, S).expect("r");
    d.instantiate_array(p("led"), "Led", 4, S).expect("led");
    connect(&mut d, "drv.out", "r.a");
    connect(&mut d, "r.b", "led.a");
    connect(&mut d, "led.k", "gnd");
    connect(&mut d, "drv.vcc", "vcc");
    connect(&mut d, "drv.gnd", "gnd");
    d
}

fn sheet(design: &Design, at: &Path) -> Schematic {
    let first = realize(design, at, &Options::default());
    let second = realize(design, at, &Options::default());
    assert_same(&first, &second);
    check(&first);
    first
}

fn assert_same(a: &Schematic, b: &Schematic) {
    assert_eq!(a.symbols, b.symbols);
    assert_eq!(a.wires, b.wires);
    assert_eq!(a.junctions, b.junctions);
    assert_eq!(a.labels, b.labels);
    assert_eq!(a.picks, b.picks);
    assert_eq!(a.scene.background, b.scene.background);
    assert_eq!(a.scene.layers, b.scene.layers);
}

fn on_grid(point: Point2, grid: i64) -> bool {
    point.x.0 % grid == 0 && point.y.0 % grid == 0
}

struct Uf(Vec<usize>);

impl Uf {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            i = self.0[i];
        }
        i
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
    }
}

/// The structural invariants every sheet must hold.
fn check(sch: &Schematic) {
    check_on(sch, Options::default().grid.0);
}

/// [`check`] with pins and wires on multiples of `grid`.
fn check_on(sch: &Schematic, grid: i64) {
    // Symbols do not overlap.
    for (i, a) in sch.symbols.iter().enumerate() {
        assert!(
            a.min.x < a.max.x && a.min.y < a.max.y,
            "{} has an empty box",
            a.instance
        );
        for b in &sch.symbols[i + 1..] {
            let apart = a.max.x <= b.min.x || b.max.x <= a.min.x || a.max.y <= b.min.y || b.max.y <= a.min.y;
            assert!(apart, "{} overlaps {}", a.instance, b.instance);
        }
        for pin in &a.pins {
            assert!(on_grid(pin.at, grid), "pin {} is off the grid", pin.path);
        }
    }

    // Wires are axis-parallel, on the grid, and wires of different nets never run along each other.
    for w in &sch.wires {
        assert!(w.from.x == w.to.x || w.from.y == w.to.y, "diagonal wire {w:?}");
        assert!(w.from != w.to, "empty wire {w:?}");
        assert!(
            on_grid(w.from, grid) && on_grid(w.to, grid),
            "off-grid wire {w:?}"
        );
    }
    for (i, a) in sch.wires.iter().enumerate() {
        for b in &sch.wires[i + 1..] {
            if a.net != b.net {
                assert!(
                    !collinear_overlap(a.from, a.to, b.from, b.to),
                    "{a:?} runs along {b:?}"
                );
            }
        }
    }
    // A wire end of one net never touches another net's wire.
    for a in &sch.wires {
        for b in sch.wires.iter().filter(|b| b.net != a.net) {
            for end in [a.from, a.to] {
                assert!(!on_segment(end, b.from, b.to), "{a:?} touches {b:?}");
            }
        }
    }

    // Every pin on a net is either wired into the one wire tree of its net or carries the net's label. Rails are
    // drawn in pieces: pins side by side are joined and share one rail symbol.
    let rail = |net: &str| {
        let kinds = sch.labels.iter().filter(|l| l.net == net).map(|l| l.kind);
        kinds
            .into_iter()
            .any(|k| matches!(k, LabelKind::Supply | LabelKind::Ground))
    };
    let mut wired: BTreeMap<&str, Vec<Point2>> = BTreeMap::new();
    for symbol in &sch.symbols {
        for pin in &symbol.pins {
            let Some(net) = &pin.net else { continue };
            let touches = sch
                .wires
                .iter()
                .any(|w| &w.net == net && (w.from == pin.at || w.to == pin.at));
            let labelled = sch
                .labels
                .iter()
                .any(|l| &l.net == net && l.pin.as_ref() == Some(&pin.path));
            assert!(
                if rail(net) {
                    touches || labelled
                } else {
                    touches != labelled
                },
                "pin {} must be wired or labelled, not both or neither",
                pin.path
            );
            if touches && !rail(net) {
                wired.entry(net.as_str()).or_default().push(pin.at);
            }
        }
    }
    for (net, pins) in &wired {
        let wires: Vec<_> = sch.wires.iter().filter(|w| w.net == *net).collect();
        let mut points: Vec<Point2> = wires.iter().flat_map(|w| [w.from, w.to]).collect();
        points.sort();
        points.dedup();
        let index = |pt: Point2| points.binary_search(&pt).expect("wire end");
        let mut uf = Uf((0..points.len()).collect());
        for w in &wires {
            uf.union(index(w.from), index(w.to));
        }
        let root = uf.find(index(pins[0]));
        for pin in pins {
            assert_eq!(uf.find(index(*pin)), root, "net {net} falls apart");
        }
        let roots: BTreeSet<usize> = (0..points.len()).map(|i| uf.find(i)).collect();
        assert_eq!(roots.len(), 1, "net {net} has stray wires");
    }

    // Nets do not teleport: each piece of a net in several has a label.
    let pieces = sch.pieces();
    for piece in &pieces {
        let several = pieces.iter().filter(|p| p.net == piece.net).count() > 1;
        assert!(!several || !piece.labels.is_empty(), "{piece:?} has no label");
    }
    // Where a horizontal wire crosses a vertical wire of another net, the horizontal hops over it.
    let hops: Vec<(i64, i64, i64, i64)> = sch.scene.layers[&layers::BUMPS]
        .items
        .iter()
        .filter_map(|item| match &item.shape {
            zap_scene::Shape::Polyline(l) if item.style.cutout.is_none() => {
                // A hop runs along its run and rises over the crossing; one rising out of a turn
                // carries the turn's arc along. Its extent: it reaches over the run, from at most half a square above.
                let ys = l.points.iter().map(|p| p.y.0);
                let xs = l.points.iter().map(|p| p.x.0);
                Some((xs.clone().min()?, xs.max()?, ys.clone().min()?, ys.max()?))
            }
            _ => None,
        })
        .collect();
    for h in sch.wires.iter().filter(|w| w.from.y == w.to.y) {
        let (lo, hi) = (h.from.x.0.min(h.to.x.0), h.from.x.0.max(h.to.x.0));
        for v in sch.wires.iter().filter(|w| w.from.x == w.to.x && w.net != h.net) {
            let x = v.from.x.0;
            let (y0, y1) = (v.from.y.0.min(v.to.y.0), v.from.y.0.max(v.to.y.0));
            let y = h.from.y.0;
            if lo < x && x < hi && y0 < y && y < y1 {
                assert!(
                    hops.iter()
                        .any(|&(a, b, lo, hi)| lo <= y + 1_270_000 && y < hi && a < x && x < b),
                    "{} crosses {} at ({x}, {y}) without a hop",
                    h.net,
                    v.net
                );
            }
        }
    }
    // Junctions sit on their net's wires, where three segments meet.
    for j in &sch.junctions {
        let ends = sch
            .wires
            .iter()
            .filter(|w| w.net == j.net)
            .filter(|w| w.from == j.at || w.to == j.at)
            .count();
        // A pin's lead counts: a wire may branch right at it.
        let leads = sch
            .symbols
            .iter()
            .flat_map(|s| &s.pins)
            .filter(|pin| pin.at == j.at)
            .count();
        // So does a label at a wired pin.
        let labels = sch.labels.iter().filter(|l| l.on == j.at).count();
        assert!(ends + leads + labels >= 3, "junction {j:?} joins {ends} segments");
    }

    // Every picked item maps back to something.
    for layer in sch.scene.layers.values() {
        for item in &layer.items {
            if let Some(id) = item.pick {
                assert!(sch.picks.contains_key(&id), "unknown pick id {id:?}");
            }
        }
    }
    for symbol in &sch.symbols {
        // The port tab is no object of its own: its ports are picked one by one.
        let port = symbol.kind == SymbolKind::Port;
        let instance = PickTarget::Instance(symbol.instance.clone());
        assert_eq!(sch.picks.values().any(|t| *t == instance), !port);
        for pin in &symbol.pins {
            let want = if port {
                PickTarget::Port(pin.path.clone())
            } else {
                PickTarget::Pin(pin.path.clone())
            };
            assert!(sch.picks.values().any(|t| *t == want));
        }
    }
}

fn on_segment(pt: Point2, a: Point2, b: Point2) -> bool {
    let within = |v: i64, p: i64, q: i64| p.min(q) <= v && v <= p.max(q);
    (a.x == b.x && pt.x == a.x && within(pt.y.0, a.y.0, b.y.0))
        || (a.y == b.y && pt.y == a.y && within(pt.x.0, a.x.0, b.x.0))
}

fn collinear_overlap(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> bool {
    let overlap =
        |p: (i64, i64), q: (i64, i64)| p.0.max(p.1).min(q.0.max(q.1)) > p.0.min(p.1).max(q.0.min(q.1));
    if a0.x == a1.x && b0.x == b1.x && a0.x == b0.x {
        return overlap((a0.y.0, a1.y.0), (b0.y.0, b1.y.0));
    }
    if a0.y == a1.y && b0.y == b1.y && a0.y == b0.y {
        return overlap((a0.x.0, a1.x.0), (b0.x.0, b1.x.0));
    }
    false
}

fn symbol<'a>(sch: &'a Schematic, path: &str) -> &'a zap_scene::schematic::PlacedSymbol {
    sch.symbols
        .iter()
        .find(|s| s.instance == p(path))
        .unwrap_or_else(|| panic!("no symbol {path}"))
}

fn side(sch: &Schematic, pin: &str) -> Side {
    sch.symbols
        .iter()
        .flat_map(|s| &s.pins)
        .find(|pp| pp.path == p(pin))
        .map(|pp| pp.side)
        .unwrap_or_else(|| panic!("no pin {pin}"))
}

fn labels(sch: &Schematic, kind: LabelKind) -> Vec<(String, String)> {
    sch.labels
        .iter()
        .filter(|l| l.kind == kind)
        .filter_map(|l| Some((l.net.clone(), l.pin.as_ref()?.to_string())))
        .collect()
}

/// The symbols of instances, without the port symbols of the sheet.
fn parts(sch: &Schematic) -> Vec<&zap_scene::schematic::PlacedSymbol> {
    sch.symbols
        .iter()
        .filter(|s| s.kind != SymbolKind::Port)
        .collect()
}

/// The ports on the sheet's port tab.
fn ports(sch: &Schematic) -> Vec<String> {
    let mut tabs = sch.symbols.iter().filter(|s| s.kind == SymbolKind::Port);
    let ports = tabs
        .next()
        .map(|tab| tab.pins.iter().map(|pin| pin.path.to_string()).collect())
        .unwrap_or_default();
    assert!(tabs.next().is_none(), "one port tab per sheet");
    ports
}

#[test]
fn voltage_divider() {
    let d = divider();
    let sch = sheet(&d, &Path::root());
    assert_eq!(parts(&sch).len(), 2);
    // The divider's own ports are where its nets leave the sheet.
    assert_eq!(ports(&sch), vec!["gnd", "vin", "vout"]);
    let (r1, r2) = (symbol(&sch, "r1"), symbol(&sch, "r2"));
    assert_eq!(r1.kind, SymbolKind::Passive(PassiveKind::Resistor));
    assert_eq!(r2.kind, SymbolKind::Passive(PassiveKind::Resistor));
    // r1 lies in the signal path, r2 hangs from the output to ground.
    assert_eq!(
        (side(&sch, "r1.a"), side(&sch, "r1.b")),
        (Side::Left, Side::Right)
    );
    assert_eq!(
        (side(&sch, "r2.a"), side(&sch, "r2.b")),
        (Side::Top, Side::Bottom)
    );
    assert!(r2.column > r1.column);
    assert!(labels(&sch, LabelKind::Ground).contains(&("gnd".to_owned(), "r2.b".to_owned())));
    // The input port is wired to r1, the output port to the middle.
    assert!(labels(&sch, LabelKind::Net).is_empty());
    assert!(sch.wires.iter().any(|w| w.net == "vin"));
    assert!(sch.wires.iter().any(|w| w.net == "vout"));
    assert!(sch.wires.iter().all(|w| w.net == "vin" || w.net == "vout"));
    // Both stand on the port tab at the right edge of the sheet, beyond every other symbol.
    assert_eq!(side(&sch, "vin"), Side::Left);
    assert_eq!(side(&sch, "vout"), Side::Left);
    let tab = sch
        .symbols
        .iter()
        .find(|s| s.kind == SymbolKind::Port)
        .expect("tab");
    assert!(parts(&sch).iter().all(|s| s.max.x < tab.min.x));
}

#[test]
fn ldo_with_caps() {
    let d = ldo();
    let sch = sheet(&d, &Path::root());
    assert_eq!(parts(&sch).len(), 3);
    assert_eq!(symbol(&sch, "u1").kind, SymbolKind::Part);
    assert_eq!(
        symbol(&sch, "cin").kind,
        SymbolKind::Passive(PassiveKind::Capacitor)
    );
    // The input cap hangs off the input next to the regulator, the output cap right of it.
    let columns: Vec<u32> = ["cin", "u1", "cout"]
        .iter()
        .map(|n| symbol(&sch, n).column)
        .collect();
    assert!(columns[0] <= columns[1] && columns[1] < columns[2], "{columns:?}");
    assert_eq!(side(&sch, "u1.vin"), Side::Left);
    assert_eq!(side(&sch, "u1.en"), Side::Left);
    assert_eq!(side(&sch, "u1.vout"), Side::Right);
    assert_eq!(side(&sch, "u1.gnd"), Side::Bottom);
    assert_eq!(side(&sch, "cin.b"), Side::Bottom);
    let grounds: Vec<String> = labels(&sch, LabelKind::Ground)
        .into_iter()
        .map(|(_, pin)| pin)
        .collect();
    assert_eq!(grounds, vec!["cin.b", "cout.b", "gnd", "u1.gnd"]);
    // Ground is drawn as symbols only, never as wires.
    assert!(sch.wires.iter().all(|w| w.net != "gnd"));
    assert!(
        labels(&sch, LabelKind::Net).is_empty(),
        "vin and vout are wired: {:?}",
        labels(&sch, LabelKind::Net)
    );
    assert!(sch.junctions.iter().any(|j| j.net == "vin"));
    assert!(!sch.scene.layers[&layers::SYMBOLS].items.is_empty());
    assert!(!sch.scene.layers[&layers::JUNCTIONS].items.is_empty());
}

#[test]
fn hierarchy_draws_a_block_and_expands_it() {
    let d = board_with_ldo();
    let top = sheet(&d, &Path::root());
    assert_eq!(parts(&top).len(), 2);
    let block = symbol(&top, "ldo");
    assert_eq!(block.kind, SymbolKind::Block);
    let pins: Vec<String> = block.pins.iter().map(|p| p.path.to_string()).collect();
    assert_eq!(pins, vec!["ldo.gnd", "ldo.vin", "ldo.vout"]);
    // All on one side: the right, as no more signals come in than go out.
    for pin in ["ldo.vin", "ldo.vout", "ldo.gnd"] {
        assert_eq!(side(&top, pin), Side::Right);
    }
    assert!(symbol(&top, "load").column > block.column);

    let inner = sheet(&d, &p("ldo"));
    let names: Vec<String> = parts(&inner).iter().map(|s| s.instance.to_string()).collect();
    assert_eq!(names, vec!["ldo.cin", "ldo.cout", "ldo.u1"]);
    // Inside the block, its port tab shows where the nets connect to the sheet around it.
    assert_eq!(ports(&inner), vec!["ldo.gnd", "ldo.vin", "ldo.vout"]);
    assert_eq!(side(&inner, "ldo.vin"), Side::Left);
}

#[test]
fn led_bar_with_four_channels() {
    let d = led_bar();
    let sch = sheet(&d, &Path::root());
    assert_eq!(parts(&sch).len(), 9);
    let drv = symbol(&sch, "drv").column;
    for i in 0..4 {
        assert_eq!(symbol(&sch, &format!("r[{i}]")).column, drv + 1);
        assert_eq!(symbol(&sch, &format!("led[{i}]")).column, drv + 2);
        assert_eq!(side(&sch, &format!("drv.out[{i}]")), Side::Right);
        assert_eq!(side(&sch, &format!("led[{i}].a")), Side::Top);
        assert_eq!(side(&sch, &format!("led[{i}].k")), Side::Bottom);
    }
    // Channels keep their order from top to bottom.
    for row in ["r", "led"] {
        let tops: Vec<i64> = (0..4)
            .map(|i| symbol(&sch, &format!("{row}[{i}]")).max.y.0)
            .collect();
        assert!(
            tops.windows(2).all(|w| w[0] > w[1]),
            "{row} out of order: {tops:?}"
        );
    }
    assert_eq!(symbol(&sch, "led[0]").kind, SymbolKind::Passive(PassiveKind::Led));
    assert_eq!(side(&sch, "drv.vcc"), Side::Top);
    assert_eq!(
        labels(&sch, LabelKind::Supply),
        vec![
            ("vcc".to_owned(), "drv.vcc".to_owned()),
            ("vcc".to_owned(), "vcc".to_owned())
        ]
    );
    // Four LEDs, the driver and the port.
    assert_eq!(labels(&sch, LabelKind::Ground).len(), 6);
}

#[test]
fn pick_ids_are_stable_across_designs() {
    let small = realize(&divider(), &Path::root(), &Options::default());
    let led = realize(&led_bar(), &Path::root(), &Options::default());
    let id_of = |sch: &Schematic, target: &PickTarget| {
        sch.picks.iter().find(|(_, t)| *t == target).map(|(id, _)| *id)
    };
    // The same path gets the same id in a different design.
    let r = PickTarget::Pin(p("r1.a"));
    let mut d = divider();
    two_pin(&mut d, "Capacitor", "a", "b");
    d.instantiate(p("c1"), "Capacitor", S).expect("c1");
    connect(&mut d, "c1.a", "vout");
    connect(&mut d, "c1.b", "gnd");
    let grown = sheet(&d, &Path::root());
    assert_eq!(id_of(&small, &r), id_of(&grown, &r));
    assert!(id_of(&led, &PickTarget::Instance(p("drv"))).is_some());
}

/// An MCU driving an LED bar and a sensor through pins whose names say nothing about direction.
fn mcu_board() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("Mcu")
            .part()
            .port("led", PortType::array(net(), 4))
            .port("pb6", net())
            .port("pb7", net())
            .port("vcc", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Bar")
            .part()
            .port("data", PortType::array(net(), 4))
            .port("vcc", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Sensor")
            .part()
            .port("scl", net())
            .port("sda", net())
            .port("addr", net())
            .port("vcc", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(ComponentDef::new("Board").port("vcc", net()).port("gnd", net()))
        .expect("define");
    d.instantiate(Path::root(), "Board", S).expect("top");
    for (at, def) in [("bar", "Bar"), ("mcu", "Mcu"), ("sensor", "Sensor")] {
        d.instantiate(p(at), def, S).expect(at);
        connect(&mut d, &format!("{at}.vcc"), "vcc");
        connect(&mut d, &format!("{at}.gnd"), "gnd");
    }
    connect(&mut d, "mcu.led", "bar.data");
    connect(&mut d, "mcu.pb6", "sensor.scl");
    connect(&mut d, "mcu.pb7", "sensor.sda");
    connect(&mut d, "sensor.addr", "gnd");
    d
}

#[test]
fn unnamed_directions_follow_the_connections() {
    let d = mcu_board();
    let sch = sheet(&d, &Path::root());
    for i in 0..4 {
        assert_eq!(side(&sch, &format!("mcu.led[{i}]")), Side::Right);
        assert_eq!(side(&sch, &format!("bar.data[{i}]")), Side::Left);
    }
    assert_eq!(side(&sch, "mcu.pb6"), Side::Right);
    assert_eq!(side(&sch, "sensor.scl"), Side::Left);
    assert_eq!(side(&sch, "sensor.sda"), Side::Left);
    let mcu = symbol(&sch, "mcu").column;
    assert_eq!(symbol(&sch, "bar").column, mcu + 1);
    assert_eq!(symbol(&sch, "sensor").column, mcu + 1);
    // The bus and the sensor lines are wired, not labelled.
    assert!(labels(&sch, LabelKind::Net).is_empty());
}

#[test]
fn top_and_bottom_pins_read_vertically() {
    let d = mcu_board();
    let sch = sheet(&d, &Path::root());
    let sensor = symbol(&sch, "sensor");
    let bottom: Vec<&zap_scene::schematic::PlacedPin> = sensor
        .pins
        .iter()
        .filter(|pin| pin.side == Side::Bottom)
        .collect();
    assert_eq!(bottom.len(), 2, "addr and gnd");
    // Of the parts: the port tab names `gnd` too, lying.
    let of_part = |item: &&zap_scene::Item| {
        let target = item.pick.and_then(|id| sch.picks.get(&id));
        matches!(target, Some(PickTarget::Pin(_)))
    };
    let texts: Vec<&zap_scene::Text> = sch.scene.layers[&layers::PINS]
        .items
        .iter()
        .filter(of_part)
        .filter_map(|item| match &item.shape {
            zap_scene::Shape::Text(t) if t.text == "addr" || t.text == "gnd" => Some(t),
            _ => None,
        })
        .collect();
    assert!(!texts.is_empty());
    assert!(
        texts
            .iter()
            .all(|t| t.rotation == zap_base::num::Angle(90_000_000))
    );
    // The two bottom pins are on ground, side by side: a wire joins them and they share one symbol.
    let shared = sch
        .labels
        .iter()
        .filter(|l| bottom.iter().any(|pin| l.pin.as_ref() == Some(&pin.path)))
        .count();
    assert_eq!(shared, 1);
    let (a, b) = (bottom[0].at, bottom[1].at);
    let joins = |w: &zap_scene::schematic::Wire| (w.from, w.to) == (a, b) || (w.from, w.to) == (b, a);
    assert!(sch.wires.iter().any(joins));
}

fn sheet_with(design: &Design, options: &Options) -> Schematic {
    let first = realize(design, &Path::root(), options);
    let second = realize(design, &Path::root(), options);
    assert_same(&first, &second);
    check(&first);
    first
}

fn mm(x: i64, y: i64) -> Point2 {
    Point2::new(zap_base::num::Nm(x * 1_270_000), zap_base::num::Nm(y * 1_270_000))
}

#[test]
fn stated_positions_are_kept_and_the_rest_arranged_around_them() {
    let d = mcu_board();
    let mut options = Options::default();
    options.placements.insert(
        p("mcu"),
        zap_model::schematic::Fixed {
            at: mm(0, 0),
            quarter_turns: None,
            mirror: false,
        },
    );
    options.placements.insert(
        p("sensor"),
        zap_model::schematic::Fixed {
            at: mm(-80, -80),
            quarter_turns: Some(1),
            mirror: false,
        },
    );
    let sch = sheet_with(&d, &options);
    let mcu = symbol(&sch, "mcu");
    assert!(mcu.fixed);
    assert!(!symbol(&sch, "bar").fixed);
    // Turned a quarter: the left pins now leave downwards.
    assert_eq!(side(&sch, "sensor.scl"), Side::Bottom);
    // The automatic part sits right of the stated ones.
    assert!(symbol(&sch, "bar").min.x >= mcu.max.x);
    // The I2C lines between the two stated symbols are routed, not labelled.
    assert!(
        sch.wires
            .iter()
            .any(|w| w.net.contains("pb6") || w.net.contains("scl")),
        "{:?} {:?}",
        labels(&sch, LabelKind::Net),
        sch.symbols
            .iter()
            .map(|s| (s.instance.to_string(), s.min, s.max))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_symbol_between_two_rows_keeps_its_wires() {
    let d = mcu_board();
    let place = |x, y| {
        let mut options = Options::default();
        for (at, x, y) in [("mcu", 0, 0), ("sensor", x, y)] {
            options.placements.insert(
                p(at),
                zap_model::schematic::Fixed {
                    at: mm(x, y),
                    quarter_turns: None,
                    mirror: false,
                },
            );
        }
        realize(&d, &Path::root(), &options)
    };
    let wired = |sch: &Schematic| {
        sch.wires
            .iter()
            .map(|w| w.net.clone())
            .collect::<BTreeSet<String>>()
    };
    let on = place(-40, -60);
    // Half a square off in both directions: kept there, and every net that was wired still is.
    let between = place(-41, -59);
    check_on(&between, 1_270_000);
    let at = |sch: &Schematic, pin: &str| pin_at(sch, pin);
    assert_eq!(
        (
            at(&between, "sensor.scl").x.0 - at(&on, "sensor.scl").x.0,
            at(&between, "sensor.scl").y.0 - at(&on, "sensor.scl").y.0
        ),
        (-1_270_000, 1_270_000)
    );
    assert_eq!(wired(&between), wired(&on));
    assert!(wired(&on).iter().any(|n| n.contains("scl") || n.contains("pb6")));
}

#[test]
fn stated_wires_pass_their_points() {
    let d = mcu_board();
    let mut options = Options::default();
    // Both ends stated: the mcu at the origin, the sensor far below and to the left of it.
    for (at, x, y) in [("mcu", 0, 0), ("sensor", -40, -60)] {
        options.placements.insert(
            p(at),
            zap_model::schematic::Fixed {
                at: mm(x, y),
                quarter_turns: None,
                mirror: false,
            },
        );
    }
    let probe = realize(&d, &Path::root(), &options);
    let at = |sym: &str, pin: &str| {
        symbol(&probe, sym)
            .pins
            .iter()
            .find(|p_| p_.path == p(pin))
            .map(|p_| p_.at)
            .unwrap()
    };
    let (pb6, scl) = (at("mcu", "mcu.pb6"), at("sensor", "sensor.scl"));
    // Down beside the mcu, then left to the sensor.
    let via = Point2::new(zap_base::num::Nm(pb6.x.0 + 2 * 1_270_000), scl.y);
    options.wires.push(zap_model::schematic::FixedWire {
        from: p("mcu.pb6"),
        to: p("sensor.scl"),
        via: vec![via],
    });
    let sch = sheet_with(&d, &options);
    let net = symbol(&sch, "mcu")
        .pins
        .iter()
        .find(|pin| pin.path == p("mcu.pb6"))
        .and_then(|pin| pin.net.clone())
        .unwrap();
    assert!(
        sch.wires
            .iter()
            .any(|w| w.net == net && (w.from == via || w.to == via)),
        "the wire passes the stated point"
    );
}

#[test]
fn label_styles_are_chosen_per_net() {
    let d = divider();
    let mut options = Options::default();
    options.labels.insert(p("vin"), LabelKind::Supply);
    let sch = sheet_with(&d, &options);
    let supplies: Vec<String> = labels(&sch, LabelKind::Supply)
        .into_iter()
        .map(|(_, pin)| pin)
        .collect();
    assert_eq!(supplies, vec!["r1.a", "vin"]);
    assert!(sch.wires.iter().all(|w| w.net != "vin"));
}

#[test]
fn labels_are_written_as_named_or_in_capitals() {
    let texts = |sch: &Schematic| -> Vec<String> {
        sch.scene.layers[&layers::PINS]
            .items
            .iter()
            .filter_map(|item| match &item.shape {
                zap_scene::Shape::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    };
    let d = divider();
    // The port tab names the ports.
    assert!(texts(&sheet(&d, &Path::root())).contains(&"vin".to_owned()));
    let options = Options {
        label_case: zap_model::schematic::LabelCase::Upper,
        ..Options::default()
    };
    assert!(texts(&sheet_with(&d, &options)).contains(&"VIN".to_owned()));
}

/// What a sheet costs a reader: crossings (hops), bends, and nets drawn as
/// plain net labels instead of wires.
#[derive(Debug)]
struct Metrics {
    crossings: usize,
    bends: usize,
    labelled: usize,
}

fn metrics(sch: &Schematic) -> Metrics {
    let mut crossings = 0;
    for h in sch.wires.iter().filter(|w| w.from.y == w.to.y) {
        let (lo, hi) = (h.from.x.0.min(h.to.x.0), h.from.x.0.max(h.to.x.0));
        for v in sch.wires.iter().filter(|w| w.from.x == w.to.x && w.net != h.net) {
            let x = v.from.x.0;
            let (y0, y1) = (v.from.y.0.min(v.to.y.0), v.from.y.0.max(v.to.y.0));
            let y = h.from.y.0;
            if lo < x && x < hi && y0 < y && y < y1 {
                crossings += 1;
            }
        }
    }
    // A bend: a point where exactly two segments of a net meet, one horizontal and one vertical.
    let mut ends: BTreeMap<(&str, Point2), (usize, usize)> = BTreeMap::new();
    for w in &sch.wires {
        let horizontal = w.from.y == w.to.y;
        for at in [w.from, w.to] {
            let e = ends.entry((w.net.as_str(), at)).or_default();
            if horizontal {
                e.0 += 1;
            } else {
                e.1 += 1;
            }
        }
    }
    let bends = ends.values().filter(|&&(h, v)| h == 1 && v == 1).count();
    let labelled = sch
        .labels
        .iter()
        .filter(|l| l.kind == LabelKind::Net)
        .map(|l| l.net.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    Metrics {
        crossings,
        bends,
        labelled,
    }
}

/// The box around every symbol of the sheet: (width, height) in grid squares.
fn extent(sch: &Schematic) -> (i64, i64) {
    let grid = Options::default().grid.0;
    let lo_x = sch.symbols.iter().map(|s| s.min.x.0).min().unwrap_or(0);
    let hi_x = sch.symbols.iter().map(|s| s.max.x.0).max().unwrap_or(0);
    let lo_y = sch.symbols.iter().map(|s| s.min.y.0).min().unwrap_or(0);
    let hi_y = sch.symbols.iter().map(|s| s.max.y.0).max().unwrap_or(0);
    ((hi_x - lo_x) / grid, (hi_y - lo_y) / grid)
}

fn pin_at(sch: &Schematic, pin: &str) -> Point2 {
    sch.symbols
        .iter()
        .flat_map(|s| &s.pins)
        .find(|pp| pp.path == p(pin))
        .map(|pp| pp.at)
        .unwrap_or_else(|| panic!("no pin {pin}"))
}

fn wired(sch: &Schematic, pin: &str) -> bool {
    let at = pin_at(sch, pin);
    sch.wires.iter().any(|w| w.from == at || w.to == at)
}

/// Grid squares between two points, along the axes.
fn squares(a: Point2, b: Point2) -> i64 {
    ((a.x.0 - b.x.0).abs() + (a.y.0 - b.y.0).abs()) / Options::default().grid.0
}

#[test]
fn the_small_designs_stay_clean() {
    for (name, design) in [
        ("divider", divider()),
        ("ldo", ldo()),
        ("led_bar", led_bar()),
        ("mcu_board", mcu_board()),
    ] {
        let sch = sheet(&design, &Path::root());
        let m = metrics(&sch);
        assert_eq!(m.labelled, 0, "{name}: {m:?}");
        assert!(m.crossings <= 2, "{name}: {m:?}");
        let wired_nets = sch
            .wires
            .iter()
            .map(|w| w.net.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        assert!(m.bends <= 2 * wired_nets, "{name}: {m:?}");
    }
}

/// A driver, a series resistor wired backwards (its `b` towards the driver) and a receiver.
fn series() -> Design {
    let mut d = Design::new();
    two_pin(&mut d, "Resistor", "a", "b");
    d.define_component(
        ComponentDef::new("Drv")
            .part()
            .port("out", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Rcv")
            .part()
            .port("in", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(ComponentDef::new("Board").port("gnd", net()))
        .expect("define");
    d.instantiate(Path::root(), "Board", S).expect("top");
    d.instantiate(p("drv"), "Drv", S).expect("drv");
    d.instantiate(p("rcv"), "Rcv", S).expect("rcv");
    d.instantiate(p("r"), "Resistor", S).expect("r");
    connect(&mut d, "drv.out", "r.b");
    connect(&mut d, "r.a", "rcv.in");
    connect(&mut d, "drv.gnd", "gnd");
    connect(&mut d, "rcv.gnd", "gnd");
    d
}

#[test]
fn a_series_passive_turns_into_the_signal_path() {
    let sch = sheet(&series(), &Path::root());
    // Its `b` end faces the driver, so both wires run straight.
    assert_eq!((side(&sch, "r.b"), side(&sch, "r.a")), (Side::Left, Side::Right));
    assert!(wired(&sch, "r.a") && wired(&sch, "r.b"));
    let m = metrics(&sch);
    assert_eq!(m.bends, 0, "{m:?}");
    assert_eq!(m.crossings, 0, "{m:?}");
    assert_eq!(pin_at(&sch, "drv.out").y, pin_at(&sch, "r.b").y);
    assert_eq!(pin_at(&sch, "r.a").y, pin_at(&sch, "rcv.in").y);
}

/// A mid-size node: a regulator with its capacitors, an MCU with decoupling, a crystal with load
/// capacitors, an I2C sensor with pull-ups, an LED and a clamped analog input.
fn node() -> Design {
    let mut d = Design::new();
    two_pin(&mut d, "Resistor", "a", "b");
    two_pin(&mut d, "Capacitor", "a", "b");
    two_pin(&mut d, "Crystal", "a", "b");
    two_pin(&mut d, "Zener", "anode", "cathode");
    two_pin(&mut d, "Led", "a", "k");
    d.define_component(
        ComponentDef::new("Reg")
            .part()
            .port("vin", net())
            .port("vout", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Mcu")
            .part()
            .port("adc", net())
            .port("gnd", net())
            .port("led", net())
            .port("pb6", net())
            .port("pb7", net())
            .port("vdd", net())
            .port("xin", net())
            .port("xout", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Sensor")
            .part()
            .port("scl", net())
            .port("sda", net())
            .port("vdd", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Node")
            .port("vin", net())
            .port("sense", net())
            .port("gnd", net()),
    )
    .expect("define");
    d.instantiate(Path::root(), "Node", S).expect("top");
    for (at, def) in [
        ("reg", "Reg"),
        ("c_in", "Capacitor"),
        ("c_reg", "Capacitor"),
        ("mcu", "Mcu"),
        ("c_mcu", "Capacitor"),
        ("y1", "Crystal"),
        ("c_x1", "Capacitor"),
        ("c_x2", "Capacitor"),
        ("sensor", "Sensor"),
        ("r_scl", "Resistor"),
        ("r_sda", "Resistor"),
        ("r_led", "Resistor"),
        ("led1", "Led"),
        ("r_in", "Resistor"),
        ("z_in", "Zener"),
    ] {
        d.instantiate(p(at), def, S).expect(at);
    }
    d.declare_net(p("v3"), net(), S).expect("v3");
    for (a, b) in [
        ("vin", "reg.vin"),
        ("vin", "c_in.a"),
        ("reg.vout", "v3"),
        ("c_reg.a", "v3"),
        ("mcu.vdd", "v3"),
        ("c_mcu.a", "v3"),
        ("sensor.vdd", "v3"),
        ("r_scl.a", "v3"),
        ("r_sda.a", "v3"),
        ("mcu.xin", "y1.a"),
        ("mcu.xout", "y1.b"),
        ("mcu.xin", "c_x1.a"),
        ("mcu.xout", "c_x2.a"),
        ("mcu.pb6", "sensor.scl"),
        ("mcu.pb7", "sensor.sda"),
        ("mcu.pb6", "r_scl.b"),
        ("mcu.pb7", "r_sda.b"),
        ("mcu.led", "r_led.a"),
        ("r_led.b", "led1.a"),
        ("sense", "r_in.a"),
        ("r_in.b", "mcu.adc"),
        ("mcu.adc", "z_in.cathode"),
    ] {
        connect(&mut d, a, b);
    }
    for pin in [
        "reg.gnd",
        "c_in.b",
        "c_reg.b",
        "mcu.gnd",
        "c_mcu.b",
        "c_x1.b",
        "c_x2.b",
        "sensor.gnd",
        "led1.k",
        "z_in.anode",
    ] {
        connect(&mut d, pin, "gnd");
    }
    d
}

#[test]
fn a_mid_size_node_reads_well() {
    let sch = sheet(&node(), &Path::root());
    let m = metrics(&sch);
    // Everything but rails is wired.
    assert_eq!(m.labelled, 0, "{m:?} {:?}", labels(&sch, LabelKind::Net));
    assert!(m.crossings <= 3, "{m:?}");
    let wired_nets = sch
        .wires
        .iter()
        .map(|w| w.net.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    assert!(m.bends <= 2 * wired_nets, "{m:?}");
    // Never a tall stack.
    let (w, h) = extent(&sch);
    assert!(2 * h <= 3 * w, "{w} x {h} squares");

    // Pull-ups stand upright, supply up, right by the line they pull.
    for (r, pin) in [("r_scl", "mcu.pb6"), ("r_sda", "mcu.pb7")] {
        assert_eq!(side(&sch, &format!("{r}.a")), Side::Top);
        assert!(wired(&sch, &format!("{r}.b")));
        assert!(
            squares(pin_at(&sch, &format!("{r}.b")), pin_at(&sch, pin)) <= 16,
            "{r} is {} squares from {pin}",
            squares(pin_at(&sch, &format!("{r}.b")), pin_at(&sch, pin))
        );
    }
    // The crystal stands beside the MCU's oscillator pins, which share a side.
    assert_eq!(side(&sch, "mcu.xin"), side(&sch, "mcu.xout"));
    assert_eq!(side(&sch, "y1.a"), Side::Top);
    assert_eq!(side(&sch, "y1.b"), Side::Bottom);
    assert!(wired(&sch, "y1.a") && wired(&sch, "y1.b"));
    // The series resistors lie in their signal paths.
    for r in ["r_in", "r_led"] {
        assert!(matches!(side(&sch, &format!("{r}.a")), Side::Left | Side::Right));
    }
    // Decoupling capacitors sit by the part their name names, in its column.
    for (c, part) in [("c_mcu", "mcu"), ("c_reg", "reg")] {
        let (cap, host) = (symbol(&sch, c), symbol(&sch, part));
        assert_eq!(cap.column, host.column, "{c}");
        assert!(cap.max.y <= host.min.y, "{c} lies below {part}");
        assert!(
            (host.min.y.0 - cap.max.y.0) / Options::default().grid.0 <= 2,
            "{c} is right below {part}"
        );
    }
}

/// `n` separate RC filters, each from an input port to an output port.
fn filters(n: usize) -> Design {
    let mut d = Design::new();
    two_pin(&mut d, "Resistor", "a", "b");
    two_pin(&mut d, "Capacitor", "a", "b");
    let mut top = ComponentDef::new("Filters").port("gnd", net());
    for i in 0..n {
        top = top.port(format!("in{i}"), net()).port(format!("out{i}"), net());
    }
    d.define_component(top).expect("define");
    d.instantiate(Path::root(), "Filters", S).expect("top");
    for i in 0..n {
        d.instantiate(p(&format!("r{i}")), "Resistor", S).expect("r");
        d.instantiate(p(&format!("c{i}")), "Capacitor", S).expect("c");
        connect(&mut d, &format!("in{i}"), &format!("r{i}.a"));
        connect(&mut d, &format!("r{i}.b"), &format!("out{i}"));
        connect(&mut d, &format!("c{i}.a"), &format!("out{i}"));
        connect(&mut d, &format!("c{i}.b"), "gnd");
    }
    d
}

#[test]
fn separate_circuits_are_packed_into_rows() {
    let sch = sheet(&filters(6), &Path::root());
    let (w, h) = extent(&sch);
    assert!(h <= w, "{w} x {h} squares");
    let m = metrics(&sch);
    assert_eq!(m.labelled, 0, "{m:?}");
    // All twelve signals go to the one port tab on the right, half of them from the left ends of filters
    // packed side by side: they cannot all get there without crossing.
    assert!(m.crossings <= 20, "{m:?}");
}

#[test]
fn a_mirrored_symbol_has_its_pins_on_the_other_side() {
    let d = mcu_board();
    let place = |mirror: bool, quarter_turns: u8| {
        let mut options = Options::default();
        options.placements.insert(
            p("sensor"),
            zap_model::schematic::Fixed {
                at: mm(-80, -80),
                quarter_turns: Some(quarter_turns),
                mirror,
            },
        );
        sheet_with(&d, &options)
    };
    let plain = place(false, 0);
    let mirrored = place(true, 0);
    assert_eq!(side(&plain, "sensor.scl"), Side::Left);
    assert_eq!(side(&mirrored, "sensor.scl"), Side::Right);
    assert!(symbol(&mirrored, "sensor").mirror);
    // Mirrored, then turned a quarter: the pins that left to the right now leave upwards.
    assert_eq!(side(&place(true, 1), "sensor.scl"), Side::Top);
    // The drawing is the mirror image: every pin's position mirrors about the symbol's origin.
    let (a, b) = (symbol(&plain, "sensor"), symbol(&mirrored, "sensor"));
    for pin in &a.pins {
        let q = b.pins.iter().find(|q| q.path == pin.path).unwrap();
        assert_eq!(
            q.at.x.0 - b.origin.x.0,
            -(pin.at.x.0 - a.origin.x.0),
            "{}",
            pin.path
        );
        assert_eq!(q.at.y.0 - b.origin.y.0, pin.at.y.0 - a.origin.y.0, "{}", pin.path);
    }
}
