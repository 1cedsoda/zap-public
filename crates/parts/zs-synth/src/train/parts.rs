//! Invented parts of the 48 categories of `data/truth/taxonomy.toml`: terminals, limits, dimensions, and the drawings and tables only they have.

mod catalogue;
mod chips;
mod data;
mod hardware;
mod logic_arrays;
mod power;
mod variants;
use super::style::Slot;
use super::tables::*;
use super::words::{self, Entry, T};
use crate::doc::{At, PinFigure, c, dim_cell, f, pin_figure, symbol_id, with};
use crate::facts::{Amount, Column, Contacts, Mechanical, More, Position, Stated};
use crate::names;
use crate::package::{
    self, Dim, Letters, Package, Shape, Want, around, exact, letters, limits as span, round,
};
use crate::part::{Kind, Order, Part, Pin, ROWS, Signal, Variant, ports};
use crate::rng::Rng;
use data::{Form, col, contacts, measured, rated};
use serde_json::{Value, json};
use zs_identity::Family;

/// The categories of `data/truth/taxonomy.toml` and how many training sheets show one.
pub const CLASSES: &[(&str, usize)] = &[
    ("resistor_chip", 65),
    ("resistor_power_shunt_tht", 60),
    ("resistor_network", 60),
    ("thermistor_varistor", 60),
    ("capacitor_electrolytic_polymer_tantalum", 65),
    ("capacitor_film_supercap", 60),
    ("transformer_choke", 60),
    ("fuse_ptc", 60),
    ("tvs_esd_gdt", 65),
    ("potentiometer_trimmer", 60),
    ("filter_rf_passive_antenna", 60),
    ("power_module", 55),
    ("module_wireless_gnss", 65),
    ("connector_interface", 70),
    ("buzzer_speaker_microphone_motor", 65),
    ("battery_holder_fuse_holder", 60),
    ("fastener_spacer_insert", 70),
    ("heatsink_shield_enclosure_clip", 70),
    ("capacitor_ceramic", 65),
    ("inductor_ferrite", 65),
    ("crystal_resonator_oscillator", 60),
    ("diode_rectifier_zener", 60),
    ("bipolar", 55),
    ("mosfet_jfet", 65),
    ("igbt_thyristor_wide_bandgap", 60),
    ("led_display", 65),
    ("optocoupler_photo", 60),
    ("logic", 60),
    ("amplifier_comparator_reference", 65),
    ("converter_adc_dac", 60),
    ("regulator_linear", 60),
    ("converter_switching_battery", 70),
    ("driver_motor_gate_led", 60),
    ("interface_isolator_switch", 65),
    ("timer_clock", 55),
    ("memory_flash_eeprom_sram", 65),
    ("memory_dram_managed", 50),
    ("microcontroller_small", 70),
    ("microcontroller_large", 70),
    ("processor_dsp", 50),
    ("fpga_cpld", 50),
    ("rf_wireless_ic", 60),
    ("sensor", 70),
    ("audio_video", 55),
    ("module_dcdc_acdc", 65),
    ("connector_board_wire", 80),
    ("switch_button_encoder", 70),
    ("relay_contactor", 65),
];

/// Parts with registers, whose sheets may run to a hundred pages.
pub fn digital(class: &str) -> bool {
    matches!(
        class,
        "microcontroller_small"
            | "microcontroller_large"
            | "processor_dsp"
            | "fpga_cpld"
            | "memory_flash_eeprom_sram"
            | "memory_dram_managed"
            | "converter_adc_dac"
            | "converter_switching_battery"
            | "driver_motor_gate_led"
            | "interface_isolator_switch"
            | "timer_clock"
            | "rf_wireless_ic"
            | "sensor"
            | "audio_video"
    )
}

/// Parts of which one can say that they start, switch off or need a bypass capacitor.
pub fn circuitry(class: &str) -> bool {
    digital(class)
        || matches!(
            class,
            "logic"
                | "amplifier_comparator_reference"
                | "regulator_linear"
                | "module_dcdc_acdc"
                | "module_wireless_gnss"
        )
}

/// Read from the drawing: a wire or a pin through the board is longer than any foot.
fn long_leads(p: &Package) -> bool {
    p.dims
        .iter()
        .any(|d| d.meaning == "lead_length" && d.nom.or(d.max).is_some_and(|x| x > 2.2))
}
pub fn mount(part: &Part) -> Mount {
    let Some(v) = part.variants.first().filter(|v| !v.pins.is_empty()) else {
        return Mount::Bare;
    };
    if long_leads(&v.package) {
        Mount::Leaded
    } else {
        Mount::Surface
    }
}
pub use data::mechanical_rows;
pub struct Group {
    pub slot: Slot,
    /// A cell: it may hold the fact of a package's name.
    pub title: Value,
    pub items: Vec<Value>,
    pub landscape: bool,
}

impl Group {
    pub fn new(slot: Slot, title: Value, items: Vec<Value>) -> Group {
        Group {
            slot,
            title,
            items,
            landscape: false,
        }
    }
}

pub struct Made {
    pub part: Part,
    pub title: T,
    pub rows: Rows,
    pub groups: Vec<Group>,
    /// The number asked for.
    pub number: String,
    /// Ordering rows that leave out what the sheet does not say.
    pub loose: bool,
    pub more: crate::facts::More,
}

const ABS: &str = "abs_max";
const REC: &str = "recommended";
const GUA: &str = "guaranteed";
const N: Option<f64> = None;

fn title(ctx: &mut Ctx, class: &str) -> T {
    let all = words::TITLES
        .iter()
        .find(|t| t.0 == class)
        .expect("a title per class")
        .1;
    *ctx.rng.pick(all)
}

fn scheme(ctx: &mut Ctx) -> Letters {
    *ctx.rng
        .pick(&[Letters::Jedec, Letters::Jedec, Letters::Alphabet, Letters::Span])
}

pub fn make(ctx: &mut Ctx, class: &'static str) -> Made {
    match class {
        "logic"
        | "amplifier_comparator_reference"
        | "converter_adc_dac"
        | "regulator_linear"
        | "converter_switching_battery"
        | "driver_motor_gate_led"
        | "interface_isolator_switch"
        | "timer_clock"
        | "memory_dram_managed"
        | "rf_wireless_ic"
        | "sensor"
        | "audio_video" => chips::make(ctx, class),
        "fpga_cpld" => logic_arrays::fpga(ctx),
        "potentiometer_trimmer" => hardware::trimmer(ctx),
        "filter_rf_passive_antenna" => hardware::filter(ctx),
        "power_module" => hardware::power_module(ctx),
        "module_wireless_gnss" => hardware::wireless(ctx),
        "connector_interface" => hardware::socket(ctx),
        "buzzer_speaker_microphone_motor" if ctx.flip(0.2) => variants::speaker(ctx),
        "buzzer_speaker_microphone_motor" => hardware::sounder(ctx),
        "battery_holder_fuse_holder" => hardware::holder(ctx),
        "fastener_spacer_insert" => hardware::fastener(ctx),
        "heatsink_shield_enclosure_clip" => hardware::heatsink(ctx),
        "resistor_power_shunt_tht" => catalogue::power_resistor(ctx),
        "resistor_network" => catalogue::network(ctx),
        "thermistor_varistor" => catalogue::thermistor(ctx),
        "capacitor_electrolytic_polymer_tantalum" => catalogue::electrolytic(ctx),
        "capacitor_film_supercap" => catalogue::film(ctx),
        "transformer_choke" => catalogue::transformer(ctx),
        "fuse_ptc" => catalogue::fuse(ctx),
        "tvs_esd_gdt" => catalogue::suppressor(ctx),
        "igbt_thyristor_wide_bandgap" => power::igbt_thyristor(ctx),
        "mosfet_jfet" if ctx.flip(0.25) => power::jfet(ctx),
        "memory_flash_eeprom_sram" if ctx.flip(0.3) => chips::make(ctx, class),
        "memory_flash_eeprom_sram" => memory(ctx),
        "microcontroller_small" => alt(ctx, 32, 64),
        "microcontroller_large" if ctx.flip(0.35) => large(ctx),
        "microcontroller_large" => alt(ctx, 100, 144),
        "processor_dsp" => large(ctx),
        "mosfet_jfet" => {
            let dual = ctx.flip(0.35);
            transistor(ctx, dual, true)
        }
        "bipolar" => transistor(ctx, false, false),
        "diode_rectifier_zener" => match ctx.rng.below(10) {
            0..5 => diode(ctx),
            5..8 => variants::zener(ctx),
            _ => variants::bridge(ctx),
        },
        "led_display" if ctx.flip(0.3) => variants::digit(ctx),
        "led_display" => led(ctx),
        "optocoupler_photo" if ctx.flip(0.35) => variants::detector(ctx),
        "optocoupler_photo" => opto(ctx),
        "resistor_chip" => chip(ctx, true),
        "capacitor_ceramic" => chip(ctx, false),
        "inductor_ferrite" => inductor(ctx),
        "crystal_resonator_oscillator" if ctx.flip(0.4) => variants::oscillator(ctx),
        "crystal_resonator_oscillator" => crystal(ctx),
        "connector_board_wire" => connector(ctx),
        "relay_contactor" => relay(ctx),
        "switch_button_encoder" => match ctx.rng.below(10) {
            0..6 => switch(ctx),
            6..8 => variants::dip(ctx),
            _ => variants::encoder(ctx),
        },
        "module_dcdc_acdc" => module(ctx),
        other => unreachable!("no class {other}"),
    }
}

// --- Signals -----------------------------------------------------------------------------------------------------

fn entry(ctx: &mut Ctx, e: &Entry, channel: Option<usize>) -> Signal {
    let raw = channel.map_or(e.name.to_owned(), |n| e.name.replace('#', &n.to_string()));
    ctx.signal(&raw, e.kind, &e.text)
}

fn numbered(ctx: &mut Ctx, p: &Package, v: Vec<Signal>) -> Vec<Pin> {
    let n = v.len();
    let columns = v[0].alts.len();
    let mut pins: Vec<Pin> = v
        .into_iter()
        .enumerate()
        .map(|(i, signal)| Pin {
            number: if p.shape == Shape::Ball {
                let nx = p.grid.0 as usize;
                format!("{}{}", ROWS[i / nx], i % nx + 1)
            } else {
                (i + 1).to_string()
            },
            signal,
        })
        .collect();
    if p.ep.is_some() {
        let mut signal = ctx.signal("PAD", Kind::Ground, &words::PAD_TEXT);
        signal.name = ctx.one(&words::PAD_NAME);
        signal.alts = vec![String::new(); columns];
        let number = if ctx.flip(0.4) {
            (n + 1).to_string()
        } else {
            "EP".into()
        };
        pins.push(Pin { number, signal });
    }
    pins
}

/// The same signals on a package with another count, turned.
fn elsewhere(ctx: &mut Ctx, base: &[Signal], n: usize) -> Vec<Signal> {
    let naming = ctx.naming();
    let mut v = crate::part::rearrange(&mut ctx.rng, &naming, base, n);
    let text = ctx.signal("NC", Kind::None, &words::NOT_CONNECTED).text;
    for s in v.iter_mut().filter(|s| s.kind == Kind::None) {
        s.text = text.clone();
    }
    v
}

fn variants(ctx: &mut Ctx, packages: Vec<Package>, base: Vec<Signal>) -> Vec<Variant> {
    packages
        .into_iter()
        .enumerate()
        .map(|(i, package)| {
            let n = package.terminals as usize;
            let own = if i == 0 && n == base.len() {
                base.clone()
            } else {
                elsewhere(ctx, &base, n)
            };
            Variant {
                pins: numbered(ctx, &package, own),
                package,
            }
        })
        .collect()
}

/// In which of [`words::PACKINGS`] a package comes: no balls in a tube, no TO-247 on a reel.
fn packings(p: &Package) -> &'static [usize] {
    if long_leads(p) {
        return &[2, 4];
    }
    match p.shape {
        Shape::Ball | Shape::Quad => &[0, 1, 3],
        Shape::Transistor | Shape::Diode => &[0, 1],
        Shape::Module => &[0, 3],
        Shape::Dual | Shape::Free => &[0, 1, 2, 3],
    }
}

fn part(ctx: &mut Ctx, class: &'static str, variants: Vec<Variant>, rows: &Rows) -> (Part, Vec<T>) {
    let number = names::part_number(&mut ctx.rng, ctx.maker);
    let dash = *ctx.rng.pick(&["", "-", "/", "-"]);
    let mut codes = ["KX", "TV", "WJ", "QZ", "HB", "NU", "FY", "GD", "LV", "MR"];
    ctx.rng.shuffle(&mut codes);
    let (mut orders, mut packing) = (Vec::new(), Vec::new());
    for (i, code) in codes.iter().enumerate().take(variants.len()) {
        let ways = packings(&variants[i].package);
        let from = ctx.rng.below(ways.len());
        for k in 0..ctx.rng.range(1, 2) as usize {
            let way = ways[(from + k) % ways.len()];
            let t = words::PACKINGS[way];
            orders.push(Order {
                number: format!("{number}{code}{dash}{}", ["R", "L", "T", "Y", "B"][way]),
                variant: i,
                packing: ctx.one(&t),
                foreign: false,
            });
            packing.push(t);
        }
    }
    (
        Part {
            number,
            title: String::new(),
            variants,
            ratings: rows.list.clone(),
            orders,
            class,
        },
        packing,
    )
}

fn whole(
    ctx: &mut Ctx,
    class: &'static str,
    title: T,
    vs: Vec<Variant>,
    rows: Rows,
    groups: Vec<Group>,
) -> Made {
    let (part, packing) = part(ctx, class, vs, &rows);
    let mut groups = groups;
    let number = part.orders[0].number.clone();
    groups.push(Group::new(
        Slot::Order,
        ctx.c(&words::ORDERING),
        vec![orders(ctx, &part, &packing)],
    ));
    Made {
        part,
        title,
        rows,
        groups,
        number,
        loose: false,
        more: Default::default(),
    }
}

/// The pins of the target and of its sister packages: a drawing, a table, or both.
fn pin_groups(ctx: &mut Ctx, vs: &[Variant], drawing: bool, text: bool) -> Vec<Group> {
    let part = Part {
        number: String::new(),
        title: String::new(),
        variants: vs.to_vec(),
        ratings: vec![],
        orders: vec![],
        class: "ic",
    };
    let mut out = Vec::new();
    if drawing {
        let items = (0..vs.len()).map(|v| figure(ctx, &part, v)).collect();
        out.push(Group::new(Slot::Pins, ctx.c(&words::PINOUT), items));
    }
    let n = vs[0].pins.len();
    let all: Vec<usize> = (0..vs.len()).collect();
    let form = match (vs.len(), n) {
        (1, 0..=24) => *ctx.rng.pick(&[
            Pins::Flat,
            Pins::NameFirst,
            Pins::Flat,
            Pins::Prose,
            Pins::Grouped,
        ]),
        (1, _) => *ctx.rng.pick(&[
            Pins::Flat,
            Pins::Grouped,
            Pins::ByName,
            Pins::Sets(if n > 90 { 4 } else { 3 }),
        ]),
        _ => *ctx.rng.pick(&[Pins::Flat, Pins::NameFirst, Pins::ByName]),
    };
    let kinds = ctx.flip(0.65).then(|| *ctx.rng.pick(&[0, 0, 1, 2]));
    let items = pins(ctx, &part, &all, form, kinds, text);
    out.push(Group::new(Slot::Pins, ctx.c(&words::PINS), items));
    out
}

pub fn figure(ctx: &mut Ctx, part: &Part, v: usize) -> Value {
    let var = &part.variants[v];
    let swap = ctx.rng.chance(0.3);
    let mut s = pin_figure(
        &mut ctx.rng,
        v,
        &var.package,
        &var.pins,
        &PinFigure {
            inside: String::new(),
            title: String::new(),
            fig: None,
            frame: ctx.st.frame,
            caption: None,
            numbers: true,
            swap,
            mirror: false,
        },
    );
    s["cap"] = json!({"p": [{"f": format!("pkg:{v}:name"), "t": var.package.printed}, {"t": format!(" – {}", ctx.t(&words::TOP_VIEW))}]});
    s
}

// --- Limits --------------------------------------------------------------------------------------------------------

const TA: &str = "T_{A}";

fn ambient(ctx: &mut Ctx, rows: &mut Rows, tab: Tab) {
    let (a, b) = *ctx.rng.pick(&[
        (-40.0, 85.0),
        (-40.0, 105.0),
        (-40.0, 125.0),
        (-25.0, 85.0),
        (-55.0, 125.0),
        (-20.0, 75.0),
    ]);
    let t = if tab == Tab::Spec {
        words::OPERATING
    } else {
        words::AMBIENT
    };
    rows.add(
        tab,
        "ambient_temperature",
        REC,
        t,
        TA,
        [Some(a), N, Some(b)],
        "°C",
    );
}

fn storage(ctx: &mut Ctx, rows: &mut Rows, tab: Tab) {
    let a = *ctx.rng.pick(&[-65.0, -55.0, -55.0, -40.0]);
    let b = *ctx.rng.pick(&[125.0, 150.0, 150.0, 155.0]);
    rows.add(
        tab,
        "storage_temperature",
        ABS,
        words::STORAGE,
        "T_{stg}",
        [Some(a), N, Some(b)],
        "°C",
    );
}

fn junction(ctx: &mut Ctx, rows: &mut Rows) {
    let t = *ctx.rng.pick(&[125.0, 140.0, 150.0, 150.0, 160.0]);
    rows.add(
        Tab::Abs,
        "junction_temperature",
        ABS,
        words::JUNCTION,
        "T_{J}",
        [N, N, Some(t)],
        "°C",
    );
}

fn solder(ctx: &mut Ctx, rows: &mut Rows) {
    if ctx.flip(0.5) {
        rows.add(
            Tab::Abs,
            "",
            ABS,
            words::SOLDER_TEMPERATURE,
            "T_{L}",
            [N, N, Some(260.0)],
            "°C",
        );
    }
}

fn ic_rows(ctx: &mut Ctx) -> Rows {
    let mut r = Rows::default();
    let abs = *ctx.rng.pick(&[2.2, 2.75, 4.0, 4.3, 4.6, 6.0, 6.3, 6.8, 7.0]);
    let top = round(abs * ctx.rng.between(0.78, 0.9), 1);
    let low = round(top * ctx.rng.between(0.4, 0.75), 1);
    let sym = *ctx.rng.pick(&["V_{DD}", "V_{CC}", "V_{IN}"]);
    r.add(
        Tab::Abs,
        "supply_voltage",
        ABS,
        words::SUPPLY,
        sym,
        [Some(-0.3), N, Some(abs)],
        "V",
    );
    r.add(
        Tab::Abs,
        "",
        ABS,
        words::INPUT,
        "V_{I}",
        [Some(-0.3), N, Some(round(abs - 0.4, 1))],
        "V",
    );
    let p = ctx.rng.range(38, 190) as f64 * 10.0;
    r.add(
        Tab::Abs,
        "",
        ABS,
        words::DISSIPATION,
        "P_{D}",
        [N, N, Some(p)],
        "mW",
    )
    .conditions
    .push(at(TA, 25.0, "°C"));
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    solder(ctx, &mut r);
    r.add(
        Tab::Rec,
        "supply_voltage",
        REC,
        words::SUPPLY,
        sym,
        [Some(low), N, Some(top)],
        "V",
    );
    ambient(ctx, &mut r, Tab::Rec);
    let iq = ctx.rng.range(12, 480) as f64;
    r.add(
        Tab::Char,
        "",
        GUA,
        words::QUIESCENT,
        "I_{Q}",
        [N, Some(iq), Some((iq * 1.7).round())],
        "µA",
    )
    .conditions
    .push(at(sym, top, "V"));
    r.add(
        Tab::Char,
        "",
        GUA,
        words::THRESHOLD_HIGH,
        "V_{IH}",
        [Some(1.4), N, N],
        "V",
    );
    r.add(
        Tab::Char,
        "",
        GUA,
        words::THRESHOLD_LOW,
        "V_{IL}",
        [N, N, Some(0.45)],
        "V",
    );
    r
}

// --- Integrated circuits ---------------------------------------------------------------------------------------------

const BUSES: [(&str, usize, Kind); 14] = [
    ("DQ", 32, Kind::Io),
    ("ADDR", 16, Kind::Out),
    ("GPIO", 64, Kind::Io),
    ("LCD_D", 24, Kind::Out),
    ("ENET_RXD", 4, Kind::In),
    ("ENET_TXD", 4, Kind::Out),
    ("ULPI_D", 8, Kind::Io),
    ("SDIO_D", 8, Kind::Io),
    ("CAM_D", 12, Kind::In),
    ("DQM", 4, Kind::Out),
    ("AIN", 16, Kind::Analog),
    ("PWM", 12, Kind::Out),
    ("UART_TX", 6, Kind::Out),
    ("UART_RX", 6, Kind::In),
];

fn large(ctx: &mut Ctx) -> Made {
    let l = scheme(ctx);
    let ball = ctx.flip(0.5);
    let package = if ball {
        let side = ctx.rng.range(11, 17) as u32;
        package::large_grid(&mut ctx.rng, l, side)
    } else {
        package::from_table(
            &mut ctx.rng,
            &Want {
                family: Family::Qfp,
                min: 120,
                max: 216,
            },
            l,
            false,
        )
    };
    let n = package.terminals as usize;
    let mut v: Vec<Signal> = Vec::new();
    for (raw, k) in [("V_{DD}", 9), ("V_{SS}", 7), ("V_{DDA}", 40), ("V_{IO}", 14)] {
        let e = words::SUPPLIES
            .iter()
            .find(|e| e.name == raw)
            .expect("a supply of the list");
        for _ in 0..(n / k).max(1) {
            v.push(entry(ctx, e, None));
        }
    }
    for s in [
        "!RESET", "XTAL1", "XTAL2", "TCK", "TMS", "TDI", "TDO", "BOOT0", "BOOT1",
    ] {
        v.push(
            ctx.naming()
                .plain(s, if s == "TDO" { Kind::Out } else { Kind::In }, ""),
        );
    }
    'fill: for i in 0..64 {
        for (name, count, kind) in BUSES {
            if v.len() >= n {
                break 'fill;
            }
            if i < count {
                v.push(ctx.naming().plain(&format!("{name}{i}"), kind, ""));
            }
        }
    }
    while v.len() < n {
        let s = ctx.signal("NC", Kind::None, &words::NOT_CONNECTED);
        v.push(Signal {
            text: String::new(),
            ..s
        });
    }
    // Supplies lie scattered, buses in runs.
    v.sort_by(|a, b| {
        a.name
            .trim_end_matches(char::is_numeric)
            .cmp(b.name.trim_end_matches(char::is_numeric))
    });
    for _ in 0..n / 2 {
        let (a, b) = (ctx.rng.below(n), ctx.rng.below(n));
        v.swap(a, b);
    }
    for s in &mut v {
        s.text.clear();
    }
    let vs = variants(ctx, vec![package], v);
    let drawing = ctx.flip(0.6);
    let g = pin_groups(ctx, &vs, drawing, false);
    let rows = ic_rows(ctx);
    let t = title(ctx, "large");
    whole(ctx, "ic", t, vs, rows, g)
}

fn alt(ctx: &mut Ctx, min: u32, max: u32) -> Made {
    let l = scheme(ctx);
    let of = |rng: &mut Rng, min, max| {
        package::from_table(
            rng,
            &Want {
                family: Family::Qfp,
                min,
                max,
            },
            l,
            false,
        )
    };
    let mut packages = vec![of(&mut ctx.rng, min, max)];
    if packages[0].terminals > 64 && ctx.flip(0.6) {
        let p = of(&mut ctx.rng, 48, 64);
        if p.printed != packages[0].printed {
            packages.push(p);
        }
    }
    let columns = *ctx.rng.pick(&[5, 6, 8, 8, 10, 12, 14]);
    let naming = ctx.naming();
    let mut base = ports(&mut ctx.rng, &naming, packages[0].terminals as usize, columns);
    for s in &mut base {
        s.alts.resize(columns, String::new());
        s.text.clear();
    }
    let vs = variants(ctx, packages, base);
    let part = Part {
        number: String::new(),
        title: String::new(),
        variants: vs.clone(),
        ratings: vec![],
        orders: vec![],
        class: "ic",
    };
    let all: Vec<usize> = (0..vs.len()).collect();
    let wide = columns > 6;
    let size = if columns > 10 { 5.4 } else { 6.2 };
    let mut g = Group::new(
        Slot::Pins,
        ctx.c(&words::PINS),
        vec![alternate(ctx, &part, &all, size)],
    );
    g.landscape = wide;
    let mut groups = vec![g];
    if ctx.flip(0.6) {
        let items = (0..vs.len()).map(|v| figure(ctx, &part, v)).collect();
        groups.insert(0, Group::new(Slot::Pins, ctx.c(&words::PINOUT), items));
    }
    let rows = ic_rows(ctx);
    let t = title(ctx, "alt");
    whole(ctx, "ic", t, vs, rows, groups)
}

fn memory(ctx: &mut Ctx) -> Made {
    let l = scheme(ctx);
    let titles = words::TITLES
        .iter()
        .find(|t| t.0 == "memory")
        .expect("a title per class")
        .1;
    // Static memory, parallel flash, serial flash.
    let which = ctx.rng.below(3);
    let (package, base) = match which {
        2 => {
            let p = package::from_table(
                &mut ctx.rng,
                &Want {
                    family: Family::So,
                    min: 8,
                    max: 8,
                },
                l,
                false,
            );
            let mut v: Vec<Signal> = [
                ("!CS", 4),
                ("SCK", 2),
                ("SI", 1),
                ("SO", 0),
                ("!HOLD", 6),
                ("!WP", 8),
            ]
            .iter()
            .map(|(n, i)| {
                let e = &words::MEMORY[*i];
                let t = match *n {
                    "SCK" => &words::THEMES[1][1].text,
                    "SI" => &words::THEMES[6][2].text,
                    "SO" => &words::THEMES[6][3].text,
                    "!HOLD" => &words::THEMES[4][4].text,
                    _ => &e.text,
                };
                ctx.signal(n, if *n == "SO" { Kind::Out } else { Kind::In }, t)
            })
            .collect();
            v.push(entry(ctx, &words::SUPPLIES[3], None));
            v.push(entry(ctx, &words::SUPPLIES[0], None));
            ctx.rng.shuffle(&mut v);
            (p, v)
        }
        _ => {
            let p = if ctx.flip(0.5) {
                package::from_table(
                    &mut ctx.rng,
                    &Want {
                        family: Family::So,
                        min: 44,
                        max: 56,
                    },
                    l,
                    false,
                )
            } else {
                package::ball_grid(&mut ctx.rng, l)
            };
            let n = p.terminals as usize;
            let mut v = Vec::new();
            for i in [3, 3, 0, 0] {
                v.push(entry(ctx, &words::SUPPLIES[i], None));
            }
            // A static memory is never busy and has nothing to protect.
            let last = if which == 0 { 7 } else { 9 };
            for e in &words::MEMORY[2..last] {
                v.push(entry(ctx, e, None));
            }
            for i in 0..16 {
                v.push(entry(ctx, &words::MEMORY[1], Some(i)));
            }
            let mut i = 0;
            while v.len() < n {
                let s = if i < 21 {
                    entry(ctx, &words::MEMORY[0], Some(i))
                } else {
                    ctx.signal("NC", Kind::None, &words::NOT_CONNECTED)
                };
                v.push(s);
                i += 1;
            }
            v.truncate(n);
            let by = ctx.rng.below(n);
            v.rotate_left(by);
            for _ in 0..n / 14 {
                let (a, b) = (ctx.rng.below(n), ctx.rng.below(n));
                v.swap(a, b);
            }
            (p, v)
        }
    };
    let vs = variants(ctx, vec![package], base);
    let text = ctx.flip(0.8);
    let g = pin_groups(ctx, &vs, true, text);
    let rows = ic_rows(ctx);
    whole(ctx, "memory", titles[which], vs, rows, g)
}

// --- Discrete parts -----------------------------------------------------------------------------------------------------

fn plain_pins(names: &[&str]) -> Vec<Signal> {
    names
        .iter()
        .map(|n| Signal {
            name: (*n).to_owned(),
            kind: Kind::Analog,
            text: String::new(),
            alts: vec![],
        })
        .collect()
}

fn transistor(ctx: &mut Ctx, dual: bool, fet: bool) -> Made {
    let l = scheme(ctx);
    // The pairs are called N-channel in their titles.
    let s = if !dual && ctx.flip(0.35) { -1.0 } else { 1.0 };
    let (package, names): (Package, Vec<&str>) = if dual {
        let (family, n) = *ctx.rng.pick(&[
            (Family::So, 8),
            (Family::Son, 8),
            (Family::Sot, 6),
            (Family::SotFlat, 6),
            (Family::Son, 12),
        ]);
        let p = package::from_table(
            &mut ctx.rng,
            &Want {
                family,
                min: n,
                max: n,
            },
            l,
            false,
        );
        let v: Vec<&str> = match n {
            6 => vec!["S1", "G1", "D2", "S2", "G2", "D1"],
            8 => vec!["S1", "G1", "S2", "G2", "D2", "D2", "D1", "D1"],
            _ => vec![
                "GH", "VIN", "VIN", "VIN", "SW", "SW", "SW", "PGND", "PGND", "PGND", "GL", "SNS",
            ],
        };
        (p, v)
    } else {
        let family = *ctx.rng.pick(&[
            Family::Sot,
            Family::Sot,
            Family::SotFlat,
            Family::Sot89,
            Family::PowerTab,
        ]);
        let p = package::from_table(
            &mut ctx.rng,
            &Want {
                family,
                min: 3,
                max: 3,
            },
            l,
            false,
        );
        let v = match (fet, ctx.flip(0.5)) {
            (true, true) => vec!["G", "D", "S"],
            (true, false) => vec!["Gate", "Drain", "Source"],
            (false, true) => vec!["B", "C", "E"],
            (false, false) => vec!["Base", "Collector", "Emitter"],
        };
        (p, if ctx.flip(0.5) { v } else { vec![v[2], v[1], v[0]] })
    };
    let by = if dual { ctx.rng.below(names.len()) } else { 0 };
    let mut base = plain_pins(&names);
    base.rotate_left(by);
    let vs = variants(ctx, vec![package], base);
    let mut r = Rows::default();
    let ta = |v: f64| at(TA, v, "°C");
    let class = if fet {
        let v = *ctx.rng.pick(&[23.0, 34.0, 45.0, 65.0, 72.0, 110.0]);
        let (g, id) = (
            *ctx.rng.pick(&[9.0, 11.0, 14.0, 18.0, 22.0]),
            round(ctx.rng.between(0.3, 9.0), 1),
        );
        let ron = round(ctx.rng.between(9.0, 420.0), 0);
        r.add(
            Tab::Abs,
            "drain_source_voltage",
            ABS,
            words::DRAIN_SOURCE,
            "V_{DS}",
            [N, N, Some(s * v)],
            "V",
        );
        r.add(
            Tab::Abs,
            "gate_source_voltage",
            ABS,
            words::GATE_SOURCE,
            "V_{GS}",
            [N, N, Some(g)],
            "V",
        )
        .both = true;
        r.add(
            Tab::Abs,
            "drain_current",
            ABS,
            words::DRAIN,
            "I_{D}",
            [N, N, Some(s * id)],
            "A",
        )
        .conditions
        .push(ta(25.0));
        if ctx.flip(0.6) {
            r.add(
                Tab::Abs,
                "drain_current",
                ABS,
                words::DRAIN,
                "I_{D}",
                [N, N, Some(s * round(id * 0.72, 1))],
                "A",
            )
            .conditions
            .push(ta(75.0));
        }
        r.add(
            Tab::Abs,
            "",
            ABS,
            words::DRAIN_PULSED,
            "I_{DM}",
            [N, N, Some(s * round(id * 4.0, 0))],
            "A",
        );
        r.add(
            Tab::Char,
            "on_resistance",
            GUA,
            words::ON_RESISTANCE,
            "R_{DS(on)}",
            [N, Some(ron), Some((ron * 1.25).round())],
            "mΩ",
        )
        .conditions
        .extend([at("V_{GS}", s * 10.0, "V"), at("I_{D}", s * id, "A")]);
        r.add(
            Tab::Char,
            "",
            GUA,
            words::GATE_THRESHOLD,
            "V_{GS(th)}",
            [Some(s), Some(s * 1.6), Some(s * 2.4)],
            "V",
        );
        "mosfet"
    } else {
        let v = *ctx.rng.pick(&[28.0, 38.0, 48.0, 65.0, 90.0, 140.0]);
        r.add(
            Tab::Abs,
            "collector_emitter_voltage",
            ABS,
            words::COLLECTOR_EMITTER,
            "V_{CEO}",
            [N, N, Some(s * v)],
            "V",
        );
        let e = *ctx.rng.pick(&[4.0, 5.5, 7.0, 8.0]);
        r.add(
            Tab::Abs,
            "emitter_base_voltage",
            ABS,
            words::EMITTER_BASE,
            "V_{EBO}",
            [N, N, Some(s * e)],
            "V",
        );
        let i = ctx.rng.range(12, 180) as f64 * 10.0;
        r.add(
            Tab::Abs,
            "collector_current",
            ABS,
            words::COLLECTOR,
            "I_{C}",
            [N, N, Some(s * i)],
            "mA",
        );
        r.add(
            Tab::Char,
            "",
            GUA,
            words::GAIN,
            "h_{FE}",
            [Some(110.0), N, Some(320.0)],
            "–",
        )
        .conditions
        .push(at("I_{C}", s * 10.0, "mA"));
        "bipolar"
    };
    let p = ctx.rng.range(18, 240) as f64 * 10.0;
    r.add(
        Tab::Abs,
        "power_dissipation",
        ABS,
        words::DISSIPATION,
        "P_{tot}",
        [N, N, Some(p)],
        "mW",
    )
    .conditions
    .push(ta(25.0));
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    let table = ctx.flip(0.4);
    let mut g = pin_groups(ctx, &vs, true, false);
    if !table {
        g.truncate(1);
    }
    let t = title(ctx, if dual { "dual" } else { "transistor" });
    // A second die only where the part has one.
    let t = if !dual {
        t
    } else if names.len() == 12 {
        words::TITLES[4].1[1]
    } else {
        words::TITLES[4].1[0]
    };
    whole(ctx, class, t, vs, r, g)
}

fn diode(ctx: &mut Ctx) -> Made {
    let family = *ctx.rng.pick(&[Family::Sod, Family::MoldedDiode]);
    let package = package::from_table(
        &mut ctx.rng,
        &Want {
            family,
            min: 2,
            max: 2,
        },
        Letters::Alphabet,
        false,
    );
    let full = ctx.flip(0.5);
    let names = if full { ["Cathode", "Anode"] } else { ["K", "A"] };
    let base = plain_pins(&if ctx.flip(0.6) {
        names
    } else {
        [names[1], names[0]]
    });
    let vs = variants(ctx, vec![package], base);
    let mut r = Rows::default();
    let v = *ctx.rng.pick(&[35.0, 55.0, 85.0, 130.0, 180.0, 350.0, 620.0]);
    let i = *ctx.rng.pick(&[0.8, 1.5, 2.5, 3.5, 5.5]);
    let vf = round(ctx.rng.between(0.42, 1.05), 2);
    r.add(
        Tab::Abs,
        "reverse_voltage",
        ABS,
        words::REVERSE,
        "V_{RRM}",
        [N, N, Some(v)],
        "V",
    );
    r.add(
        Tab::Abs,
        "forward_current",
        ABS,
        words::FORWARD,
        "I_{F(AV)}",
        [N, N, Some(i)],
        "A",
    )
    .conditions
    .push(at(TA, 75.0, "°C"));
    r.add(
        Tab::Abs,
        "surge_current",
        ABS,
        words::SURGE,
        "I_{FSM}",
        [N, N, Some((i * 27.0).round())],
        "A",
    )
    .conditions
    .push(at("t_{p}", 8.3, "ms"));
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    r.add(
        Tab::Char,
        "forward_voltage",
        GUA,
        words::FORWARD_VOLTAGE,
        "V_{F}",
        [N, Some(round(vf - 0.06, 2)), Some(vf)],
        "V",
    )
    .conditions
    .push(at("I_{F}", i, "A"));
    let ir = ctx.rng.range(3, 90) as f64;
    r.add(
        Tab::Char,
        "reverse_current",
        GUA,
        words::REVERSE_CURRENT,
        "I_{R}",
        [N, N, Some(ir)],
        "µA",
    )
    .conditions
    .push(at("V_{R}", v, "V"));
    let mut g = pin_groups(ctx, &vs, true, false);
    g.truncate(1);
    let t = title(ctx, "diode");
    whole(ctx, "diode", t, vs, r, g)
}

// --- Parts with drawings of their own --------------------------------------------------------------------------------------

/// A body the training sheets draw themselves: every dimension names what it measures.
fn free(printed: &str, terminals: u32, body: (f64, f64), dims: Vec<Dim>) -> Package {
    Package {
        shape: Shape::Free,
        printed: printed.into(),
        code: String::new(),
        terminals,
        outline: None,
        standard: None,
        dims,
        lands: Vec::new(),
        grid: (0, 0),
        body,
        span: body.0,
        pitch: 0.0,
        ep: None,
    }
}

/// `L`, `W`, `H` by their names or `A`, `B`, `C` in the order of the drawing.
fn lettered(ctx: &mut Ctx, dims: &mut [Dim]) {
    let abc = ctx.flip(0.4);
    for (i, d) in dims.iter_mut().enumerate() {
        d.symbol = if abc {
            ["A", "B", "C", "D", "E", "F", "G", "H", "J"][i].into()
        } else {
            d.key.to_owned()
        };
    }
}

fn bare(numbers: &[String]) -> Vec<Pin> {
    let none = || Signal {
        name: String::new(),
        kind: Kind::None,
        text: String::new(),
        alts: vec![],
    };
    numbers
        .iter()
        .map(|n| Pin {
            number: n.clone(),
            signal: none(),
        })
        .collect()
}

fn unnamed() -> Vec<Pin> {
    bare(&["unnamed".to_owned(), "unnamed2".to_owned()])
}

pub fn drawing(ctx: &mut Ctx, kind: &str, p: &Package, g: Value, letters: bool) -> Value {
    let at = if letters { At::Letters } else { At::PlusMinus };
    let dims: serde_json::Map<String, Value> = p
        .dims
        .iter()
        .map(|d| {
            (
                d.key.to_owned(),
                if letters {
                    f(symbol_id("d/dim", 0, d), &d.symbol)
                } else {
                    dim_cell(&ctx.h, "dim", 0, d, at, "")
                },
            )
        })
        .collect();
    json!({"kind": kind, "dims": dims, "g": g, "frame": ctx.st.frame, "mark": "page:dim:0", "cap": ctx.t(&words::OUTLINE), "size": 7})
}

/// Drawing with letters and a table of them, or with the numbers at the lines.
fn outline(ctx: &mut Ctx, kind: &str, p: &Package, g: Value, letters: bool) -> Group {
    let mut items = vec![drawing(ctx, kind, p, g, letters)];
    if letters {
        let form = *ctx
            .rng
            .pick(&[Dims::MinNomMax, Dims::MinMax, Dims::Tolerance, Dims::Strip]);
        items.push(cap(dims(ctx, 0, p, form), ctx.t(&words::SIZES)));
    }
    items.push(json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)}));
    Group::new(Slot::Outline, ctx.c(&words::OUTLINE), items)
}

struct Segment {
    code: String,
    label: T,
    /// Code and meaning; the meaning may be a fact.
    options: Vec<(String, Value)>,
}

fn segment(code: impl Into<String>, label: T, options: Vec<(String, Value)>) -> Segment {
    Segment {
        code: code.into(),
        label,
        options,
    }
}

/// What a position of a part number tells, by the word printed above it.
fn meaning(label: &T) -> &'static str {
    let is = |t: &T| t.en == label.en;
    if is(&words::SERIES) {
        "series"
    } else if is(&words::SIZE) {
        "size"
    } else if is(&words::TOLERANCE) {
        "tolerance"
    } else if is(&words::PACKING) {
        "packing"
    } else if is(&words::TCR) || is(&words::DIELECTRIC) {
        "temperature"
    } else if is(&words::WAVELENGTH) || label.en == "Colour" {
        "colour"
    } else if is(&words::RATED_VOLTAGE) || is(&words::COIL_VOLTAGE) {
        "voltage"
    } else if is(&words::POLES) {
        "positions"
    } else if [
        words::RESISTANCE,
        catalogue::VALUE_R,
        words::CAPACITANCE,
        words::INDUCTANCE,
        words::IMPEDANCE,
        words::FREQUENCY,
    ]
    .iter()
    .any(is)
    {
        "value"
    } else {
        "other"
    }
}

/// Gives the fact of a cell one more id, or makes its last piece a fact; returns the text of it.
fn tagged(cell: &mut Value, id: &str) -> String {
    let parts = cell["p"].as_array_mut().expect("a cell has pieces");
    let at = parts
        .iter()
        .position(|p| p.get("f").is_some())
        .unwrap_or(parts.len() - 1);
    let p = &mut parts[at];
    p["f"] = match p["f"].as_str() {
        Some(own) if !own.is_empty() => format!("{own}|{id}"),
        _ => id.to_owned(),
    }
    .into();
    p["t"].as_str().unwrap_or_default().to_owned()
}

/// The key to a part number: its pieces with what each may be, on the page and for the label.
fn key(ctx: &Ctx, number: &str, segments: Vec<Segment>) -> (Group, Vec<Position>) {
    let (mut segs, mut positions) = (Vec::new(), Vec::new());
    let mut rest = number;
    // Half of the houses print the name of the series and do not say what it stands for.
    let silent = number.bytes().map(u32::from).sum::<u32>() % 2 == 0;
    for (i, s) in segments.into_iter().enumerate() {
        // What stands between two codes is a separator and no position.
        let at = rest.find(&s.code).expect("the number holds its codes in order");
        let before = rest[..at].to_owned();
        assert!(
            !before.contains(char::is_alphanumeric),
            "{number}: {before} is explained nowhere"
        );
        rest = &rest[at + s.code.len()..];
        let (mut printed, mut options) = (Vec::new(), Vec::new());
        for (j, (code, mut cell)) in s.options.into_iter().enumerate() {
            let id = format!("code:{i}:{j}");
            let unsaid = silent && meaning(&s.label) == "series";
            if unsaid {
                cell = c("");
            }
            let text = tagged(&mut cell, &id);
            let shown = if code.is_empty() {
                ctx.t(&words::BLANK)
            } else {
                code.clone()
            };
            printed.push(json!([shown, cell]));
            let said = Stated {
                id,
                value: if unsaid {
                    Amount::Missing
                } else {
                    Amount::read(&text)
                },
                scaled: false,
            };
            if code == s.code {
                options.insert(0, (code, said));
            } else {
                options.push((code, said));
            }
        }
        segs.push(json!({"code": s.code, "label": ctx.t(&s.label), "options": printed}));
        positions.push(Position {
            code: s.code,
            before,
            // What else is a voltage or a current is told by the unit of its value.
            meaning: match (meaning(&s.label), &options[0].1.value) {
                ("other", Amount::Range { unit, .. }) if unit == "V" => "voltage",
                ("other", Amount::Range { unit, .. }) if unit == "A" => "value",
                (m, _) => m,
            },
            options,
            complete: true,
        });
    }
    assert!(rest.is_empty(), "{number}: {rest} is explained nowhere");
    let example = f("order:0:number", number);
    let g = Group::new(
        Slot::Scheme,
        ctx.c(&words::SCHEME),
        vec![
            json!({"kind": "key", "number": example, "segments": segs, "form": number.bytes().map(usize::from).sum::<usize>() / 2 % 4, "mark": "page:order"}),
        ],
    );
    (g, positions)
}
/// The tolerances a number may name; the target's is a rating as well.
fn tolerances(r: &mut Rows, of: &[(&'static str, &'static str)], hit: &str) -> Vec<(String, Value)> {
    of.iter()
        .map(|(a, b)| {
            let cell = if *a == hit {
                f(rated(r, "tolerance", "nominal", &Amount::read(b)), *b)
            } else {
                c(*b)
            };
            ((*a).to_owned(), cell)
        })
        .collect()
}
fn packed(ctx: &mut Ctx, codes: [&str; 3]) -> (String, Vec<(String, Value)>, T) {
    packed_in(
        ctx,
        codes,
        [words::PACKINGS[0], words::PACKINGS[1], words::PACKINGS[4]],
    )
}
fn packed_in(ctx: &mut Ctx, codes: [&str; 3], of: [T; 3]) -> (String, Vec<(String, Value)>, T) {
    let k = ctx.rng.below(3);
    let list = (0..3)
        .map(|i| {
            (
                codes[i].to_owned(),
                if i == k {
                    ctx.cell("order:0:packing", &of[i])
                } else {
                    ctx.cell("", &of[i])
                },
            )
        })
        .collect();
    (codes[k].to_owned(), list, of[k])
}

struct Own {
    class: &'static str,
    title: T,
    package: Package,
    pins: Vec<Pin>,
    number: String,
    rows: Rows,
    groups: Vec<Group>,
    more: crate::facts::More,
}

fn own(o: Own) -> Made {
    let order = Order {
        number: o.number.clone(),
        variant: 0,
        packing: String::new(),
        foreign: false,
    };
    let part = Part {
        number: o.number.clone(),
        title: String::new(),
        variants: vec![Variant {
            package: o.package,
            pins: o.pins,
        }],
        ratings: o.rows.list.clone(),
        orders: vec![order],
        class: o.class,
    };
    Made {
        part,
        title: o.title,
        rows: o.rows,
        groups: o.groups,
        number: o.number,
        loose: true,
        more: o.more,
    }
}

type Chip = (&'static str, &'static str, f64, f64, f64, f64, f64, f64, f64);
/// Size, inch code, L, W, height, bottom and top electrode, power, voltage.
const CHIPS: [Chip; 9] = [
    ("0201", "0603", 0.6, 0.3, 0.23, 0.15, 0.1, 0.05, 25.0),
    ("0402", "1005", 1.0, 0.5, 0.35, 0.25, 0.2, 0.063, 50.0),
    ("0603", "1608", 1.6, 0.8, 0.45, 0.3, 0.3, 0.1, 75.0),
    ("0805", "2012", 2.0, 1.25, 0.55, 0.4, 0.4, 0.125, 150.0),
    ("1206", "3216", 3.2, 1.6, 0.55, 0.5, 0.45, 0.25, 200.0),
    ("1210", "3225", 3.2, 2.5, 0.55, 0.5, 0.45, 0.5, 200.0),
    ("1812", "4532", 4.5, 3.2, 0.6, 0.6, 0.5, 0.75, 200.0),
    ("2010", "5025", 5.0, 2.5, 0.6, 0.65, 0.6, 0.75, 200.0),
    ("2512", "6332", 6.3, 3.2, 0.6, 0.6, 0.65, 1.0, 250.0),
];

fn chip(ctx: &mut Ctx, resistor: bool) -> Made {
    let t = words::TITLES
        .iter()
        .find(|t| t.0 == if resistor { "resistor" } else { "capacitor" })
        .expect("a title")
        .1;
    let t = if resistor { *ctx.rng.pick(t) } else { t[0] };
    let count = ctx.rng.range(3, 7) as usize;
    let from = ctx.rng.below(CHIPS.len() - count + 1);
    let sizes = &CHIPS[from..from + count];
    let target = ctx.rng.below(count);
    let metric = ctx.flip(0.3);
    let name =
        |s: &(&'static str, &'static str, f64, f64, f64, f64, f64, f64, f64)| if metric { s.1 } else { s.0 };
    let both = ctx.flip(0.6);
    let mut packages: Vec<Package> = Vec::new();
    let abc = ctx.rng.clone();
    for s in sizes {
        let tol = (s.2 * 0.05).max(0.03);
        let high = if resistor { s.4 } else { round(s.3 * 0.8, 2) };
        let mut d = vec![
            around(&mut ctx.rng, "L", "body_length", s.2, tol),
            around(&mut ctx.rng, "W", "body_width", s.3, tol),
            around(&mut ctx.rng, "T", "height", high, 0.05),
            around(&mut ctx.rng, "a", "lead_length", s.5, 0.05),
        ];
        if both {
            d.push(around(&mut ctx.rng, "b", "other", s.6, 0.05));
        }
        // The letters are those of the whole table.
        let keep = std::mem::replace(&mut ctx.rng, abc.clone());
        lettered(ctx, &mut d);
        ctx.rng = keep;
        packages.push(free(name(s), 2, (s.2, s.3), d));
    }
    let p = packages[target].clone();
    let mut head = vec![ctx.c(&words::SIZE)];
    head.extend(p.dims.iter().map(|d| f(symbol_id("dim", 0, d), &d.symbol)));
    let rows = packages
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let mut r = vec![if i == target {
                f("order:0:package|pkg:0:name", &q.printed)
            } else {
                c(&q.printed)
            }];
            r.extend(q.dims.iter().map(|d| {
                let v = dim_cell(&ctx.h, "dim", 0, d, At::PlusMinus, "");
                if i == target {
                    v
                } else {
                    c(v["p"][0]["t"].as_str().unwrap_or_default())
                }
            }));
            r
        })
        .collect();
    let k = head.len();
    let mut sizes_table = cap(
        table(vec!["1fr"; k], &"c".repeat(k), head, rows),
        ctx.t(&words::SIZES),
    );
    let of_sizes = p
        .dims
        .iter()
        .map(|d| col(d.meaning, None, "mm", Form::Around))
        .collect();
    let mut more = More {
        tables: vec![measured(ctx, &mut sizes_table, 0, "size", of_sizes)],
        ..More::default()
    };
    let mut fig = drawing(ctx, "chip", &p, json!({"cap": !resistor, "both": both}), true);
    fig["mark"] = "page:dim:0|pin:0".into();
    let unit = json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)});
    let mut groups = vec![Group::new(
        Slot::Outline,
        ctx.c(&words::SIZES),
        vec![fig, sizes_table, unit],
    )];

    let mut r = Rows::default();
    let volts = if resistor {
        sizes[target].8
    } else {
        *ctx.rng.pick(&[6.3, 10.0, 16.0, 25.0, 50.0, 100.0])
    };
    let prefix = &ctx.maker.prefix[..2];
    let series = format!("{prefix}{}", ["R", "C", "G", "K"][ctx.rng.below(4)]);
    let (tape, tapes, _) = packed(
        ctx,
        *ctx.rng
            .clone()
            .pick(&[["T", "R", "B"], ["TE", "TR", "BK"], ["7", "3", "0"]]),
    );
    let size_options: Vec<(String, Value)> = sizes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                name(s).to_owned(),
                if i == target {
                    f("pkg:0:name", name(s))
                } else {
                    c(name(s))
                },
            )
        })
        .collect();
    let digits: i64 = if resistor {
        *ctx.rng.pick(&[
            10, 11, 12, 13, 15, 16, 18, 20, 22, 24, 27, 30, 33, 36, 39, 43, 47, 51, 56, 62, 68, 75, 82, 91,
        ])
    } else {
        *ctx.rng.pick(&[10, 12, 15, 18, 22, 27, 33, 39, 47, 56, 68, 82])
    };
    let diel = *ctx.rng.pick(&[("X7", "X7R"), ("X5", "X5R"), ("CG", "C0G")]);
    // C0G stops at some nanofarads, the others begin at a hundred picofarads.
    let zeros = match (resistor, diel.0) {
        (true, _) => ctx.rng.range(0, 4),
        (_, "CG") => ctx.rng.range(0, 2),
        _ => ctx.rng.range(1, 4),
    };
    let tols = [
        ("D", "±0.5 %"),
        ("F", "±1 %"),
        ("J", "±5 %"),
        ("K", "±10 %"),
        ("M", "±20 %"),
    ];
    let own_tols = if resistor { &tols[..3] } else { &tols[2..] };
    let tol = *ctx.rng.pick(own_tols);
    let list = |v: &[(&str, &str)]| {
        v.iter()
            .map(|(a, b)| ((*a).to_owned(), c(*b)))
            .collect::<Vec<_>>()
    };
    let size = name(&sizes[target]).to_owned();
    let dash = *ctx.rng.pick(&["", "-", " "]);
    let (value, segments) = if resistor {
        let v = format!("{digits}0{zeros}");
        let ohms = format!("{}{} Ω", digits, "0".repeat(1 + zeros as usize));
        (
            format!("{}{v}", tol.0),
            vec![
                segment(tol.0, words::TOLERANCE, tolerances(&mut r, own_tols, tol.0)),
                segment(
                    &v,
                    catalogue::VALUE_R,
                    vec![(
                        v.clone(),
                        f(rated(&mut r, "resistance", "nominal", &Amount::read(&ohms)), ohms),
                    )],
                ),
            ],
        )
    } else {
        let v = format!("{digits}{zeros}");
        let pf = format!("{}{} pF", digits, "0".repeat(zeros as usize));
        (
            format!("{}{v}{}", diel.0, tol.0),
            vec![
                segment(
                    diel.0,
                    words::DIELECTRIC,
                    list(&[("X7", "X7R"), ("X5", "X5R"), ("CG", "C0G")]),
                ),
                segment(
                    &v,
                    words::CAPACITANCE,
                    vec![(
                        v.clone(),
                        f(rated(&mut r, "capacitance", "nominal", &Amount::read(&pf)), pf),
                    )],
                ),
                segment(tol.0, words::TOLERANCE, tolerances(&mut r, own_tols, tol.0)),
            ],
        )
    };
    let number = format!("{series}{size}{dash}{value}{tape}");
    let mut all = vec![
        segment(&series, words::SERIES, vec![(series.clone(), ctx.cell("", &t))]),
        segment(&size, words::SIZE, size_options),
    ];
    all.extend(segments);
    all.push(segment(&tape, words::PACKING, tapes));
    let (g, positions) = key(ctx, &number, all);
    groups.push(g);
    more.codes = positions;
    // Power and voltage by size, one row of which is the target's.
    if resistor {
        let drift = |s: &Chip| if s.2 < 1.1 { "±200" } else { "±100" };
        let own_drift = Amount::read(&format!("{} ppm/K", drift(&sizes[target])));
        let ids = [
            rated(
                &mut r,
                "power_dissipation",
                ABS,
                &Amount::max(sizes[target].7, "W"),
            ),
            rated(&mut r, "working_voltage", REC, &Amount::max(volts, "V")),
            rated(&mut r, "resistance_temperature_coefficient", GUA, &own_drift),
        ];
        let head = vec![
            ctx.c(&words::SIZE),
            c(format!("{} (W)", ctx.t(&words::RATED_POWER))),
            c(format!("{} (V)", ctx.t(&words::MAX_WORKING))),
            c(format!("{} (ppm/K)", ctx.t(&words::TCR))),
            ctx.c(&words::TOLERANCE),
            ctx.c(&words::RESISTANCE),
        ];
        let rows = sizes
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let fact = |id: &str, v: f64| {
                    if i == target {
                        f(id, ctx.h.num(v))
                    } else {
                        c(ctx.h.num(v))
                    }
                };
                vec![
                    c(name(s)),
                    fact(&ids[0], s.7),
                    fact(&ids[1], s.8),
                    if i == target {
                        f(&ids[2], drift(s))
                    } else {
                        c(drift(s))
                    },
                    c("±0.5 %, ±1 %, ±5 %"),
                    c(format!("1 Ω{}10 MΩ", ctx.h.range)),
                ]
            })
            .collect();
        let mut t = table(
            vec!["auto", "1fr", "1fr", "1fr", "1.2fr", "1.2fr"],
            "cccccc",
            head,
            rows,
        );
        let cols = vec![
            col("power_dissipation", Some(ABS), "W", Form::Number),
            col("working_voltage", Some(REC), "V", Form::Number),
            col(
                "resistance_temperature_coefficient",
                Some(GUA),
                "ppm/K",
                Form::Read,
            ),
            col("tolerance", Some("nominal"), "", Form::Read),
            col("resistance", Some("nominal"), "", Form::Range),
        ];
        more.tables.push(measured(ctx, &mut t, 1, "size", cols));
        groups.push(Group::new(Slot::Limits, ctx.c(&words::SPECIFICATIONS), vec![t]));
    } else {
        r.add(
            Tab::Spec,
            "rated_voltage",
            "nominal",
            words::RATED_VOLTAGE,
            "V_{R}",
            [N, Some(volts), N],
            "V",
        );
        r.add(
            Tab::Spec,
            "",
            GUA,
            words::INSULATION,
            "R_{I}",
            [N, N, Some(10.0)],
            "GΩ",
        );
        r.add(
            Tab::Spec,
            "dissipation_factor",
            GUA,
            words::LOSS,
            "DF",
            [N, N, Some(2.5)],
            "%",
        );
    }
    ambient(ctx, &mut r, Tab::Spec);
    if ctx.flip(0.5) {
        storage(ctx, &mut r, Tab::Spec);
    }
    own(Own {
        class: if resistor { "resistor" } else { "capacitor" },
        title: t,
        package: p,
        pins: unnamed(),
        number,
        rows: r,
        more,
        groups,
    })
}

fn inductor(ctx: &mut Ctx) -> Made {
    let bead = ctx.flip(0.45);
    let titles = words::TITLES
        .iter()
        .find(|t| t.0 == "inductor")
        .expect("a title")
        .1;
    let (size, l, w, h, a) = if bead {
        let s = ctx.rng.pick(&CHIPS[1..5]);
        (s.0.to_owned(), s.2, s.3, round(s.3 * 0.9, 2), s.5)
    } else {
        let (l, h) = *ctx.rng.pick(&[
            (3.0, 1.2),
            (4.0, 1.8),
            (5.0, 2.0),
            (6.6, 3.0),
            (8.0, 4.0),
            (10.2, 4.5),
            (12.3, 6.0),
        ]);
        (
            // 4018 is 4.0 by 1.8; from six millimetres on the length counts in whole ones, as in 0630.
            format!(
                "{:02.0}{:02.0}",
                if l < 6.0 { l * 10.0 } else { f64::floor(l) },
                h * 10.0
            ),
            l,
            round(l - 0.2, 1),
            h,
            round(l * 0.25, 2),
        )
    };
    let tol = (l * 0.04).max(0.05);
    let mut d = vec![
        around(&mut ctx.rng, "L", "body_length", l, tol),
        around(&mut ctx.rng, "W", "body_width", w, tol),
        around(&mut ctx.rng, "H", "height", h, 0.1),
        around(&mut ctx.rng, "e", "lead_length", a, 0.08),
    ];
    if !bead {
        d.push(around(&mut ctx.rng, "b", "lead_width", round(w * 0.6, 2), 0.1));
    }
    lettered(ctx, &mut d);
    let p = free(&size, 2, (l, w), d);
    let letters = ctx.flip(0.7);
    let mut out = outline(
        ctx,
        if bead { "chip" } else { "choke" },
        &p,
        json!({"cap": true, "both": false}),
        letters,
    );
    out.items[0]["mark"] = "page:dim:0|pin:0".into();
    let mut r = Rows::default();
    let values = [
        1.0, 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2, 10.0, 12.0, 15.0, 18.0, 22.0, 27.0, 33.0,
        39.0, 47.0, 56.0, 68.0, 82.0, 100.0, 120.0, 150.0,
    ];
    let count = data::many(ctx, (5, 14), values.len());
    let target = ctx.rng.below(count);
    let series = format!("{}{}", &ctx.maker.prefix[..2], if bead { "B" } else { "L" });
    let dash = *ctx.rng.pick(&["", "-"]);
    let big = round(ctx.rng.between(1.2, 8.0), 1);
    let mut rows = Vec::new();
    let mut number = String::new();
    let mut own_code = (String::new(), String::new());
    let (tape, tapes, _) = packed(ctx, ["T", "R", "B"]);
    for (i, v) in values.iter().take(count).enumerate() {
        // Two digits and the number of noughts; below ten an R for the point.
        let v = &if bead { package::round(v * 10.0, 0) } else { *v };
        let code = if *v < 10.0 {
            format!("{v:.1}").replace('.', "R")
        } else if *v < 100.0 {
            format!("{v:.0}0")
        } else if *v < 1000.0 {
            format!("{:.0}1", v / 10.0)
        } else {
            format!("{:.0}2", v / 100.0)
        };
        let n = format!("{series}{size}{dash}{code}{}{tape}", if bead { "" } else { "M" });
        let amps = round((big / (1.0 + i as f64 * 0.35)).max(0.05), 2);
        let hit = i == target;
        if hit {
            number.clone_from(&n);
            own_code = (
                code,
                format!("{} {}", ctx.h.num(*v), if bead { "Ω" } else { "µH" }),
            );
        }
        rows.push(vec![
            if hit { f("order:0:number", &n) } else { c(&n) },
            {
                let text = if bead {
                    format!("{v:.0} ±25 %")
                } else {
                    ctx.h.num(*v)
                };
                let (q, unit) = if bead {
                    ("impedance", "Ω")
                } else {
                    ("inductance", "µH")
                };
                if hit {
                    f(rated(&mut r, q, "nominal", &Amount::nom(*v, unit)), text)
                } else {
                    c(text)
                }
            },
            {
                let ohms = round(0.011 * (i + 1) as f64 * if bead { 3.0 } else { 1.0 }, 3);
                let text = ctx.h.num(ohms);
                if hit {
                    f(rated(&mut r, "dc_resistance", GUA, &Amount::max(ohms, "Ω")), text)
                } else {
                    c(text)
                }
            },
            {
                let text = ctx.h.num(amps);
                if hit {
                    f(
                        rated(&mut r, "rated_current", "nominal", &Amount::nom(amps, "A")),
                        text,
                    )
                } else {
                    c(text)
                }
            },
        ]);
    }
    let first = if bead {
        format!("{} (Ω)", ctx.t(&words::IMPEDANCE))
    } else {
        format!("{} (µH)", ctx.t(&words::INDUCTANCE))
    };
    let head = vec![
        ctx.c(&words::ORDER_CODE),
        c(first),
        c(format!("{} max. (Ω)", ctx.t(&words::DCR))),
        c(format!("{} (A)", ctx.t(&words::RATED_CURRENT))),
    ];
    let mut models = with(
        table(vec!["1.3fr", "1fr", "1fr", "1fr"], "lccc", head, rows),
        "mark",
        "page:order",
    );
    let first = if bead {
        col("impedance", Some("nominal"), "Ω", Form::Number)
    } else {
        col("inductance", Some("nominal"), "µH", Form::Number)
    };
    let cols = vec![
        first,
        col("dc_resistance", Some(GUA), "Ω", Form::Number),
        col("rated_current", Some("nominal"), "A", Form::Number),
    ];
    let mut more = More {
        tables: vec![measured(ctx, &mut models, 0, "order_code", cols)],
        ..More::default()
    };
    let mut groups = vec![
        out,
        Group::new(Slot::Sizes, ctx.c(&words::CHARACTERISTICS), vec![models]),
    ];
    ambient(ctx, &mut r, Tab::Spec);
    storage(ctx, &mut r, Tab::Spec);
    if ctx.flip(0.6) {
        let mut opts = vec![
            segment(
                &series,
                words::SERIES,
                vec![(series.clone(), ctx.cell("", &titles[usize::from(!bead)]))],
            ),
            segment(
                &size,
                words::SIZE,
                vec![(size.clone(), f("order:0:package|pkg:0:name", &size))],
            ),
            segment(
                &own_code.0,
                if bead { words::IMPEDANCE } else { words::INDUCTANCE },
                vec![(own_code.0.clone(), c(own_code.1))],
            ),
        ];
        if !bead {
            opts.push(segment(
                "M",
                words::TOLERANCE,
                tolerances(&mut r, &[("M", "±20 %")], "M"),
            ));
        }
        opts.push(segment(tape, words::PACKING, tapes));
        let (g, positions) = key(ctx, &number, opts);
        groups.push(g);
        more.codes = positions;
    }
    own(Own {
        class: if bead { "ferrite" } else { "inductor" },
        title: titles[usize::from(!bead)],
        package: p,
        pins: unnamed(),
        number,
        rows: r,
        more,
        groups,
    })
}

fn crystal(ctx: &mut Ctx) -> Made {
    let (size, l, w, h) = *ctx.rng.pick(&[
        ("1612", 1.6, 1.2, 0.35),
        ("2016", 2.0, 1.6, 0.45),
        ("2520", 2.5, 2.0, 0.55),
        ("3225", 3.2, 2.5, 0.7),
        ("5032", 5.0, 3.2, 1.0),
        ("7050", 7.0, 5.0, 1.3),
    ]);
    let two = l > 4.0 && ctx.flip(0.4);
    let mut d = vec![
        around(&mut ctx.rng, "L", "body_length", l, 0.1),
        around(&mut ctx.rng, "W", "body_width", w, 0.1),
        around(&mut ctx.rng, "H", "height", h, 0.05),
    ];
    if two {
        d.push(around(&mut ctx.rng, "a", "lead_length", l * 0.24, 0.1));
        d.push(around(&mut ctx.rng, "b", "lead_width", w * 0.6, 0.1));
    } else {
        d.push(around(&mut ctx.rng, "a", "lead_width", l * 0.33, 0.05));
        d.push(around(&mut ctx.rng, "b", "lead_length", w * 0.34, 0.05));
    }
    lettered(ctx, &mut d);
    let n = if two { 2 } else { 4 };
    let p = free(size, n, (l, w), d);
    let letters = ctx.flip(0.5);
    let g = outline(ctx, "crystal", &p, json!({"n": n}), letters);
    let xtal = ["X1", "X2"];
    let names: Vec<&str> = if two {
        xtal.to_vec()
    } else {
        match ctx.rng.below(3) {
            0 => vec!["XTAL1", "GND", "XTAL2", "GND"],
            1 => vec!["IN", "GND", "OUT", "GND"],
            _ => vec!["X1", "Case", "X2", "Case"],
        }
    };
    let pins: Vec<Pin> = plain_pins(&names)
        .into_iter()
        .enumerate()
        .map(|(i, signal)| Pin {
            number: (i + 1).to_string(),
            signal,
        })
        .collect();
    let vs = [Variant {
        package: p.clone(),
        pins: pins.clone(),
    }];
    let list = Part {
        number: String::new(),
        title: String::new(),
        variants: vs.to_vec(),
        ratings: vec![],
        orders: vec![],
        class: "passive",
    };
    let form = if ctx.flip(0.5) { Pins::Flat } else { Pins::Prose };
    let table_of = super::tables::pins(ctx, &list, &[0], form, None, false);
    let connect = Group::new(Slot::Pins, ctx.c(&words::PINOUT), table_of);
    let mut r = Rows::default();
    let mhz = *ctx
        .rng
        .pick(&[12.0, 16.0, 19.2, 24.0, 25.0, 26.0, 27.12, 32.0, 38.4, 40.0]);
    let load = *ctx.rng.pick(&[6.0, 8.0, 9.0, 10.0, 12.0, 18.0]);
    r.add(
        Tab::Spec,
        "frequency",
        "nominal",
        words::FREQUENCY,
        "f_{0}",
        [N, Some(mhz), N],
        "MHz",
    );
    r.add(
        Tab::Spec,
        "load_capacitance",
        "nominal",
        words::LOAD,
        "C_{L}",
        [N, Some(load), N],
        "pF",
    );
    r.add(
        Tab::Spec,
        "equivalent_series_resistance",
        GUA,
        words::ESR,
        "R_{1}",
        [N, N, Some(60.0)],
        "Ω",
    );
    r.add(
        Tab::Spec,
        "drive_level",
        ABS,
        words::DRIVE,
        "DL",
        [N, N, Some(100.0)],
        "µW",
    );
    ambient(ctx, &mut r, Tab::Spec);
    storage(ctx, &mut r, Tab::Spec);
    let series = format!("{}X", &ctx.maker.prefix[..2]);
    let f0 = format!("{:.0}", mhz * 100.0);
    let (tape, tapes, _) = packed(ctx, ["T", "R", "B"]);
    let number = format!("{series}{size}-{f0}-{load:.0}{tape}");
    let t = title(ctx, "crystal");
    let (k, codes) = key(
        ctx,
        &number,
        vec![
            segment(&series, words::SERIES, vec![(series.clone(), ctx.cell("", &t))]),
            segment(
                size,
                words::SIZE,
                vec![(size.to_owned(), f("order:0:package|pkg:0:name", size))],
            ),
            segment(
                &f0,
                words::FREQUENCY,
                vec![(f0.clone(), c(format!("{} MHz", ctx.h.num(mhz))))],
            ),
            segment(
                format!("{load:.0}"),
                words::LOAD,
                vec![(format!("{load:.0}"), c(format!("{load:.0} pF")))],
            ),
            segment(tape, words::PACKING, tapes),
        ],
    );
    own(Own {
        class: "crystal",
        title: t,
        package: p,
        pins,
        number,
        rows: r,
        more: More {
            codes,
            ..More::default()
        },
        groups: vec![g, connect, k],
    })
}

fn connector(ctx: &mut Ctx) -> Made {
    let titles = words::TITLES
        .iter()
        .find(|t| t.0 == "connector")
        .expect("a title")
        .1;
    let shroud = ctx.flip(0.55);
    let pitch = *ctx.rng.pick(if shroud {
        &[1.0, 1.25, 1.5, 2.0, 2.5, 3.96][..]
    } else {
        &[1.0, 1.27, 2.0, 2.54, 2.54, 5.08]
    });
    let double = !shroud && ctx.flip(0.4);
    let lanes = if double { 2 } else { 1 };
    let count = ctx.rng.range(5, 12) as usize;
    let first = ctx.rng.range(2, 5) as usize;
    let target = ctx.rng.below(count);
    let per = first + target;
    let n = per * lanes;
    let extra = if shroud {
        round(ctx.rng.between(2.4, 5.0), 1)
    } else {
        round(pitch, 2)
    };
    let depth = if shroud {
        round(ctx.rng.between(3.2, 7.5), 1)
    } else {
        round(pitch * lanes as f64, 2)
    };
    let a = |k: usize| round((k - 1) as f64 * pitch, 2);
    let b = |k: usize| round(a(k) + extra, 2);
    // Pin 1 lies in the row along the body; where the body is shorter that way it is still its length.
    let fixed = |key, meaning, v: f64, t: f64| span(key, meaning, v - t, v, v + t);
    let tail = round(ctx.rng.between(2.3, 3.6), 1);
    let height = if shroud {
        round(ctx.rng.between(4.0, 9.0), 1)
    } else {
        round(pitch.max(1.5), 2)
    };
    let mut d = vec![
        exact("A", "other", a(per)),
        exact("B", "body_length", b(per)),
        fixed("W", "body_width", depth, 0.2),
        fixed("H", "height", height, 0.2),
        fixed("T", "lead_length", tail, 0.2),
        exact("P", "pitch", pitch),
        exact("S", "lead_width", if pitch < 2.0 { 0.4 } else { 0.64 }),
    ];
    for x in &mut d {
        x.symbol = x.key.to_owned();
    }
    let mut p = free("", n as u32, (b(per), depth), d);
    p.pitch = pitch;
    // The two lengths stand as letters, the other numbers at their lines.
    let mut fig = drawing(
        ctx,
        "header",
        &p,
        json!({"n": per, "lanes": lanes, "shroud": shroud, "first": "1", "last": n.to_string(), "k": extra / pitch}),
        false,
    );
    for key in ["A", "B"] {
        let x = p.dims.iter().find(|x| x.key == key).expect("in the list");
        fig["dims"][key] = f(symbol_id("d/dim", 0, x), key);
    }
    fig["mark"] = "page:dim:0|pin:0".into();
    let series = format!("{}{}", &ctx.maker.prefix[..2], ctx.rng.range(12, 98));
    let plate = *ctx.rng.pick(&["S", "G", "T"]);
    let dash = *ctx.rng.pick(&["-", "", "/"]);
    let (mut rows, mut number) = (Vec::new(), String::new());
    for i in 0..count {
        let k = first + i;
        let no = format!("{series}{dash}{:02}{plate}", k * lanes);
        let hit = i == target;
        if hit {
            number.clone_from(&no);
        }
        let dim = |key: &str, v: f64| {
            let s = ctx.h.fixed(v, 2);
            if hit {
                f(format!("dim:0:{key}:nom"), s)
            } else {
                c(s)
            }
        };
        rows.push(vec![
            if hit { f("order:0:number", &no) } else { c(&no) },
            if hit {
                f("order:0:terminals", n.to_string())
            } else {
                c((k * lanes).to_string())
            },
            dim("A", a(k)),
            dim("B", b(k)),
            c(["1000", "500", "250"][(k / 5).min(2)]),
        ]);
    }
    let letter = |key: &str| f(format!("sym:dim:0:{key}"), key);
    let head = vec![
        ctx.c(&words::ORDER_CODE),
        ctx.c(&words::POLES),
        letter("A"),
        letter("B"),
        ctx.c(&words::PACKING),
    ];
    let mut models = with(
        table(vec!["1.4fr", "1fr", "1fr", "1fr", "1fr"], "lcccc", head, rows),
        "mark",
        "page:order",
    );
    let cols = vec![
        col("positions", Some("nominal"), "", Form::Number),
        col("spacing", None, "mm", Form::Number),
        col("body_length", None, "mm", Form::Number),
        col("", None, "", Form::Number),
    ];
    let lines = variants::materials(ctx, "plug_connector");
    let (mechanical, facts) = data::mechanics(ctx, lines);
    let more = More {
        mechanical: facts,
        tables: vec![measured(ctx, &mut models, 0, "order_code", cols)],
        ..More::default()
    };
    let unit = json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)});
    let mut groups = vec![Group::new(
        Slot::Outline,
        ctx.c(&words::OUTLINE),
        vec![fig, cap(models, ctx.t(&words::SIZES)), unit],
    )];
    if ctx.flip(0.5) {
        let holes = json!({"kind": "holes", "n": per.min(12), "lanes": lanes, "p": ctx.h.num(pitch), "d": ctx.h.num(if pitch < 2.0 { 0.7 } else { 1.02 })});
        groups.push(Group::new(Slot::Outline, ctx.c(&words::LAND), vec![holes]));
    }
    groups.push(mechanical);
    let mut r = Rows::default();
    let volts = *ctx.rng.pick(&[50.0, 100.0, 125.0, 250.0, 300.0]);
    let amps = *ctx.rng.pick(&[0.5, 1.0, 1.5, 2.0, 3.0, 7.0]);
    r.add(
        Tab::Spec,
        "rated_voltage",
        REC,
        words::RATED_VOLTAGE,
        "U_{N}",
        [N, N, Some(volts)],
        "V",
    );
    r.add(
        Tab::Spec,
        "rated_current",
        REC,
        words::RATED_CURRENT,
        "I_{N}",
        [N, N, Some(amps)],
        "A",
    );
    r.add(
        Tab::Spec,
        "contact_resistance",
        GUA,
        words::CONTACT_RESISTANCE,
        "R_{C}",
        [N, N, Some(20.0)],
        "mΩ",
    );
    r.add(
        Tab::Spec,
        "insulation_resistance",
        GUA,
        words::INSULATION,
        "R_{I}",
        [Some(1000.0), N, N],
        "MΩ",
    );
    r.add(
        Tab::Spec,
        "insulation_voltage",
        GUA,
        words::WITHSTAND,
        "U_{T}",
        [Some(volts * 4.0), N, N],
        "V",
    );
    ambient(ctx, &mut r, Tab::Spec);
    let pins = bare(&(1..=n).map(|i| i.to_string()).collect::<Vec<_>>());
    own(Own {
        class: "plug_connector",
        title: titles[usize::from(!shroud)],
        package: p,
        pins,
        number,
        rows: r,
        more,
        groups,
    })
}

const LATCHING: T = T {
    en: "Latching Signal Relay, one coil",
    zh: "单线圈磁保持信号继电器",
    ja: "1コイルラッチング信号用リレー",
    de: "Bistabiles Signalrelais, eine Spule",
    seen: "",
};
/// Terminals of a part seen from below: number, place along and across in parts of the body.
type Feet = Vec<(&'static str, f64, f64)>;

fn relay(ctx: &mut Ctx) -> Made {
    let titles = words::TITLES.iter().find(|t| t.0 == "relay").expect("a title").1;
    let signal = ctx.flip(0.4);
    let (l, w, h) = if signal {
        *ctx.rng
            .pick(&[(14.0, 9.0, 5.0), (15.0, 7.5, 8.2), (10.6, 7.2, 9.0)])
    } else {
        *ctx.rng.pick(&[
            (19.0, 15.2, 15.6),
            (28.6, 12.4, 24.8),
            (20.4, 9.8, 15.2),
            (29.0, 12.7, 15.7),
        ])
    };
    // Two changeover contacts, one, or a single make contact.
    let poles = if signal { 2 } else { ctx.rng.below(2) };
    let (coil, com, nc, no) = (words::RELAY[0], words::RELAY[1], words::RELAY[2], words::RELAY[3]);
    let (feet, uses): (Feet, Vec<T>) = match poles {
        2 => (
            vec![
                ("1", 0.1, 1.0),
                ("2", 0.37, 1.0),
                ("3", 0.63, 1.0),
                ("4", 0.9, 1.0),
                ("5", 0.9, 0.0),
                ("6", 0.63, 0.0),
                ("7", 0.37, 0.0),
                ("8", 0.1, 0.0),
            ],
            vec![coil, nc, com, no, no, com, nc, coil],
        ),
        1 => (
            vec![
                ("1", 0.12, 1.0),
                ("2", 0.5, 1.0),
                ("3", 0.88, 1.0),
                ("4", 0.88, 0.0),
                ("5", 0.12, 0.0),
            ],
            vec![coil, com, no, nc, coil],
        ),
        _ => (
            vec![
                ("1", 0.12, 1.0),
                ("2", 0.88, 1.0),
                ("3", 0.88, 0.0),
                ("4", 0.12, 0.0),
            ],
            vec![coil, com, no, coil],
        ),
    };
    let (sx, sy) = (round(l * 0.78, 2), round(w * 0.72, 2));
    let tail = round(ctx.rng.between(3.0, 4.2), 1);
    let fixed = |key, meaning, v: f64, t: f64| span(key, meaning, v - t, v, v + t);
    let mut d = vec![
        fixed("L", "body_length", l, 0.3),
        fixed("W", "body_width", w, 0.3),
        fixed("H", "height", h, 0.3),
        fixed("T", "lead_length", tail, 0.3),
        exact("P", "other", sx),
        exact("Q", "other", sy),
    ];
    lettered(ctx, &mut d);
    let p = free("", feet.len() as u32, (l, w), d);
    let letters = ctx.flip(0.4);
    let at: Vec<Value> = feet.iter().map(|(n, x, y)| json!([n, x, y])).collect();
    let g = json!({"l": l, "w": w, "h": h, "t": tail, "feet": at, "round": false});
    let mut out = outline(ctx, "body", &p, g, letters);
    out.items[0]["mark"] = "page:dim:0|pin:0".into();
    let wiring = json!({"kind": "wiring", "region": "contact", "poles": poles, "feet": feet.iter().map(|x| x.0).collect::<Vec<_>>(), "mark": "page:pin:0", "cap": ctx.t(&words::BOTTOM_VIEW)});
    let named = ctx.flip(0.55);
    let mut items = vec![wiring];
    let numbers: Vec<String> = feet.iter().map(|x| x.0.to_owned()).collect();
    let pins = if named {
        // The table says what a terminal is connected to; that is its name.
        let head = vec![ctx.c(&words::PIN), ctx.c(&words::NAME)];
        let rows = numbers
            .iter()
            .zip(&uses)
            .map(|(n, u)| vec![f(format!("num:0:{n}"), n), ctx.cell(format!("pin:0:{n}:name"), u)])
            .collect();
        items.push(with(
            table(vec!["auto", "160pt"], "cl", head, rows),
            "center",
            true,
        ));
        numbers
            .iter()
            .zip(&uses)
            .map(|(n, u)| Pin {
                number: n.clone(),
                signal: Signal {
                    name: ctx.one(u),
                    kind: Kind::Analog,
                    text: String::new(),
                    alts: vec![],
                },
            })
            .collect()
    } else {
        bare(&numbers)
    };
    let mut r = Rows::default();
    let volts = *ctx.rng.pick(if signal {
        &[60.0, 125.0, 220.0][..]
    } else {
        &[250.0, 277.0, 400.0]
    });
    let amps = *ctx.rng.pick(if signal {
        &[0.5, 1.0, 2.0][..]
    } else {
        &[5.0, 8.0, 10.0, 16.0]
    });
    r.add(
        Tab::Spec,
        "contact_voltage",
        "nominal",
        words::RATED_VOLTAGE,
        "U_{N}",
        [N, Some(volts), N],
        "V",
    );
    r.add(
        Tab::Spec,
        "contact_current",
        "nominal",
        words::RATED_CURRENT,
        "I_{N}",
        [N, Some(amps), N],
        "A",
    );
    r.add(
        Tab::Spec,
        "contact_resistance",
        GUA,
        words::CONTACT_RESISTANCE,
        "R_{C}",
        [N, N, Some(100.0)],
        "mΩ",
    );
    r.add(
        Tab::Spec,
        "",
        GUA,
        words::INSULATION,
        "R_{I}",
        [Some(1000.0), N, N],
        "MΩ",
    );
    let life = *ctx.rng.pick(&[10.0, 20.0, 50.0]);
    // The narrow face has no raised six.
    let millions = if ctx.st.font.ends_with("Narrow") {
        "× 1 000 000"
    } else {
        "× 10⁶"
    };
    r.add(Tab::Spec, "", GUA, words::LIFE, "–", [N, Some(life), N], millions);
    ambient(ctx, &mut r, Tab::Spec);
    let latching = signal && ctx.flip(0.35);
    // A latching relay has no voltage at which it lets go by itself.
    let drop_out = !latching && ctx.flip(0.6);
    let power = ctx.flip(0.4);
    let coils = [3.0, 5.0, 6.0, 9.0, 12.0, 24.0, 48.0];
    let target = ctx.rng.below(coils.len());
    let milliwatts = if signal {
        140.0
    } else {
        *ctx.rng.pick(&[360.0, 400.0, 530.0])
    };
    let series = format!("{}{}", &ctx.maker.prefix[..2], ctx.rng.range(102, 978));
    let form = ["A", "C", "2C"][poles];
    let mut number = String::new();
    let rows = coils
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let no = format!("{series}-{form}-{v:.0}V");
            let hit = i == target;
            if hit {
                number.clone_from(&no);
            }
            let mut row = vec![
                if hit { f("order:0:number", &no) } else { c(&no) },
                {
                    let text = format!("{v:.0}");
                    if hit {
                        f(
                            rated(&mut r, "coil_voltage", "nominal", &Amount::nom(*v, "V")),
                            text,
                        )
                    } else {
                        c(text)
                    }
                },
                c(format!("{:.1}", milliwatts / v)),
                {
                    let ohms = (v * v / milliwatts * 1000.0).round();
                    let text = format!("{ohms:.0} ±10 %");
                    if hit {
                        f(
                            rated(&mut r, "coil_resistance", "nominal", &Amount::nom(ohms, "Ω")),
                            text,
                        )
                    } else {
                        c(text)
                    }
                },
                {
                    let least = round(v * 0.75, 2);
                    let text = ctx.h.num(least);
                    if hit {
                        f(
                            rated(&mut r, "operate_voltage", GUA, &Amount::max(least, "V")),
                            text,
                        )
                    } else {
                        c(text)
                    }
                },
            ];
            if drop_out {
                let least = round(v * if signal { 0.1 } else { 0.05 }, 2);
                let text = ctx.h.num(least);
                row.push(if hit {
                    f(
                        rated(&mut r, "release_voltage", GUA, &Amount::min(least, "V")),
                        text,
                    )
                } else {
                    c(text)
                });
            }
            if power {
                row.push(c(ctx.h.num(milliwatts)));
            }
            row
        })
        .collect();
    let mut head = vec![
        ctx.c(&words::ORDER_CODE),
        c(format!("{} (V)", ctx.t(&words::COIL_VOLTAGE))),
        c("I (mA)"),
        c(format!("{} (Ω)", ctx.t(&words::COIL_RESISTANCE))),
        c(format!("{} max. (V)", ctx.t(&words::OPERATE))),
    ];
    let mut cols = vec![
        col("coil_voltage", Some("nominal"), "V", Form::Number),
        col("", None, "mA", Form::Number),
        col("coil_resistance", Some("nominal"), "Ω", Form::Number),
        col("operate_voltage", Some(GUA), "V", Form::Number),
    ];
    let mut widths = vec!["1.4fr", "1.2fr", "0.7fr", "1.2fr", "0.8fr"];
    if drop_out {
        head.push(c(format!("{} min. (V)", ctx.t(&words::RELEASE))));
        cols.push(col("release_voltage", Some(GUA), "V", Form::Number));
        widths.push("0.8fr");
    }
    if power {
        head.push(c("P (mW)"));
        cols.push(col("", None, "mW", Form::Number));
        widths.push("0.7fr");
    }
    let align = format!("l{}", "c".repeat(cols.len()));
    let mut coil = with(table(widths, &align, head, rows), "mark", "page:order");
    // A latching relay stays where its last pulse has put it.
    let rest = Some(false);
    let (off, on, back) = if latching {
        ("reset", "set", Some(false))
    } else {
        ("at rest", "energised", Some(true))
    };
    let joined = match poles {
        2 => contacts(
            &[],
            &[
                (off, rest, &[&["3", "2"], &["6", "7"]]),
                (on, back, &[&["3", "4"], &["6", "5"]]),
            ],
        ),
        1 => contacts(&[], &[(off, rest, &[&["2", "4"]]), (on, back, &[&["2", "3"]])]),
        _ => contacts(&[], &[(off, rest, &[]), (on, back, &[&["2", "3"]])]),
    };
    let lines = variants::materials(ctx, "relay");
    let (mechanical, facts) = data::mechanics(ctx, lines);
    let more = More {
        mechanical: facts,
        tables: vec![measured(ctx, &mut coil, 0, "order_code", cols)],
        contacts: Some(joined),
        ..More::default()
    };
    let groups = vec![
        out,
        Group::new(Slot::Pins, ctx.c(&words::PINOUT), items),
        Group::new(Slot::Sizes, ctx.c(&words::RELAY[0]), vec![coil]),
        mechanical,
    ];
    own(Own {
        class: "relay",
        title: if latching {
            LATCHING
        } else {
            titles[usize::from(signal)]
        },
        package: p,
        pins,
        number,
        rows: r,
        more,
        groups,
    })
}

fn switch(ctx: &mut Ctx) -> Made {
    let titles = words::TITLES.iter().find(|t| t.0 == "switch").expect("a title").1;
    let tact = ctx.flip(0.65);
    let (l, w) = if tact {
        *ctx.rng
            .pick(&[(6.2, 6.0), (4.5, 4.4), (12.2, 12.0), (5.2, 5.1), (3.9, 2.9)])
    } else {
        *ctx.rng.pick(&[(8.6, 4.4), (11.6, 4.0), (6.7, 2.7), (12.7, 6.6)])
    };
    let feet: Feet = if tact {
        vec![
            ("1", 0.14, 1.0),
            ("2", 0.86, 1.0),
            ("3", 0.14, 0.0),
            ("4", 0.86, 0.0),
        ]
    } else {
        vec![("1", 0.22, 0.5), ("2", 0.5, 0.5), ("3", 0.78, 0.5)]
    };
    let heights = if l < 6.0 {
        [1.5, 2.0, 2.5, 3.8, 5.0]
    } else {
        [4.3, 5.0, 7.0, 9.5, 13.0]
    };
    let target = ctx.rng.below(heights.len());
    let h = if tact { heights[target] } else { 5.5 };
    let step = round(l * if tact { 0.72 } else { 0.28 }, 2);
    let fixed = |key, meaning, v: f64, t: f64| span(key, meaning, v - t, v, v + t);
    let mut d = vec![
        fixed("L", "body_length", l, 0.2),
        fixed("W", "body_width", w, 0.2),
        fixed("H", "height", h, 0.2),
        fixed("T", "lead_length", 3.5, 0.2),
        exact("P", "pitch", step),
    ];
    if tact {
        d.push(exact("Q", "other", round(w * 0.75, 2)));
    }
    lettered(ctx, &mut d);
    let mut p = free("", feet.len() as u32, (l, w), d);
    p.pitch = step;
    let letters = ctx.flip(0.35);
    let at: Vec<Value> = feet.iter().map(|(n, x, y)| json!([n, x, y])).collect();
    let g = json!({"l": l, "w": w, "h": h, "t": 3.5, "feet": at, "round": tact, "slide": !tact});
    let mut out = outline(ctx, "body", &p, g, letters);
    out.items[0]["mark"] = "page:dim:0|pin:0".into();
    let circuit = json!({"kind": if tact { "wiring-key" } else { "wiring-slide" }, "region": "contact", "mark": "page:pin:0", "cap": ctx.t(&words::CIRCUIT)});
    let pins = bare(&feet.iter().map(|x| x.0.to_owned()).collect::<Vec<_>>());
    let mut r = Rows::default();
    let volts = *ctx.rng.pick(&[12.0, 24.0, 32.0, 50.0]);
    let amps = *ctx.rng.pick(&[0.05, 0.1, 0.3, 0.5]);
    r.add(
        Tab::Spec,
        "contact_voltage",
        "nominal",
        words::RATED_VOLTAGE,
        "U_{N}",
        [N, Some(volts), N],
        "V",
    );
    r.add(
        Tab::Spec,
        "contact_current",
        "nominal",
        words::RATED_CURRENT,
        "I_{N}",
        [N, Some(amps), N],
        "A",
    );
    r.add(
        Tab::Spec,
        "contact_resistance",
        GUA,
        words::CONTACT_RESISTANCE,
        "R_{C}",
        [N, N, Some(100.0)],
        "mΩ",
    );
    r.add(
        Tab::Spec,
        "insulation_resistance",
        GUA,
        words::INSULATION,
        "R_{I}",
        [Some(100.0), N, N],
        "MΩ",
    );
    if tact {
        r.add(Tab::Spec, "", GUA, words::FORCE, "F", [N, Some(1.6), N], "N");
    }
    ambient(ctx, &mut r, Tab::Spec);
    let series = format!("{}{}", &ctx.maker.prefix[..2], ctx.rng.range(12, 98));
    let codes: Vec<(String, String)> = if tact {
        heights
            .iter()
            .map(|x| (format!("{:03.0}", x * 10.0), format!("{} mm", ctx.h.num(*x))))
            .collect()
    } else {
        vec![("SP".into(), "SPDT".into())]
    };
    let mine = codes[if tact { target } else { 0 }].0.clone();
    let (tape, tapes, _) = packed(ctx, ["T", "R", "B"]);
    let number = format!("{series}-{mine}{tape}");
    let t = titles[usize::from(!tact)];
    let label = if tact { words::SIZE } else { words::RELAY[4] };
    let (k, codes) = key(
        ctx,
        &number,
        vec![
            segment(&series, words::SERIES, vec![(series.clone(), ctx.cell("", &t))]),
            segment(mine, label, codes.into_iter().map(|(a, b)| (a, c(b))).collect()),
            segment(tape, words::PACKING, tapes),
        ],
    );
    let wiring = Group::new(Slot::Pins, ctx.c(&words::PINOUT), vec![circuit]);
    let lines = variants::materials(ctx, "switch");
    let (mechanical, facts) = data::mechanics(ctx, lines);
    let joined = if tact {
        let always: [&[&str]; 2] = [&["1", "2"], &["3", "4"]];
        contacts(
            &always,
            &[
                ("at rest", Some(false), &[]),
                ("pressed", Some(true), &[&["1", "3"]]),
            ],
        )
    } else {
        contacts(
            &[],
            &[
                ("1", Some(false), &[&["2", "1"]]),
                ("2", Some(false), &[&["2", "3"]]),
            ],
        )
    };
    own(Own {
        class: "switch",
        title: t,
        package: p,
        pins,
        number,
        rows: r,
        more: More {
            codes,
            contacts: Some(joined),
            mechanical: facts,
            ..More::default()
        },
        groups: vec![out, wiring, mechanical, k],
    })
}

fn led(ctx: &mut Ctx) -> Made {
    let (size, l, w, h, a, b) = *ctx.rng.pick(&[
        ("2835", 3.5, 2.8, 0.7, 0.7, 2.1),
        ("3528", 3.5, 2.8, 1.9, 0.8, 2.2),
        ("0805", 2.0, 1.25, 0.8, 0.4, 1.2),
        ("0603", 1.6, 0.8, 0.6, 0.3, 0.7),
        ("5630", 5.6, 3.0, 0.9, 0.9, 2.0),
    ]);
    let mut d = vec![
        around(&mut ctx.rng, "L", "body_length", l, 0.1),
        around(&mut ctx.rng, "W", "body_width", w, 0.1),
        around(&mut ctx.rng, "H", "height", h, 0.1),
        around(&mut ctx.rng, "a", "lead_length", a, 0.05),
        around(&mut ctx.rng, "b", "lead_width", b, 0.05),
    ];
    lettered(ctx, &mut d);
    let p = free(size, 2, (l, w), d);
    let letters = ctx.flip(0.4);
    let mut out = outline(ctx, "led", &p, json!({}), letters);
    let full = ctx.flip(0.6);
    let names = if full { ["Cathode", "Anode"] } else { ["C", "A"] };
    let fact = |i: usize| f(format!("d/pin:0:{}:name", i + 1), names[i]);
    out.items[0]["pins"] = json!([fact(0), fact(1)]);
    out.items[0]["mark"] = "page:dim:0|pin:0".into();
    let pins: Vec<Pin> = plain_pins(&names)
        .into_iter()
        .enumerate()
        .map(|(i, signal)| Pin {
            number: (i + 1).to_string(),
            signal,
        })
        .collect();
    let mut r = Rows::default();
    let i = *ctx.rng.pick(&[20.0, 25.0, 30.0, 60.0, 150.0]);
    // Code, wavelengths and forward voltage of a colour; white has no wavelength.
    let bins = [
        ("R", "620–630 nm", 625.0, 2.0),
        ("Y", "585–595 nm", 590.0, 2.1),
        ("G", "520–535 nm", 527.0, 3.1),
        ("B", "460–470 nm", 465.0, 3.0),
        ("W", "4000 K", 0.0, 3.0),
    ];
    let (bin, _, nm, vf) = *ctx.rng.pick(&bins);
    let vf = round(vf + ctx.rng.between(-0.1, 0.3), 1);
    r.add(
        Tab::Abs,
        "forward_current",
        ABS,
        words::FORWARD,
        "I_{F}",
        [N, N, Some(i)],
        "mA",
    );
    r.add(
        Tab::Abs,
        "reverse_voltage",
        ABS,
        words::REVERSE_LED,
        "V_{R}",
        [N, N, Some(5.0)],
        "V",
    );
    r.add(
        Tab::Abs,
        "power_dissipation",
        ABS,
        words::DISSIPATION,
        "P_{D}",
        [N, N, Some((i * (vf + 0.4)).round())],
        "mW",
    );
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    let test = at("I_{F}", (i * 0.7).round(), "mA");
    r.add(
        Tab::Char,
        "forward_voltage",
        GUA,
        words::FORWARD_VOLTAGE,
        "V_{F}",
        [Some(round(vf - 0.2, 1)), Some(vf), Some(round(vf + 0.4, 1))],
        "V",
    )
    .conditions
    .push(test.clone());
    r.add(
        Tab::Char,
        "reverse_current",
        GUA,
        words::REVERSE_CURRENT,
        "I_{R}",
        [N, N, Some(10.0)],
        "µA",
    )
    .conditions
    .push(at("V_{R}", 5.0, "V"));
    let cd = ctx.rng.range(4, 90) as f64 * 10.0;
    r.add(
        Tab::Char,
        "luminous_intensity",
        GUA,
        words::LUMINOUS,
        "I_{V}",
        [Some(cd), Some(cd * 1.6), N],
        "mcd",
    )
    .conditions
    .push(test.clone());
    if nm > 0.0 {
        r.add(
            Tab::Char,
            "wavelength",
            "typical",
            words::WAVELENGTH,
            "λ_{D}",
            [Some(nm - 4.0), Some(nm), Some(nm + 4.0)],
            "nm",
        )
        .conditions
        .push(test);
    }
    r.add(
        Tab::Char,
        "viewing_angle",
        "typical",
        words::VIEWING,
        "2θ_{1/2}",
        [N, Some(120.0), N],
        "°",
    );
    let series = format!("{}L", &ctx.maker.prefix[..2]);
    let (tape, tapes, _) = packed(ctx, ["T", "R", "B"]);
    let number = format!("{series}{size}{bin}-{tape}");
    let t = title(ctx, "led");
    let (k, codes) = key(
        ctx,
        &number,
        vec![
            segment(&series, words::SERIES, vec![(series.clone(), ctx.cell("", &t))]),
            segment(
                size,
                words::SIZE,
                vec![(size.to_owned(), f("order:0:package|pkg:0:name", size))],
            ),
            segment(
                bin,
                words::WAVELENGTH,
                bins.iter().map(|b| (b.0.to_owned(), c(b.1))).collect(),
            ),
            segment(tape, words::PACKING, tapes),
        ],
    );
    own(Own {
        class: "led",
        title: t,
        package: p,
        pins,
        number,
        rows: r,
        more: More {
            codes,
            ..More::default()
        },
        groups: vec![out, k],
    })
}

fn opto(ctx: &mut Ctx) -> Made {
    let n = *ctx.rng.pick(&[4_u32, 4, 6, 8]);
    let l = scheme(ctx);
    let (span_, body) = *ctx.rng.pick(&[(7.62, 6.5), (10.0, 6.5), (7.0, 4.4)]);
    let along = round(f64::from(n / 2 - 1) * 2.54 + 2.04, 2);
    let rng = &mut ctx.rng;
    let mut d = vec![
        around(rng, "A", "height", if body > 5.0 { 3.5 } else { 2.0 }, 0.2),
        around(rng, "A1", "standoff", 0.2, 0.08),
        around(rng, "b", "lead_width", 0.45, 0.08),
        around(rng, "c", "lead_thickness", 0.25, 0.04),
        around(rng, "D", "body_length", along, 0.2),
        around(rng, "E", "lead_span", span_, 0.3),
        around(rng, "E1", "body_width", body, 0.2),
        exact("e", "pitch", 2.54),
        around(rng, "L", "lead_length", 0.8, 0.2),
    ];
    letters(rng, &mut d, l);
    if l == Letters::Alphabet {
        d.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    }
    let printed = format!("{}{n}", *rng.pick(&["SMD-", "SOP-", "SMD"]));
    let p = Package {
        shape: Shape::Dual,
        span: span_,
        pitch: 2.54,
        body: (body, along),
        ..free(&printed, n, (body, along), d)
    };
    let names: Vec<&str> = match n {
        4 => vec!["Anode", "Cathode", "Emitter", "Collector"],
        6 => vec!["Anode", "Cathode", "NC", "Emitter", "Collector", "Base"],
        _ => vec![
            "Anode 1",
            "Cathode 1",
            "Cathode 2",
            "Anode 2",
            "Emitter 2",
            "Collector 2",
            "Collector 1",
            "Emitter 1",
        ],
    };
    let vs = vec![Variant {
        pins: plain_pins(&names)
            .into_iter()
            .enumerate()
            .map(|(i, signal)| Pin {
                number: (i + 1).to_string(),
                signal,
            })
            .collect(),
        package: p,
    }];
    let part_ = Part {
        number: String::new(),
        title: String::new(),
        variants: vs.clone(),
        ratings: vec![],
        orders: vec![],
        class: "ic",
    };
    let mut items =
        vec![json!({"kind": "coupler", "n": n, "mark": "page:pin:0", "cap": ctx.t(&words::TOP_VIEW)})];
    let form = if ctx.flip(0.5) { Pins::Prose } else { Pins::Flat };
    items.extend(super::tables::pins(ctx, &part_, &[0], form, None, false));
    let g = Group::new(Slot::Pins, ctx.c(&words::PINOUT), items);
    let mut r = Rows::default();
    let i = *ctx.rng.pick(&[50.0, 60.0, 80.0]);
    r.add(
        Tab::Abs,
        "forward_current",
        ABS,
        words::FORWARD,
        "I_{F}",
        [N, N, Some(i)],
        "mA",
    );
    r.add(
        Tab::Abs,
        "reverse_voltage",
        ABS,
        words::REVERSE_LED,
        "V_{R}",
        [N, N, Some(6.0)],
        "V",
    );
    r.add(
        Tab::Abs,
        "collector_emitter_voltage",
        ABS,
        words::COLLECTOR_EMITTER,
        "V_{CEO}",
        [N, N, Some(*ctx.rng.pick(&[35.0, 70.0, 80.0]))],
        "V",
    );
    r.add(
        Tab::Abs,
        "power_dissipation",
        ABS,
        words::DISSIPATION,
        "P_{tot}",
        [N, N, Some(200.0)],
        "mW",
    );
    r.add(
        Tab::Char,
        "insulation_voltage",
        GUA,
        words::ISOLATION,
        "V_{iso}",
        [Some(*ctx.rng.pick(&[3750.0, 5000.0])), N, N],
        "V",
    );
    storage(ctx, &mut r, Tab::Abs);
    // Printed among the maximum ratings and nowhere else: the guideline still takes it for the operating range.
    ambient(ctx, &mut r, Tab::Abs);
    r.add(
        Tab::Char,
        "",
        GUA,
        words::FORWARD_VOLTAGE,
        "V_{F}",
        [N, Some(1.2), Some(1.4)],
        "V",
    )
    .conditions
    .push(at("I_{F}", 20.0, "mA"));
    r.add(
        Tab::Char,
        "current_transfer_ratio",
        GUA,
        words::TRANSFER,
        "CTR",
        [Some(50.0), N, Some(600.0)],
        "%",
    )
    .conditions
    .push(at("I_{F}", 5.0, "mA"));
    let t = title(ctx, "opto");
    whole(ctx, "optocoupler", t, vs, r, vec![g])
}

fn module(ctx: &mut Ctx) -> Made {
    let n = *ctx.rng.pick(&[6_u32, 6, 8, 10]);
    let mut p = package::module(&mut ctx.rng, n);
    // The older sets print numbers at every line of a module; here a table may name them.
    for (d, s) in p.dims.iter_mut().zip("ABCDEFGHJ".chars()) {
        d.symbol = s.into();
    }
    let mut order: Vec<usize> = (0..5).collect();
    order.extend(if n > 6 { vec![5, 2, 3] } else { vec![5] });
    while order.len() < n as usize {
        order.push(6);
    }
    ctx.rng.shuffle(&mut order);
    let v: Vec<Signal> = order
        .iter()
        .map(|i| entry(ctx, &words::MODULE[*i], None))
        .collect();
    let vs = variants(ctx, vec![p], v);
    let list = Part {
        number: String::new(),
        title: String::new(),
        variants: vs.clone(),
        ratings: vec![],
        orders: vec![],
        class: "module",
    };
    let form = *ctx.rng.pick(&[Pins::Flat, Pins::NameFirst, Pins::Prose]);
    let text = ctx.flip(0.7);
    let items = pins(ctx, &list, &[0], form, None, text);
    let g = Group::new(Slot::Pins, ctx.c(&words::PINS), items);
    let mut r = Rows::default();
    let (lo, hi) = *ctx
        .rng
        .pick(&[(4.5, 9.0), (9.0, 18.0), (18.0, 36.0), (36.0, 75.0), (9.0, 36.0)]);
    let out = *ctx.rng.pick(&[3.3, 5.0, 12.0, 15.0, 24.0]);
    let amps = round(ctx.rng.between(0.3, 6.0), 2);
    r.add(
        Tab::Abs,
        "supply_voltage",
        ABS,
        words::MODULE_INPUT,
        "V_{in}",
        [Some(-0.7), N, Some(round(hi * 1.3, 0))],
        "V",
    );
    storage(ctx, &mut r, Tab::Abs);
    solder(ctx, &mut r);
    r.add(
        Tab::Rec,
        "supply_voltage",
        REC,
        words::MODULE_INPUT,
        "V_{in}",
        [Some(lo), N, Some(hi)],
        "V",
    );
    r.add(
        Tab::Rec,
        "output_current",
        REC,
        words::OUTPUT_CURRENT,
        "I_{out}",
        [N, N, Some(amps)],
        "A",
    );
    r.add(
        Tab::Rec,
        "output_voltage",
        REC,
        words::OUTPUT_VOLTAGE,
        "V_{out}",
        [Some(round(out * 0.98, 2)), N, Some(round(out * 1.02, 2))],
        "V",
    );
    ambient(ctx, &mut r, Tab::Rec);
    r.add(
        Tab::Char,
        "",
        GUA,
        words::EFFICIENCY,
        "η",
        [N, Some(ctx.rng.range(78, 94) as f64), N],
        "%",
    );
    let t = title(ctx, "module");
    if t.en.starts_with("Isolated") {
        r.add(
            Tab::Char,
            "",
            GUA,
            words::ISOLATION,
            "V_{iso}",
            [Some(1500.0), N, N],
            "V",
        );
    }
    let lines = variants::materials(ctx, "module");
    let (mechanical, facts) = data::mechanics(ctx, lines);
    let mut made = whole(ctx, "module", t, vs, r, vec![g, mechanical]);
    made.more.mechanical = facts;
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_its_sheets() {
        assert_eq!(CLASSES.iter().map(|c| c.1).sum::<usize>(), 3000);
        assert_eq!(CLASSES.len(), 48);
        for (c, n) in CLASSES {
            assert!(*n >= 40, "{c}");
            // Panics when the taxonomy does not know the name.
            crate::facts::asks(c, "pins");
        }
        assert_eq!(words::TITLES[0].1.len(), words::THEMES.len());
    }
}
