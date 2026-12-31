//! Interface connections as buses: an I2C and a USB connection are one thick line with an entry for each
//! member, as arranged and along a wire drawn by hand, between parts, blocks and the port tab.
//! The drawings are written to `target/tmp/bus-*.svg`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;

use zap_base::num::Point2;
use zap_lang::outcome::Elaborated;
use zap_model::Path;
use zap_scene::schematic::{Bus, Schematic, layers};
use zap_session::schematic::Realizer;

use crate::designs;

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

/// A controller and a sensor on an I2C bus with pull-ups, and a block with a USB port that reaches the controller,
/// an ESD array on its data lines and a connector block.
const MAIN: &str = "\
use std::units::*
use std::electrical::*
use std::iface::{Power, I2C, USB2}
use std::passive::Resistor

component Mcu() {
  port pwr: Power
  port i2c: I2C
  port usb: USB2
  port irq: Net
}
component Sensor() {
  port pwr: Power
  port i2c: I2C
  port alert: Net
}
component Esd() {
  port a: Net
  port b: Net
  port gnd: Net
}
component Receptacle() {
  port vbus: Net
  port dp: Net
  port dn: Net
  port gnd: Net
}
module Plug() {
  port usb: USB2
  let j = Receptacle() { vbus: usb.vbus.vcc, dp: usb.d.p, dn: usb.d.n, gnd: usb.vbus.gnd }
}
module Main() {
  port pwr: Power
  let mcu = Mcu() { pwr: pwr }
  let sensor = Sensor() { pwr: pwr }
  let r_sda = Resistor(value: 4.7kΩ) { a: pwr.vcc, b: mcu.i2c.sda }
  let r_scl = Resistor(value: 4.7kΩ) { a: pwr.vcc, b: mcu.i2c.scl }
  let plug = Plug()
  let esd = Esd() { a: mcu.usb.d.p, b: mcu.usb.d.n, gnd: pwr.gnd }
  connect mcu.i2c, sensor.i2c
  connect sensor.alert, mcu.irq
  connect plug.usb, mcu.usb
  connect plug.usb.vbus.gnd, pwr.gnd
}
";

fn design(main: &str, drawing: Option<&str>) -> Elaborated {
    let mut files = vec![("main.zap", main)];
    files.extend(drawing.map(|text| ("main.sch.zap", text)));
    let e = designs::design(&files, "main.zap").expect("a design");
    let errors: Vec<String> = e
        .diagnostics
        .iter()
        .filter(|d| d.severity == zap_base::diag::Severity::Error)
        .map(|d| format!("{} {}", d.code.as_str(), d.message))
        .collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    e
}

fn draw(name: &str, e: &Elaborated, sheet: &Path) -> Schematic {
    let options = zap_session::editor::views::schematic_options(e, None);
    let drawn = Realizer::new(&e.design).realize(sheet, &options);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join(format!("bus-{name}.svg")),
        zap_scene::to_svg(&drawn.scene),
    )
    .unwrap();
    drawn
}

/// The bus `port` is on, whichever port it is called by.
fn bus<'a>(sheet: &'a Schematic, members: &[&str]) -> &'a Bus {
    let of = |b: &&Bus| -> bool {
        let have: BTreeSet<&str> = b.members.iter().map(|(name, _)| name.as_str()).collect();
        members.iter().all(|m| have.contains(m)) && b.wires.len() > 1
    };
    let found: Vec<&Bus> = sheet.buses.iter().filter(of).collect();
    assert!(!found.is_empty(), "no bus with {members:?} in {:#?}", sheet.buses);
    found[0]
}

fn length(bus: &Bus) -> i64 {
    let of = |(a, b): &(Point2, Point2)| (a.x.0 - b.x.0).abs() + (a.y.0 - b.y.0).abs();
    bus.wires.iter().map(of).sum()
}

/// What every sheet with buses keeps: a bus is one line, each entry leaves it at 45° beside a point on it, no other
/// wire runs along it, and no net joins by distant labels without one at each end.
fn check(sheet: &Schematic) {
    for bus in &sheet.buses {
        // In one piece, touching at ends or along a segment.
        let on = |p: &Point2, (a, b): &(Point2, Point2)| {
            let within = |v: i64, a: i64, b: i64| a.min(b) <= v && v <= a.max(b);
            within(p.x.0, a.x.0, b.x.0) && within(p.y.0, a.y.0, b.y.0)
        };
        let meets = |s: &(Point2, Point2), t: &(Point2, Point2)| {
            on(&s.0, t) || on(&s.1, t) || on(&t.0, s) || on(&t.1, s)
        };
        let mut reached = BTreeSet::from([0usize]);
        while let Some(next) = (0..bus.wires.len())
            .find(|i| !reached.contains(i) && reached.iter().any(|r| meets(&bus.wires[*r], &bus.wires[*i])))
        {
            reached.insert(next);
        }
        assert_eq!(reached.len(), bus.wires.len(), "{} falls apart", bus.port);
        for entry in &bus.entries {
            assert!(
                bus.wires.iter().any(|w| on(&entry.on, w)),
                "{entry:?} beside {}",
                bus.port
            );
            if entry.pin.is_none() {
                let (dx, dy) = (entry.at.x.0 - entry.on.x.0, entry.at.y.0 - entry.on.y.0);
                assert_eq!(dx.abs(), dy.abs(), "{entry:?} is no 45° entry");
                assert_ne!(dx, 0);
            }
            assert!(!entry.member.is_empty());
        }
        for (a, b) in &bus.wires {
            for w in &sheet.wires {
                let both = |f: fn(&Point2) -> i64, g: fn(&Point2) -> i64| {
                    let line = f(a);
                    f(b) == line
                        && f(&w.from) == line
                        && f(&w.to) == line
                        && g(a).min(g(b)) < g(&w.from).max(g(&w.to))
                        && g(&w.from).min(g(&w.to)) < g(a).max(g(b))
                };
                let along = both(|p| p.x.0, |p| p.y.0) || both(|p| p.y.0, |p| p.x.0);
                assert!(!along, "{} runs along the bus {}", w.net, bus.port);
            }
        }
    }
    let pieces = sheet.pieces();
    for piece in &pieces {
        let several = pieces.iter().filter(|o| o.net == piece.net).count() > 1;
        assert!(!several || !piece.labels.is_empty(), "{piece:?} has no label");
    }
}

/// The strokes three wires wide.
fn thick(sheet: &Schematic) -> usize {
    let wire = sheet.scene.layers[&layers::WIRES]
        .items
        .iter()
        .chain(&sheet.scene.layers[&layers::PINS].items);
    let width = |item: &zap_scene::Item| match &item.shape {
        zap_scene::Shape::Polyline(l) if item.style.cutout.is_none() => Some(l.width.0),
        _ => None,
    };
    let widths: Vec<i64> = wire.filter_map(width).collect();
    let thin = *widths.iter().min().unwrap();
    widths.iter().filter(|w| **w == 3 * thin).count()
}

#[test]
fn an_i2c_and_a_usb_connection_are_arranged_as_buses() {
    let e = design(MAIN, None);
    let sheet = draw("arranged", &e, &Path::root());
    check(&sheet);
    let i2c = bus(&sheet, &["sda", "scl"]);
    // A comb at each part, and an entry for each pull-up.
    let at = |port: &str| {
        let pins = i2c.entries.iter().filter_map(|e| e.pin.as_ref());
        pins.filter(|pin| pin.starts_with(&p(port))).count()
    };
    assert_eq!((at("mcu.i2c"), at("sensor.i2c")), (2, 2));
    assert_eq!(
        i2c.entries.iter().filter(|e| e.pin.is_none()).count(),
        2,
        "{i2c:#?}"
    );
    assert!(length(i2c) > 0);
    // The members are drawn by the bus alone: no wire runs from part to part.
    for net in i2c.members.iter().map(|m| &m.1) {
        assert!(sheet.labels.iter().all(|l| &l.net != net), "{net} is labelled");
    }

    // The block has one pin for its USB port, whatever it carries; the ESD array joins the data lines.
    let usb = bus(&sheet, &["d.p", "d.n"]);
    let plug = sheet.symbols.iter().find(|s| s.instance == p("plug")).unwrap();
    let pins: Vec<(String, bool)> = plug
        .pins
        .iter()
        .map(|pin| (pin.path.to_string(), pin.bus))
        .collect();
    assert_eq!(pins, [("plug.usb".to_owned(), true)]);
    let tapped: BTreeSet<&str> = usb
        .entries
        .iter()
        .filter(|e| e.pin.is_none())
        .map(|e| e.member.as_str())
        .collect();
    assert!(tapped.contains("d.p") && tapped.contains("d.n"), "{tapped:?}");
    assert!(thick(&sheet) >= 6);

    // Inside the block the port is one pin of the tab, taken apart beside it.
    let inside = draw("plug", &e, &p("plug"));
    check(&inside);
    let port = inside.buses.iter().find(|b| b.port == p("plug.usb")).unwrap();
    assert_eq!(port.entries.len(), 4);
}

/// The same connections along wires a person drew: the lines pass the points stated.
#[test]
fn an_i2c_and_a_usb_connection_are_drawn_by_hand() {
    let places = "\
place(mcu, at: (100mm, 100mm))
place(sensor, at: (200mm, 100mm))
place(plug, at: (30.48mm, 160.02mm))
";
    let e = design(MAIN, Some(places));
    let sheet = draw("placed", &e, &Path::root());
    check(&sheet);
    let end = |port: &str| {
        let pins = sheet.symbols.iter().flat_map(|s| &s.pins);
        pins.filter(|pin| pin.path == p(port))
            .map(|pin| pin.at)
            .next()
            .unwrap()
    };
    let mm = |v: i64| format!("{}mm", v as f64 / 1e6);
    // Down below both parts, clear of the pins of the controller, and up again; and over the top from the plug.
    let low = -20_320_000 + 5 * 2_540_000;
    let (a, b) = (end("mcu.i2c"), end("sensor.i2c"));
    let high = 200_660_000;
    let (c, d) = (end("plug.usb"), end("mcu.usb"));
    let wires = format!(
        "{places}wire(mcu.i2c, sensor.i2c, via: [({}, {}), ({}, {})])\nwire(plug.usb, mcu.usb, via: [({}, {}), ({}, {})])\n",
        mm(a.x.0 + 4 * 2_540_000),
        mm(low),
        mm(b.x.0 - 2 * 2_540_000),
        mm(low),
        mm(c.x.0),
        mm(high),
        mm(d.x.0),
        mm(high),
    );
    let e = design(MAIN, Some(&wires));
    let sheet = draw("by-hand", &e, &Path::root());
    check(&sheet);
    let passes = |bus: &Bus, y: i64| {
        let level = bus
            .wires
            .iter()
            .any(|(a, b)| a.y == b.y && (a.y.0 - y).abs() <= 1_270_000 && a.x != b.x);
        assert!(level, "{} does not pass {y}: {:?}", bus.port, bus.wires);
    };
    passes(bus(&sheet, &["sda", "scl"]), low);
    passes(bus(&sheet, &["d.p", "d.n"]), high);
}

/// Power ports have a rail symbol at each pin, unless a person draws the line between two of them.
#[test]
fn a_power_port_is_a_bus_where_a_person_draws_one() {
    let main = "\
use std::iface::Power
use std::electrical::*

component Part() { port pwr: Power }
module Stage() {
  port rail: Power
  let part = Part() { pwr: rail }
}
module Main() {
  let a = Stage()
  let b = Stage()
  connect a.rail, b.rail
}
";
    let e = design(main, None);
    let sheet = draw("power", &e, &Path::root());
    check(&sheet);
    assert!(sheet.buses.is_empty(), "{:#?}", sheet.buses);
    assert_eq!(sheet.labels.len(), 4, "{:#?}", sheet.labels);

    let e = design(main, Some("wire(a.rail, to: b.rail)\n"));
    let sheet = draw("power-by-hand", &e, &Path::root());
    check(&sheet);
    let [rail] = sheet.buses.as_slice() else {
        panic!("{:#?}", sheet.buses);
    };
    let members: Vec<&str> = rail.members.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(members, ["gnd", "vcc"]);
    assert!(length(rail) > 0);
}

#[test]
fn a_bus_goes_through_the_point_stated() {
    let main = "\
use std::iface::I2C

component Part() { port i2c: I2C }
module Main() {
  let a = Part()
  let b = Part()
  connect a.i2c, b.i2c
}
";
    let drawing = "\
place(a, at: (0mm, 0mm))
place(b, at: (100mm, 0mm))
wire(a.i2c, to: b.i2c, via: [(50.8mm, 50.8mm)])
";
    passes_the_stated_point("by-hand-point", &design(main, Some(drawing)));
}

/// The wire from `a.i2c` to `b.i2c` is one, and its bus goes up to the point stated at 50.8 mm.
fn passes_the_stated_point(name: &str, e: &Elaborated) {
    let wire = &e.schematic.wires[0];
    assert_eq!((&wire.from, &wire.to), (&p("a.i2c"), &p("b.i2c")));
    let sheet = draw(name, e, &Path::root());
    check(&sheet);
    let i2c = bus(&sheet, &["sda", "scl"]);
    let high = i2c.wires.iter().flat_map(|w| [w.0.y.0, w.1.y.0]).max().unwrap();
    assert_eq!(high, 50_800_000);
}

/// A bus drawn on the canvas is written as a wire between the interface ports.
#[test]
fn a_drawn_bus_is_written_as_one_wire() {
    use zap_protocol::op::Operation;
    let main = "use std::iface::I2C\n\ncomponent Part() { port i2c: I2C }\nboard Main() {\n  let a = Part()\n  let b = Part()\n}\n";
    let before = designs::project(&[("main.zap", main)]);
    let ops = [
        Operation::Connect {
            a: "a.i2c".to_owned(),
            b: "b.i2c".to_owned(),
            in_component: Some("Main".to_owned()),
        },
        Operation::SetWire {
            in_component: Some("Main".to_owned()),
            a: "a.i2c".to_owned(),
            b: "b.i2c".to_owned(),
            via_nm: vec![(25_400_000, 0), (25_400_000, 12_700_000)],
        },
    ];
    let edits = zap_session::ops::apply_transaction(&before, &ops)
        .unwrap_or_else(|d| panic!("{} {}", d.code.as_str(), d.message));
    let after = before.with_edits(&edits).unwrap();
    let text = |file: &str| {
        let path = zap_base::world::VPath::new(file).unwrap();
        after.text(&path).unwrap_or_default().to_owned()
    };
    assert!(
        text("main.zap").contains("connect a.i2c, b.i2c"),
        "{}",
        text("main.zap")
    );
    assert!(
        text("main.sch.zap").contains("wire(a.i2c, to: b.i2c, via: ["),
        "{}",
        text("main.sch.zap")
    );
}
