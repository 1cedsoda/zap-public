//! Synthetic designs as text, of any size: the input of the benchmark and of the tests that compare an
//! incremental build with a fresh one.
//!
//! `Main` puts block instances (`g0`, `g1`, ..) on one 3.3 V rail and one I2C bus, cycling through the block modules. A
//! block has a keyed collection of LED channels, a sensor on the bus behind an RC filter, a charlieplexed matrix made in
//! code mode, relations and three asserts that hold. Every part is placed by a layout file. Each kind of patch reaches
//! into the blocks: a derived module, a default, an override in every fourth block, a transform that changes the
//! capacitors and one that adds one beside each sensor.

/// U+03A9, the spelling of the ohm unit in std (written as an escape so no editor changes it).
const OHM: &str = "\u{3a9}";
/// U+00B1, the tolerance operator.
const PM: &str = "\u{b1}";
/// Lines of every charlieplexed matrix.
const PINS: usize = 3;

/// Millimeters between the blocks of a design.
const CELL: usize = 40;
/// How large a design is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Block instances in `Main`.
    pub blocks: usize,
    /// Block modules (`group_<k>.zap`), at most one per block.
    pub files: usize,
    /// LED channels per block.
    pub channels: usize,
}

impl Shape {
    /// The instances of the design without the root: every block, module, part, `gen` LED and transformed sensor.
    pub fn instances(&self) -> usize {
        self.blocks * (4 * self.channels + 17) + 3
    }

    /// The width and height of the board, in millimeters.
    pub fn board(&self) -> (usize, usize) {
        let columns = self.blocks.isqrt().max(1);
        let rows = self.blocks.div_ceil(columns);
        (columns * CELL + 10, rows * CELL + 20)
    }
    /// The block modules there are: every one is used.
    pub fn modules(&self) -> usize {
        self.files.clamp(1, self.blocks.max(1))
    }
}

/// The files of a design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Design {
    /// (path, text) of every file, without std.
    pub files: Vec<(String, String)>,
    pub root: &'static str,
    /// One file with the value of one capacitor changed: (path, new text).
    pub edit: (String, String),
}

/// The design of `shape`; equal shapes give equal texts.
pub fn blocks(shape: &Shape) -> Design {
    let mut files = vec![
        ("main.zap".to_owned(), main(shape)),
        ("main.pcb.zap".to_owned(), main_layout(shape)),
        ("parts.zap".to_owned(), fill(PARTS)),
    ];
    for k in 0..shape.modules() {
        files.push((format!("group_{k}.zap"), group(shape, k)));
        files.push((format!("group_{k}.pcb.zap"), group_layout(shape)));
    }
    files.sort();
    let edited = group(shape, 0).replacen(
        "let c_dec = Capacitor(value: 100nF",
        "let c_dec = Capacitor(value: 220nF",
        1,
    );
    Design {
        files,
        root: "main.zap",
        edit: ("group_0.zap".to_owned(), edited),
    }
}

fn fill(template: &str) -> String {
    template.replace("@PM@", PM).replace("@OHM@", OHM)
}

const PARTS: &str = "\
use std::units::*
use std::electrical::Net
use std::iface::{Power, I2C}
use std::passive::{Resistor, Capacitor, Led, LedColor}

/// One indicator LED with its series resistor, sized from the rail voltage, and a decoupling capacitor.
module Channel(color: LedColor = Red, i_led: Current = 2mA @PM@ 10%) {
  port rail: Power

  let led = Led(color: color) { cathode: rail.gnd }
  let r = Resistor(value: (rail.voltage - led.v_f) / i_led) { a: rail.vcc, b: led.anode }
  let c = Capacitor(value: 100nF @PM@ 10%) { a: rail.vcc, b: rail.gnd }
}

/// A first-order RC low-pass: tau is 142.56us .. 177.76us with the defaults.
module LowPass(r_val: Resistance = 1.6k@OHM@ @PM@ 1%, c_val: Capacitance = 100nF @PM@ 10%) {
  port input: Net
  port output: Net
  port gnd: Net

  let r = Resistor(value: r_val) { a: input, b: output }
  let c = Capacitor(value: c_val) { a: output, b: gnd }
}

/// The low-pass with a tighter capacitor that stands more voltage.
module FineLowPass = LowPass with { c_val: 100nF @PM@ 5%, c.v_rated: 25V }
/// `pins` lines drive `pins * (pins - 1)` LEDs, created in code mode.
module Charlieplex(pins: Int = 3, color: LedColor = Red) {
  port drive: [Net; pins]

  gen {
    for a in 0..pins, b in 0..pins where a != b {
      let led[a, b] = Led(color: color) { anode: drive[a], cathode: drive[b] }
    }
  }
}

/// A temperature sensor in standard mode.
component Sensor() {
  port pwr: Power { voltage: 1.4V .. 3.6V }
  port i2c: I2C { speed: <= 100kHz }
  port addr: Net
}

/// A microcontroller with the two pins used for I2C.
component Mcu() {
  port pwr: Power { voltage: 1.8V .. 3.6V }
  port pb6: Net
  port pb7: Net
}
";

const GROUP: &str = "\
use std::units::*
use std::electrical::Net
use std::iface::{Power, I2C}
use std::passive::{Resistor, Capacitor, LedColor}
use ./parts::{Channel, Charlieplex, FineLowPass, Sensor}

/// Block @K@: indicator channels keyed by name, a sensor on the shared bus with an RC filter on its address pin, and a
/// charlieplexed status matrix.
module Group@K@(n_ch: Int = @N@, i_led: Current = 2mA @PM@ 10%) {
  port pwr: Power
  port i2c: I2C
  out v_sense: Voltage

  let chan: {[@KEYS@]: Channel} = Channel(color: @COLOR@, i_led: i_led) { rail: pwr }
  let lp = FineLowPass() { input: pwr.vcc, gnd: pwr.gnd }
  let sensor = Sensor() { pwr: pwr, i2c: i2c, addr: lp.output }
  let matrix = Charlieplex(pins: @PINS@, color: @COLOR@)
  let r_mx: [Resistor; @PINS@] = Resistor(value: 330@OHM@ @PM@ 5%) { a: pwr.vcc }
  connect r_mx.b, matrix.drive
  let c_dec = Capacitor(value: 100nF @PM@ 10%) { a: pwr.vcc, b: pwr.gnd }

  v_sense = pwr.voltage
  let tau = lp.r_val * lp.c_val
  assert tau in 140us .. 180us
  assert v_sense <= 3.6V
  assert n_ch * i_led <= pwr.current_max
}
";

fn group(shape: &Shape, k: usize) -> String {
    let keys: Vec<String> = (0..shape.channels).map(|j| format!("\"c{j}\"")).collect();
    // Red and orange LEDs drop at most 2.3 V, which leaves headroom for the series resistor on 3.3 V.
    let color = if k.is_multiple_of(2) { "Red" } else { "Orange" };
    fill(GROUP)
        .replace("@K@", &k.to_string())
        .replace("@N@", &shape.channels.to_string())
        .replace("@KEYS@", &keys.join(", "))
        .replace("@COLOR@", color)
        .replace("@PINS@", &PINS.to_string())
}

fn group_layout(shape: &Shape) -> String {
    let mut out = String::new();
    for j in 0..shape.channels {
        out.push_str(&format!("place(chan[\"c{j}\"], at: (0mm, {}mm))\n", j * 3));
    }
    out.push_str("place(lp, at: (10mm, 0mm))\nplace(sensor, at: (10mm, 5mm))\n");
    out.push_str("place(c_dec, at: (10mm, 10mm), rot: 90deg)\nplace(matrix, at: (18mm, 0mm))\n");
    for i in 0..PINS {
        out.push_str(&format!("place(r_mx[{i}], at: ({}mm, 12mm))\n", 18 + i * 3));
    }
    out
}

const PATCHES: &str = "
  default Resistor(v_rated: 25V)
  transform Capacitor where value >= 1nF: (c) => c with { esr: <= 100m@OHM@ }
  transform Sensor: (s) => { s; let c = Capacitor(value: 100nF) { a: s.pwr.vcc, b: s.pwr.gnd } }
";

/// The design of `shape` as a finished board: the circuit of [`blocks`] with packages on its parts and an outline, on two
/// copper layers with ground poured on both. Every channel has three stated tracks of [`SEGMENTS`] segments together, one
/// of them through two vias. With 132 blocks of 8 channels that is about 5,000 parts and 50,000 segments.
pub fn routed(shape: &Shape) -> Design {
    let mut design = blocks(shape);
    for (path, text) in &mut design.files {
        if path == "main.zap" {
            *text = text
                .replacen("module Main()", "board Main()", 1)
                .replacen(
                    "use ./parts",
                    "use std::package::*\nuse std::passive::Led\nuse ./parts",
                    1,
                )
                .replacen(PATCHES_START, PACKAGES, 1)
                .replacen(SENSOR_PATCH, "\n", 1);
        } else if path == "main.pcb.zap" {
            *text = routed_main(shape);
        } else if path.ends_with(".pcb.zap") {
            *text = routed_group(shape);
        }
    }
    design
}

/// The segments of the tracks of one channel in [`routed`].
pub const SEGMENTS: usize = 3 * (2 * LANES + 1) + 2;
/// The lanes of every meander.
const LANES: usize = 7;

const PATCHES_START: &str = "\n  default Resistor(";
/// The capacitor it adds has no name a layout could place.
const SENSOR_PATCH: &str =
    "\n  transform Sensor: (s) => { s; let c = Capacitor(value: 100nF) { a: s.pwr.vcc, b: s.pwr.gnd } }\n";
const PACKAGES: &str = "
  default Resistor(package: Chip(I0603))
  default Capacitor(package: ChipCap(I0603))
  default Led(package: Chip(I0603))
  default Resistor(";

/// Micrometers as text.
fn mm(um: i64) -> String {
    let sign = if um < 0 { "-" } else { "" };
    format!("{sign}{}.{:03}mm", um.abs() / 1000, um.abs() % 1000)
}

/// Nodes of a meander about `x` (in micrometers) from `y` in lanes `pitch` apart.
fn meander(x: i64, y: i64, pitch: i64) -> String {
    let mut out = String::new();
    for lane in 0..LANES {
        let y = y - pitch * i64::try_from(lane).unwrap_or(0);
        let ends = if lane.is_multiple_of(2) {
            [1600, -1600]
        } else {
            [-1600, 1600]
        };
        for (k, end) in ends.into_iter().enumerate() {
            out.push_str(&format!(
                "  node(id: \"n{lane}_{k}\", at: ({}, {})),\n",
                mm(x + end),
                mm(y)
            ));
        }
    }
    out
}

fn routed_group(shape: &Shape) -> String {
    let mut out = String::from("use std::layers::*\n");
    for j in 0..shape.channels {
        let x = 4_000 + 4_400 * i64::try_from(j).unwrap_or(0);
        out.push_str(&format!("place(chan[\"c{j}\"], at: ({}, 0mm))\n", mm(x)));
        for (part, y) in [("led", 0), ("r", 4), ("c", 8)] {
            out.push_str(&format!("place(chan[\"c{j}\"].{part}, at: (0mm, {y}mm))\n"));
        }
        out.push_str(&format!(
            "let sig_{j} = track([chan[\"c{j}\"].r.b, chan[\"c{j}\"].led.anode], width: 0.15mm, path: [\n{}])\n",
            meander(x, 3_200, 400)
        ));
        out.push_str(&format!(
            "let vcc_{j} = track([chan[\"c{j}\"].c.a, chan[\"c{j}\"].r.a], width: 0.2mm, path: [\n{}])\n",
            meander(x, 7_200, 400)
        ));
        out.push_str(&format!(
            "let gnd_{j} = track([chan[\"c{j}\"].c.b, chan[\"c{j}\"].led.cathode], width: 0.2mm, path: [\n  \
             via(id: \"down\", at: ({}, 9.2mm), span: (top, bottom)),\n{}  \
             via(id: \"up\", at: ({}, -1.2mm), span: (bottom, top)),\n])\n",
            mm(x + 800),
            meander(x, 7_600, 1_200),
            mm(x - 800)
        ));
    }
    out.push_str("place(lp, at: (4mm, 16mm))\nplace(lp.r, at: (0mm, 0mm))\nplace(lp.c, at: (0mm, 3mm))\n");
    out.push_str("place(sensor, at: (14mm, 18mm))\nplace(c_dec, at: (20mm, 16mm), rot: 90deg)\n");
    out.push_str("place(matrix, at: (24mm, 16mm))\n");
    for a in 0..PINS {
        for (row, b) in (0..PINS).filter(|b| *b != a).enumerate() {
            out.push_str(&format!(
                "place(matrix.led[{a}, {b}], at: ({}mm, {}mm))\n",
                a * 4,
                row * 3
            ));
        }
    }
    for i in 0..PINS {
        out.push_str(&format!("place(r_mx[{i}], at: ({}mm, 26mm))\n", 24 + i * 4));
    }
    out
}

fn routed_main(shape: &Shape) -> String {
    let (w, h) = shape.board();
    let area = format!("rect({w}mm, {h}mm, at: ({}mm, {}mm))", w / 2, h / 2);
    let mut out = format!("use std::units::*\nuse std::layers::*\n\nboard_outline({area})\n");
    out.push_str("zone(pwr.gnd, on: top, clearance: 0.2mm)\nzone(pwr.gnd, on: bottom, clearance: 0.2mm)\n");
    out.push_str(&main_layout(shape));
    out
}
fn main(shape: &Shape) -> String {
    let mut out = String::from(
        "use std::units::*\nuse std::electrical::Net\nuse std::iface::{Power, I2C}\nuse std::passive::{Resistor, Capacitor}\n\
         use ./parts::{Mcu, Sensor}\n",
    );
    let modules = shape.modules();
    for k in 0..modules {
        out.push_str(&format!("use ./group_{k}::Group{k}\n"));
    }
    out.push_str(&fill(
        "
/// The synthetic board: every block on one 3.3 V rail and one I2C bus.
module Main() {
  port pwr: Power
  pwr.voltage = 3.3V @PM@ 5%
  pwr.current_max = 2A

  let mcu = Mcu() { pwr: pwr }
  let bus = I2C { sda: mcu.pb7, scl: mcu.pb6, speed: 100kHz }
  let r_sda = Resistor(value: 4.7k@OHM@ @PM@ 5%) { a: pwr.vcc, b: bus.sda }
  let r_scl = Resistor(value: 4.7k@OHM@ @PM@ 5%) { a: pwr.vcc, b: bus.scl }

",
    ));
    for i in 0..shape.blocks {
        out.push_str(&format!(
            "  let g{i} = Group{}() {{ pwr: pwr, i2c: bus }}\n",
            i % modules
        ));
    }
    out.push_str(&fill(PATCHES));
    for i in (0..shape.blocks).step_by(4) {
        out.push_str(&format!("  override g{i}.c_dec {{ v_rated: 50V }}\n"));
    }
    out.push_str("}\n");
    out
}

fn main_layout(shape: &Shape) -> String {
    let columns = shape.blocks.isqrt().max(1);
    let mut out = String::from("place(mcu, at: (5mm, 5mm))\n");
    out.push_str("place(r_sda, at: (15mm, 5mm), rot: 90deg)\nplace(r_scl, at: (18mm, 5mm), rot: 90deg)\n");
    for i in 0..shape.blocks {
        let (x, y) = (5 + i % columns * CELL, 15 + i / columns * CELL);
        out.push_str(&format!("place(g{i}, at: ({x}mm, {y}mm))\n"));
    }
    out
}
