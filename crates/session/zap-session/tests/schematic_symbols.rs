//! Symbols as components: drawings chosen by a part's `symbol` parameter, pin sides and groups,
//! units, connectors, symbols placed `near` an anchor or hosted by the part they serve, pages and sheet
//! ports. Structural assertions only: kinds, sides, order and clearances, not coordinates.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Span;
use zap_model::schematic::{
    Glyph, Near, Options, PassiveKind, PinRole, Side, SymbolKind, roles_from_meanings,
};
use zap_model::{ComponentDef, Design, Path, PortType, Value};
use zap_scene::schematic::{PlacedSymbol, Schematic};
use zap_session::schematic::realize;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

fn symbol(variant: &str, fields: &[(&str, Value)]) -> Value {
    Value::Variant {
        ty: "std::symbol::Symbol".to_owned(),
        variant: variant.into(),
        fields: fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
    }
}

/// A part `name` with net ports `ports` (dotted names become interface-less nested ports by name only).
fn part(d: &mut Design, name: &str, ports: &[&str]) {
    let mut def = ComponentDef::new(name).part();
    for port in ports {
        def = def.port(*port, PortType::Net);
    }
    d.define_component(def).expect("define");
}

/// A design whose root component `Top` has the instances `(path, component, symbol)`.
fn design(parts: &[(&str, &[&str])], instances: &[(&str, &str, Option<Value>)]) -> Design {
    let mut d = Design::new();
    for (name, ports) in parts {
        part(&mut d, name, ports);
    }
    d.define_component(ComponentDef::new("Top")).expect("top");
    d.instantiate(Path::root(), "Top", S).expect("root");
    for (path, def, sym) in instances {
        d.instantiate(p(path), def, S).expect("instance");
        if let Some(value) = sym {
            d.record_param(&p(path), "symbol", value.clone()).expect("param");
        }
    }
    d
}

fn connect(d: &mut Design, a: &str, b: &str) {
    d.connect(p(a), p(b), S).expect("connect");
}

fn find<'a>(sch: &'a Schematic, instance: &str) -> &'a PlacedSymbol {
    sch.symbols
        .iter()
        .find(|s| s.instance == p(instance))
        .unwrap_or_else(|| {
            panic!(
                "no symbol {instance}: {:?}",
                sch.symbols
                    .iter()
                    .map(|s| s.instance.to_string())
                    .collect::<Vec<_>>()
            )
        })
}

fn sides(sym: &PlacedSymbol) -> BTreeMap<String, Side> {
    sym.pins
        .iter()
        .map(|pin| {
            (
                pin.path
                    .segments()
                    .last()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                pin.side,
            )
        })
        .collect()
}

fn side_of(sym: &PlacedSymbol, pin: &str) -> Side {
    sym.pins
        .iter()
        .find(|q| q.path == p(pin))
        .unwrap_or_else(|| panic!("no pin {pin}"))
        .side
}

#[test]
fn transistors_op_amps_and_crystals_are_drawn_with_their_sides() {
    let d = design(
        &[
            ("Bjt", &["b", "c", "e"]),
            ("Fet", &["g", "d", "s"]),
            ("Amp", &["in_p", "in_n", "out", "v_pos", "v_neg"]),
            ("Xtal", &["a", "b", "gnd"]),
        ],
        &[
            ("q1", "Bjt", Some(symbol("Npn", &[]))),
            ("q2", "Bjt", Some(symbol("Pnp", &[]))),
            ("m1", "Fet", Some(symbol("Nmos", &[]))),
            ("m2", "Fet", Some(symbol("Pmos", &[]))),
            ("u1", "Amp", Some(symbol("OpAmp", &[]))),
            ("y1", "Xtal", Some(symbol("CrystalCase", &[]))),
        ],
    );
    let sch = realize(&d, &Path::root(), &Options::default());
    assert!(sch.diagnostics.is_empty(), "{:?}", sch.diagnostics);
    for (q, glyph) in [("q1", Glyph::Npn), ("q2", Glyph::Pnp)] {
        let sym = find(&sch, q);
        assert_eq!(sym.kind, SymbolKind::Glyph(glyph));
        assert_eq!(side_of(sym, &format!("{q}.b")), Side::Left);
        assert_eq!(side_of(sym, &format!("{q}.c")), Side::Top);
        assert_eq!(side_of(sym, &format!("{q}.e")), Side::Bottom);
    }
    for (m, glyph) in [("m1", Glyph::Nmos), ("m2", Glyph::Pmos)] {
        let sym = find(&sch, m);
        assert_eq!(sym.kind, SymbolKind::Glyph(glyph));
        assert_eq!(side_of(sym, &format!("{m}.g")), Side::Left);
        assert_eq!(side_of(sym, &format!("{m}.d")), Side::Top);
        assert_eq!(side_of(sym, &format!("{m}.s")), Side::Bottom);
    }
    let amp = find(&sch, "u1");
    assert_eq!(amp.kind, SymbolKind::Glyph(Glyph::OpAmp));
    let amp_sides = sides(amp);
    assert_eq!(amp_sides["in_p"], Side::Left);
    assert_eq!(amp_sides["in_n"], Side::Left);
    assert_eq!(amp_sides["out"], Side::Right);
    assert_eq!(amp_sides["v_pos"], Side::Top);
    assert_eq!(amp_sides["v_neg"], Side::Bottom);
    // The inverting input above the non-inverting one, as drawn.
    let at = |pin: &str| amp.pins.iter().find(|q| q.path == p(pin)).unwrap().at;
    assert!(at("u1.in_n").y > at("u1.in_p").y);
    let xtal = find(&sch, "y1");
    assert_eq!(xtal.kind, SymbolKind::Glyph(Glyph::CrystalCase));
    assert_eq!(side_of(xtal, "y1.gnd"), Side::Bottom);
    // Connection points lie on the grid.
    let g = Options::default().grid.0;
    for sym in &sch.symbols {
        for pin in &sym.pins {
            assert_eq!(pin.at.x.0.rem_euclid(g), 0, "{}", pin.path);
            assert_eq!(pin.at.y.0.rem_euclid(g), 0, "{}", pin.path);
        }
    }
}

#[test]
fn a_drawing_the_pins_do_not_fit_falls_back_to_a_box() {
    let d = design(
        &[("Odd", &["x", "y", "z"])],
        &[("q1", "Odd", Some(symbol("Npn", &[])))],
    );
    let sch = realize(&d, &Path::root(), &Options::default());
    assert_eq!(find(&sch, "q1").kind, SymbolKind::Part);
}

#[test]
fn the_symbol_parameter_beats_the_name_rules_and_unknown_ones_are_reported() {
    let d = design(
        &[("Widget", &["a", "b"]), ("Resistor", &["a", "b"])],
        &[
            ("w1", "Widget", Some(symbol("Schottky", &[]))),
            ("r1", "Resistor", Some(symbol("Capacitor", &[]))),
            ("r2", "Resistor", None),
            ("v1", "Widget", Some(symbol("Valve", &[]))),
        ],
    );
    let sch = realize(&d, &Path::root(), &Options::default());
    assert_eq!(find(&sch, "w1").kind, SymbolKind::Passive(PassiveKind::Schottky));
    assert_eq!(find(&sch, "r1").kind, SymbolKind::Passive(PassiveKind::Capacitor));
    assert_eq!(find(&sch, "r2").kind, SymbolKind::Passive(PassiveKind::Resistor));
    assert_eq!(find(&sch, "v1").kind, SymbolKind::Part);
    let codes: Vec<(String, &str)> = sch
        .diagnostics
        .iter()
        .map(|(path, d)| (path.to_string(), d.code.as_str()))
        .collect();
    assert_eq!(codes, vec![("v1".to_owned(), "symbol.unknown")]);
}

#[test]
fn units_of_a_dual_op_amp_are_symbols_of_their_own() {
    let d = design(
        &[(
            "Dual",
            &["inp_a", "inn_a", "out_a", "inp_b", "inn_b", "out_b", "vcc", "vee"],
        )],
        &[("u2", "Dual", Some(symbol("OpAmp", &[("units", Value::Int(2))])))],
    );
    let sch = realize(&d, &Path::root(), &Options::default());
    let a = find(&sch, "u2.a");
    let b = find(&sch, "u2.b");
    assert_eq!(a.kind, SymbolKind::Glyph(Glyph::OpAmp));
    assert_eq!(b.kind, SymbolKind::Glyph(Glyph::OpAmp));
    let names = |s: &PlacedSymbol| -> BTreeSet<String> { sides(s).into_keys().collect() };
    assert_eq!(
        names(a),
        ["inp_a", "inn_a", "out_a", "vcc", "vee"]
            .map(str::to_owned)
            .into()
    );
    assert_eq!(names(b), ["inp_b", "inn_b", "out_b"].map(str::to_owned).into());
    assert!(!sch.symbols.iter().any(|s| s.instance == p("u2")));
}

#[test]
fn a_stated_box_layout_puts_pins_in_groups_a_square_apart() {
    let layout = symbol(
        "Box",
        &[
            ("left", Value::Str("x2 x1 | rst".to_owned())),
            ("right", Value::Str("o1".to_owned())),
        ],
    );
    let d = design(
        &[("Chip", &["x1", "x2", "rst", "o1", "spare"])],
        &[("u1", "Chip", Some(layout))],
    );
    let sch = realize(&d, &Path::root(), &Options::default());
    let u1 = find(&sch, "u1");
    assert_eq!(side_of(u1, "u1.x1"), Side::Left);
    assert_eq!(side_of(u1, "u1.rst"), Side::Left);
    assert_eq!(side_of(u1, "u1.o1"), Side::Right);
    let y = |pin: &str| u1.pins.iter().find(|q| q.path == p(pin)).unwrap().at.y.0;
    let g = Options::default().grid.0;
    // In the stated order, top down; the next group after a free square.
    assert_eq!(y("u1.x2") - y("u1.x1"), g);
    assert_eq!(y("u1.x1") - y("u1.rst"), 2 * g);
}

#[test]
fn part_pins_group_by_interface_and_order_numbers_by_value() {
    let d = design(
        &[("Mcu", &["gpio10", "gpio2", "gpio1", "usb_p", "usb_n", "rst"])],
        &[("u1", "Mcu", None)],
    );
    let mut options = Options::default();
    for pin in ["u1.gpio10", "u1.gpio2", "u1.gpio1"] {
        options.roles.insert(p(pin), PinRole::Output);
    }
    for pin in ["u1.usb_p", "u1.usb_n", "u1.rst"] {
        options.roles.insert(p(pin), PinRole::Input);
    }
    let sch = realize(&d, &Path::root(), &options);
    let u1 = find(&sch, "u1");
    let y = |pin: &str| u1.pins.iter().find(|q| q.path == p(pin)).unwrap().at.y.0;
    assert!(y("u1.gpio1") > y("u1.gpio2") && y("u1.gpio2") > y("u1.gpio10"));
    let g = Options::default().grid.0;
    // `rst` alone, then the `usb` pair a square further down.
    assert_eq!(y("u1.rst") - y("u1.usb_n"), 2 * g);
    assert_eq!(y("u1.usb_n") - y("u1.usb_p"), g);
}

#[test]
fn connectors_number_their_pins_on_one_side() {
    let mut d = design(&[], &[]);
    d.define_component(
        ComponentDef::new("Header")
            .part()
            .port("pin", PortType::array(PortType::Net, 3)),
    )
    .expect("header");
    d.instantiate(p("j1"), "Header", S).expect("j1");
    d.record_param(&p("j1"), "symbol", symbol("Connector", &[]))
        .expect("param");
    let sch = realize(&d, &Path::root(), &Options::default());
    let j1 = find(&sch, "j1");
    assert!(j1.pins.iter().all(|q| q.side == Side::Right));
    let ys: Vec<i64> = j1.pins.iter().map(|q| q.at.y.0).collect();
    assert!(ys.windows(2).all(|w| w[0] > w[1]), "{ys:?}");
}

#[test]
fn pin_sides_follow_meanings() {
    let meanings: BTreeMap<Path, Vec<String>> = [
        ("u1.vdd", vec!["Supply", "SupplyIn"]),
        ("u1.vout", vec!["Supply"]),
        ("u1.gnd", vec!["Return"]),
        ("u1.tx", vec!["Signal", "Digital", "Output"]),
        ("u1.nrst", vec!["Signal", "Digital", "Reset"]),
        ("u1.sda", vec!["I2C.sda"]),
    ]
    .into_iter()
    .map(|(k, v)| (p(k), v.into_iter().map(str::to_owned).collect()))
    .collect();
    let providers: BTreeSet<Path> = [p("u1.vout")].into();
    let roles = roles_from_meanings(&meanings, &providers);
    assert_eq!(roles.get(&p("u1.vdd")), Some(&PinRole::Supply));
    assert_eq!(roles.get(&p("u1.vout")), Some(&PinRole::Output));
    assert_eq!(roles.get(&p("u1.gnd")), Some(&PinRole::Return));
    assert_eq!(roles.get(&p("u1.tx")), Some(&PinRole::Output));
    assert_eq!(roles.get(&p("u1.nrst")), Some(&PinRole::Input));
    assert_eq!(roles.get(&p("u1.sda")), None);
    // Drawn: supply on top, return at the bottom, the regulator's output on the right.
    let d = design(
        &[("Reg", &["vdd", "vout", "gnd", "tx", "nrst", "sda"])],
        &[("u1", "Reg", None)],
    );
    let options = Options {
        roles,
        ..Options::default()
    };
    let sch = realize(&d, &Path::root(), &options);
    let u1 = find(&sch, "u1");
    assert_eq!(side_of(u1, "u1.vdd"), Side::Top);
    assert_eq!(side_of(u1, "u1.gnd"), Side::Bottom);
    assert_eq!(side_of(u1, "u1.vout"), Side::Right);
    assert_eq!(side_of(u1, "u1.tx"), Side::Right);
    assert_eq!(side_of(u1, "u1.nrst"), Side::Left);
}

fn overlaps(a: &PlacedSymbol, b: &PlacedSymbol) -> bool {
    a.min.x.0 < b.max.x.0 && b.min.x.0 < a.max.x.0 && a.min.y.0 < b.max.y.0 && b.min.y.0 < a.max.y.0
}

/// A chip with a supply pin and two signal pins, a pull-up and a decoupling capacitor.
fn helpers() -> Design {
    let mut d = design(
        &[
            ("Chip", &["vdd", "gnd", "sda", "scl"]),
            ("Resistor", &["a", "b"]),
            ("Capacitor", &["a", "b"]),
        ],
        &[
            ("u1", "Chip", None),
            ("r1", "Resistor", None),
            ("c1", "Capacitor", None),
        ],
    );
    connect(&mut d, "r1.a", "u1.vdd");
    connect(&mut d, "r1.b", "u1.sda");
    connect(&mut d, "c1.a", "u1.vdd");
    connect(&mut d, "c1.b", "u1.gnd");
    d
}

#[test]
fn a_symbol_near_an_anchor_lands_beside_it_and_clear_of_the_rest() {
    let d = helpers();
    let mut options = Options::default();
    options.placements.insert(
        p("u1"),
        zap_model::schematic::Fixed {
            at: zap_base::num::Point2::new(zap_base::num::Nm(50_000_000), zap_base::num::Nm(50_000_000)),
            quarter_turns: None,
            mirror: false,
        },
    );
    options.near.insert(
        p("r1"),
        Near {
            anchor: p("u1.sda"),
            quarter_turns: None,
            mirror: false,
        },
    );
    let sch = realize(&d, &Path::root(), &options);
    let (u1, r1) = (find(&sch, "u1"), find(&sch, "r1"));
    assert!(r1.fixed);
    assert!(!overlaps(u1, r1));
    let sda = u1.pins.iter().find(|q| q.path == p("u1.sda")).unwrap().at;
    let nearest = r1
        .pins
        .iter()
        .map(|q| (q.at.x.0 - sda.x.0).abs() + (q.at.y.0 - sda.y.0).abs())
        .min()
        .unwrap();
    assert!(nearest <= 12 * options.grid.0, "{nearest}");
    for sym in &sch.symbols {
        for other in &sch.symbols {
            if sym.instance < other.instance {
                assert!(
                    !overlaps(sym, other),
                    "{} overlaps {}",
                    sym.instance,
                    other.instance
                );
            }
        }
    }
    // The same input, the same sheet.
    let again = realize(&d, &Path::root(), &options);
    assert_eq!(again.symbols, sch.symbols);
    assert_eq!(again.wires, sch.wires);
}

#[test]
fn a_part_with_a_purpose_sits_by_the_part_it_serves() {
    let d = helpers();
    let mut options = Options::default();
    options.placements.insert(
        p("u1"),
        zap_model::schematic::Fixed {
            at: zap_base::num::Point2::new(zap_base::num::Nm(50_000_000), zap_base::num::Nm(50_000_000)),
            quarter_turns: None,
            mirror: false,
        },
    );
    options.hosts.insert(p("c1"), p("u1.vdd"));
    let sch = realize(&d, &Path::root(), &options);
    let (u1, c1) = (find(&sch, "u1"), find(&sch, "c1"));
    assert!(c1.fixed, "placed by its pin");
    let vdd = u1.pins.iter().find(|q| q.path == p("u1.vdd")).unwrap().at;
    let gap = (c1.min.x.0 - vdd.x.0).abs().min((c1.max.x.0 - vdd.x.0).abs())
        + (c1.min.y.0 - vdd.y.0).abs().min((c1.max.y.0 - vdd.y.0).abs());
    assert!(gap <= 12 * options.grid.0, "{gap}");
}

#[test]
fn a_block_sheet_draws_its_ports() {
    let mut d = Design::new();
    part(&mut d, "Resistor", &["a", "b"]);
    d.define_component(
        ComponentDef::new("Divider")
            .port("vin", PortType::Net)
            .port("vout", PortType::Net)
            .port("gnd", PortType::Net),
    )
    .expect("block");
    d.define_component(ComponentDef::new("Top")).expect("top");
    d.instantiate(Path::root(), "Top", S).expect("root");
    d.instantiate(p("div"), "Divider", S).expect("div");
    d.instantiate(p("div.r1"), "Resistor", S).expect("r1");
    d.instantiate(p("div.r2"), "Resistor", S).expect("r2");
    connect(&mut d, "div.vin", "div.r1.a");
    connect(&mut d, "div.r1.b", "div.vout");
    connect(&mut d, "div.r2.a", "div.vout");
    connect(&mut d, "div.r2.b", "div.gnd");
    let sch = realize(&d, &p("div"), &Options::default());
    let tabs: Vec<&PlacedSymbol> = sch
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::Port)
        .collect();
    assert_eq!(tabs.len(), 1);
    let ports: BTreeSet<String> = tabs[0].pins.iter().map(|pin| pin.path.to_string()).collect();
    assert_eq!(
        ports,
        ["div.vin", "div.vout", "div.gnd"].map(str::to_owned).into()
    );
}
