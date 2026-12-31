//! Second products of categories that would else have one shape: Zener diodes and bridges, oscillators, seven-segment
//! digits, light detectors, DIP switches and encoders, loudspeakers.

use super::data::Line;
use super::hardware::{Mounted, With, around_body, line, mounted_with, nominal, owned, pick, w};
use super::*;

const LIGHT_CURRENT: T = w("Light current", "光电流", "光電流", "Fotostrom");
const DARK: T = w("Dark current", "暗电流", "暗電流", "Dunkelstrom");
const PEAK: T = w(
    "Peak sensitivity wavelength",
    "峰值灵敏度波长",
    "ピーク感度波長",
    "Wellenlänge der max. Empfindlichkeit",
);
const STABILITY: T = w(
    "Frequency stability",
    "频率稳定度",
    "周波数安定度",
    "Frequenzstabilität",
);
const ZENER: T = w("Zener voltage", "稳压电压", "ツェナー電圧", "Zenerspannung");
const ZENER_Z: T = w("Zener impedance", "动态阻抗", "動作抵抗", "Zenerimpedanz");
const PULSES: T = w(
    "Pulses per revolution",
    "每转脉冲数",
    "1回転当たりのパルス数",
    "Impulse je Umdrehung",
);
const DETENTS: T = w("Detents", "定位数", "クリック数", "Rastungen");
const TORQUE: T = w("Operating torque", "操作力矩", "操作トルク", "Betätigungsmoment");
const ROTATIONS: T = w(
    "Rotational life",
    "旋转寿命",
    "回転寿命",
    "Lebensdauer (Umdrehungen)",
);
const CONTACT: T = w("Contact material", "触点材料", "接点材質", "Kontaktwerkstoff");
const HOUSING: T = w("Housing", "外壳材料", "ハウジング材質", "Gehäusewerkstoff");
const TRAVEL: T = w("Travel", "行程", "ストローク", "Schaltweg");
const FORCE: T = w("Operating force", "操作力", "操作力", "Betätigungskraft");
const MASS: T = w("Weight", "重量", "質量", "Gewicht");
const POSITIONS: T = w("Positions", "位数", "極数", "Polzahl");
const CONE: T = w("Cone", "振膜", "振動板", "Membran");
const COLOUR: T = w("Colour", "颜色", "発光色", "Farbe");

/// The materials and forces a sheet of a connector, relay, switch or converter gives beside its limits.
pub fn materials(ctx: &mut Ctx, class: &str) -> Vec<Line> {
    let flame = line(
        w("Flammability", "阻燃等级", "難燃性", "Brennbarkeitsklasse"),
        "flammability",
        "UL 94 V-0",
    );
    match class {
        "plug_connector" => vec![
            line(HOUSING, "material", pick(ctx, &["PA66", "LCP", "PBT", "PA9T"])),
            line(
                CONTACT,
                "contact_material",
                pick(ctx, &["Brass", "Phosphor bronze", "Copper alloy"]),
            ),
            line(
                w("Plating", "镀层", "めっき", "Kontaktoberfläche"),
                "finish",
                pick(ctx, &["Tin plated", "Gold plated", "Gold over nickel"]),
            ),
            flame,
            line(
                w("Withdrawal force", "拔出力", "抜去力", "Ziehkraft"),
                "withdrawal_force",
                pick(ctx, &["min. 0.5 N", "min. 0.8 N", "min. 1.5 N"]),
            ),
        ],
        "relay" => vec![
            line(
                CONTACT,
                "contact_material",
                pick(ctx, &["AgSnO2", "AgNi", "AgNi + Au"]),
            ),
            line(MASS, "mass", pick(ctx, &["2.5 g", "7 g", "12 g", "18 g"])),
            line(
                w("Protection class", "防护等级", "保護等級", "Schutzart"),
                "ingress_protection",
                pick(ctx, &["IP40", "IP50", "IP67"]),
            ),
        ],
        "switch" => vec![
            line(
                TRAVEL,
                "travel",
                pick(ctx, &["0.25 mm", "0.3 mm", "1.5 mm", "2 mm"]),
            ),
            line(
                CONTACT,
                "contact_material",
                pick(ctx, &["Phosphor bronze", "Stainless steel"]),
            ),
            line(
                w(
                    "Mechanical life",
                    "机械寿命",
                    "機械的寿命",
                    "Mechanische Lebensdauer",
                ),
                "mechanical_life",
                pick(ctx, &["10000", "50000", "100000", "500000"]),
            ),
        ],
        _ => vec![
            line(
                HOUSING,
                "material",
                pick(ctx, &["Copper", "PBT", "Aluminium 6063-T5"]),
            ),
            flame,
            line(MASS, "mass", pick(ctx, &["1.8 g", "4.3 g", "12 g", "28 g"])),
        ],
    }
}

/// A Zener diode in the outline of a small diode, with the table of its sisters.
pub fn zener(ctx: &mut Ctx) -> Made {
    let family = *ctx.rng.pick(&[Family::Sod, Family::MoldedDiode]);
    let want = Want {
        family,
        min: 2,
        max: 2,
    };
    let package = package::from_table(&mut ctx.rng, &want, Letters::Alphabet, false);
    let names = if ctx.flip(0.5) {
        ["Cathode", "Anode"]
    } else {
        ["K", "A"]
    };
    let vs = variants(ctx, vec![package.clone()], plain_pins(&names));
    // Voltage, impedance, reverse current and its voltage.
    let all = [
        (2.4, 100.0, 50.0, 1.0),
        (2.7, 100.0, 20.0, 1.0),
        (3.0, 95.0, 10.0, 1.0),
        (3.3, 95.0, 5.0, 1.0),
        (3.6, 90.0, 5.0, 1.0),
        (3.9, 90.0, 3.0, 1.0),
        (4.3, 90.0, 3.0, 1.0),
        (4.7, 80.0, 3.0, 2.0),
        (5.1, 60.0, 2.0, 2.0),
        (5.6, 40.0, 1.0, 2.0),
        (6.2, 10.0, 3.0, 4.0),
        (6.8, 15.0, 2.0, 4.0),
        (7.5, 15.0, 1.0, 5.0),
        (8.2, 15.0, 0.7, 5.0),
        (9.1, 15.0, 0.5, 6.0),
        (10.0, 20.0, 0.2, 7.0),
        (11.0, 20.0, 0.1, 8.0),
        (12.0, 25.0, 0.1, 8.0),
        (13.0, 30.0, 0.1, 8.0),
        (15.0, 30.0, 0.1, 10.5),
        (16.0, 40.0, 0.1, 11.2),
        (18.0, 45.0, 0.1, 12.6),
        (20.0, 55.0, 0.1, 14.0),
        (22.0, 55.0, 0.1, 15.4),
        (24.0, 70.0, 0.1, 16.8),
        (27.0, 80.0, 0.1, 18.9),
        (30.0, 80.0, 0.1, 21.0),
        (33.0, 80.0, 0.1, 23.1),
        (36.0, 90.0, 0.1, 25.2),
        (39.0, 130.0, 0.1, 27.3),
    ];
    let count = data::many(ctx, (5, 10), all.len());
    let from = ctx.rng.below(all.len() - count + 1);
    let of = &all[from..from + count];
    let target = ctx.rng.below(count);
    let ma = 5.0;
    let mut r = Rows::default();
    r.add(
        Tab::Abs,
        "power_dissipation",
        ABS,
        words::DISSIPATION,
        "P_{tot}",
        [N, N, Some(*ctx.rng.pick(&[200.0, 300.0, 500.0]))],
        "mW",
    );
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    let v = of[target];
    r.add(
        Tab::Char,
        "zener_voltage",
        GUA,
        ZENER,
        "V_{Z}",
        [Some(round(v.0 * 0.95, 2)), Some(v.0), Some(round(v.0 * 1.05, 2))],
        "V",
    )
    .conditions
    .push(at("I_{Z}", ma, "mA"));
    r.add(
        Tab::Char,
        "forward_voltage",
        GUA,
        words::FORWARD_VOLTAGE,
        "V_{F}",
        [N, N, Some(0.9)],
        "V",
    )
    .conditions
    .push(at("I_{F}", 10.0, "mA"));
    let series = format!("{}Z{}", &ctx.maker.prefix[..2], ctx.rng.range(12, 98));
    let dash = *ctx.rng.pick(&["-", "C", "B"]);
    let code = |v: f64| {
        if v < 10.0 {
            format!("{v:.1}").replace('.', "V")
        } else {
            format!("{v:.0}")
        }
    };
    let number = |v: f64| format!("{series}{dash}{}", code(v));
    let rows = of
        .iter()
        .enumerate()
        .map(|(i, z)| {
            let hit = i == target;
            let cell = |r: &mut Rows, x: f64, q, b, a: Amount| {
                let s = ctx.h.num(x);
                if hit { f(rated(r, q, b, &a), s) } else { c(s) }
            };
            vec![
                if hit {
                    f("order:0:number", number(z.0))
                } else {
                    c(number(z.0))
                },
                cell(&mut r, z.0, "zener_voltage", "nominal", Amount::nom(z.0, "V")),
                cell(&mut r, z.1, "zener_impedance", GUA, Amount::max(z.1, "Ω")),
                cell(&mut r, z.2, "reverse_current", GUA, Amount::max(z.2, "µA")),
                c(ctx.h.num(z.3)),
            ]
        })
        .collect();
    let head = vec![
        ctx.c(&words::ORDER_CODE),
        c(format!("{} (V)", ctx.t(&ZENER))),
        c(format!("{} max. (Ω)", ctx.t(&ZENER_Z))),
        c(format!("{} max. (µA)", ctx.t(&words::REVERSE_CURRENT))),
        c(ctx.h.sym("V_{R} (V)")),
    ];
    let mut t = with(
        table(vec!["1.4fr", "1fr", "1fr", "1fr", "0.7fr"], "lcccc", head, rows),
        "mark",
        "page:order",
    );
    let cols = vec![
        col("zener_voltage", Some("nominal"), "V", Form::Number),
        col("zener_impedance", Some(GUA), "Ω", Form::Number),
        col("reverse_current", Some(GUA), "µA", Form::Number),
        col("reverse_voltage", None, "V", Form::Number),
    ];
    let more = More {
        tables: vec![measured(ctx, &mut t, 0, "order_code", cols)],
        ..More::default()
    };
    let mut groups = pin_groups(ctx, &vs, true, false);
    groups.truncate(1);
    groups.push(Group::new(Slot::Sizes, ctx.c(&words::CHARACTERISTICS), vec![t]));
    own(Own {
        class: "zener",
        title: w("Zener Diode", "稳压二极管", "ツェナーダイオード", "Zenerdiode"),
        package,
        pins: vs[0].pins.clone(),
        number: number(v.0),
        rows: r,
        more,
        groups,
    })
}

pub fn bridge(ctx: &mut Ctx) -> Made {
    let v = *ctx.rng.pick(&[200.0, 400.0, 600.0, 800.0, 1000.0]);
    let i = *ctx.rng.pick(&[1.0, 1.5, 2.0, 4.0]);
    let mut r = Rows::default();
    for (q, t, s, x, unit) in [
        ("reverse_voltage", words::REVERSE, "V_{RRM}", v, "V"),
        ("forward_current", words::FORWARD, "I_{F(AV)}", i, "A"),
        ("surge_current", words::SURGE, "I_{FSM}", i * 30.0, "A"),
    ] {
        r.add(Tab::Abs, q, ABS, t, s, [N, N, Some(x)], unit);
    }
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    r.add(
        Tab::Char,
        "forward_voltage",
        GUA,
        words::FORWARD_VOLTAGE,
        "V_{F}",
        [N, N, Some(1.1)],
        "V",
    )
    .conditions
    .push(at("I_{F}", i, "A"));
    r.add(
        Tab::Char,
        "reverse_current",
        GUA,
        words::REVERSE_CURRENT,
        "I_{R}",
        [N, N, Some(5.0)],
        "µA",
    )
    .conditions
    .push(at("V_{R}", v, "V"));
    let names = *ctx.rng.pick(&[["+", "−", "~", "~"], ["+", "−", "AC", "AC"]]);
    mounted_with(
        ctx,
        Mounted {
            class: "diode",
            title: w(
                "Bridge Rectifier",
                "整流桥",
                "ブリッジ整流器",
                "Brückengleichrichter",
            ),
            drawing: "body",
            body: (8.3, 6.5, 3.3),
            tail: 3.8,
            feet: around_body(4, true),
            names: owned(&names),
            round: false,
            rows: r,
            lines: vec![],
            code: (format!("{:02.0}", v / 100.0), words::REVERSE, format!("{v:.0} V")),
        },
        With::default(),
    )
}

pub fn oscillator(ctx: &mut Ctx) -> Made {
    let (size, l, b, h) = *ctx.rng.pick(&[
        ("2016", 2.0, 1.6, 0.7),
        ("2520", 2.5, 2.0, 0.8),
        ("3225", 3.2, 2.5, 1.0),
        ("5032", 5.0, 3.2, 1.2),
        ("7050", 7.0, 5.0, 1.4),
    ]);
    let mut d = vec![
        around(&mut ctx.rng, "L", "body_length", l, 0.1),
        around(&mut ctx.rng, "W", "body_width", b, 0.1),
        around(&mut ctx.rng, "H", "height", h, 0.05),
        around(&mut ctx.rng, "a", "lead_width", l * 0.33, 0.05),
        around(&mut ctx.rng, "b", "lead_length", b * 0.34, 0.05),
    ];
    lettered(ctx, &mut d);
    let p = free(size, 4, (l, b), d);
    let letters = ctx.flip(0.5);
    let g = outline(ctx, "crystal", &p, json!({"n": 4}), letters);
    let names = *ctx.rng.pick(&[
        ["OE", "GND", "OUT", "V_{DD}"],
        ["ST", "GND", "OUT", "V_{CC}"],
        ["NC", "GND", "OUT", "V_{DD}"],
    ]);
    let pins: Vec<Pin> = plain_pins(&names)
        .into_iter()
        .enumerate()
        .map(|(i, signal)| Pin {
            number: (i + 1).to_string(),
            signal,
        })
        .collect();
    let list = Part {
        number: String::new(),
        title: String::new(),
        variants: vec![Variant {
            package: p.clone(),
            pins: pins.clone(),
        }],
        ratings: vec![],
        orders: vec![],
        class: "oscillator",
    };
    let form = *ctx.rng.pick(&[Pins::Flat, Pins::Prose]);
    let items = super::super::tables::pins(ctx, &list, &[0], form, None, false);
    let connect = Group::new(Slot::Pins, ctx.c(&words::PINOUT), items);
    let mhz = *ctx
        .rng
        .pick(&[8.0, 12.0, 16.0, 24.0, 25.0, 27.0, 40.0, 50.0, 100.0]);
    let ppm = *ctx.rng.pick(&[10.0, 25.0, 50.0, 100.0]);
    let volts = *ctx.rng.pick(&[1.8, 2.5, 3.3]);
    let mut r = Rows::default();
    r.add(
        Tab::Abs,
        "supply_voltage",
        ABS,
        words::SUPPLY,
        "V_{DD}",
        [Some(-0.5), N, Some(4.6)],
        "V",
    );
    storage(ctx, &mut r, Tab::Abs);
    r.add(
        Tab::Rec,
        "supply_voltage",
        REC,
        words::SUPPLY,
        "V_{DD}",
        [Some(round(volts * 0.9, 2)), N, Some(round(volts * 1.1, 2))],
        "V",
    );
    ambient(ctx, &mut r, Tab::Rec);
    r.add(
        Tab::Char,
        "frequency",
        "nominal",
        words::FREQUENCY,
        "f_{0}",
        [N, Some(mhz), N],
        "MHz",
    );
    r.add(
        Tab::Char,
        "frequency_stability",
        GUA,
        STABILITY,
        "Δf/f",
        [Some(-ppm), N, Some(ppm)],
        "ppm",
    );
    r.add(
        Tab::Char,
        "supply_current",
        GUA,
        words::QUIESCENT,
        "I_{DD}",
        [N, N, Some(*ctx.rng.pick(&[3.5, 6.0, 10.0, 25.0]))],
        "mA",
    );
    let series = format!("{}O", &ctx.maker.prefix[..2]);
    let f0 = format!("{:.0}", mhz * 100.0);
    let (tape, tapes, _) = packed(ctx, ["T", "R", "B"]);
    let number = format!("{series}{size}-{f0}{tape}");
    let t = w(
        "Clock Oscillator",
        "有源晶体振荡器",
        "水晶発振器",
        "Quarzoszillator",
    );
    let segments = vec![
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
        segment(&tape, words::PACKING, tapes),
    ];
    let (k, codes) = key(ctx, &number, segments);
    own(Own {
        class: "oscillator",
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

pub fn digit(ctx: &mut Ctx) -> Made {
    let (code, colour, nm, vf) = *ctx.rng.pick(&[
        ("R", "Red", 632.0, 2.0),
        ("G", "Green", 525.0, 3.1),
        ("Y", "Yellow", 590.0, 2.1),
        ("B", "Blue", 470.0, 3.2),
    ]);
    let com = *ctx.rng.pick(&["Common cathode", "Common anode", "COM"]);
    let mut r = Rows::default();
    for (q, t, s, x, unit) in [
        ("forward_current", words::FORWARD, "I_{F}", 25.0, "mA"),
        ("reverse_voltage", words::REVERSE_LED, "V_{R}", 5.0, "V"),
        ("power_dissipation", words::DISSIPATION, "P_{D}", 65.0, "mW"),
    ] {
        r.add(Tab::Abs, q, ABS, t, s, [N, N, Some(x)], unit);
    }
    storage(ctx, &mut r, Tab::Abs);
    ambient(ctx, &mut r, Tab::Abs);
    let test = at("I_{F}", *ctx.rng.pick(&[10.0, 20.0]), "mA");
    r.add(
        Tab::Char,
        "forward_voltage",
        GUA,
        words::FORWARD_VOLTAGE,
        "V_{F}",
        [N, Some(vf), Some(round(vf + 0.5, 1))],
        "V",
    )
    .conditions
    .push(test.clone());
    let cd = ctx.rng.range(2, 30) as f64;
    r.add(
        Tab::Char,
        "luminous_intensity",
        GUA,
        words::LUMINOUS,
        "I_{V}",
        [Some(cd), Some(cd * 2.0), N],
        "mcd",
    )
    .conditions
    .push(test.clone());
    r.add(
        Tab::Char,
        "wavelength",
        "typical",
        words::WAVELENGTH,
        "λ_{D}",
        [N, Some(nm), N],
        "nm",
    )
    .conditions
    .push(test);
    let body = *ctx
        .rng
        .pick(&[(12.6, 19.0, 8.0), (9.8, 13.0, 6.8), (7.5, 14.0, 5.5)]);
    mounted_with(
        ctx,
        Mounted {
            class: "led",
            title: w(
                "Seven-Segment Display",
                "七段数码管",
                "7セグメントLED表示器",
                "Sieben-Segment-Anzeige",
            ),
            drawing: "body",
            body,
            tail: 4.0,
            feet: around_body(10, true),
            names: owned(&["E", "D", com, "C", "DP", "B", "A", com, "F", "G"]),
            round: false,
            rows: r,
            lines: vec![],
            code: (code.into(), COLOUR, colour.into()),
        },
        With {
            face: "digit",
            ..With::default()
        },
    )
}

pub fn detector(ctx: &mut Ctx) -> Made {
    let transistor = ctx.flip(0.6);
    let nm = *ctx.rng.pick(&[860.0, 880.0, 940.0]);
    let mut r = Rows::default();
    if transistor {
        r.add(
            Tab::Abs,
            "collector_emitter_voltage",
            ABS,
            words::COLLECTOR_EMITTER,
            "V_{CEO}",
            [N, N, Some(*ctx.rng.pick(&[30.0, 35.0, 70.0]))],
            "V",
        );
    } else {
        r.add(
            Tab::Abs,
            "reverse_voltage",
            ABS,
            words::REVERSE_LED,
            "V_{R}",
            [N, N, Some(*ctx.rng.pick(&[32.0, 50.0, 60.0]))],
            "V",
        );
    }
    r.add(
        Tab::Abs,
        "power_dissipation",
        ABS,
        words::DISSIPATION,
        "P_{tot}",
        [N, N, Some(*ctx.rng.pick(&[75.0, 100.0, 150.0]))],
        "mW",
    );
    storage(ctx, &mut r, Tab::Abs);
    ambient(ctx, &mut r, Tab::Abs);
    r.add(
        Tab::Char,
        "dark_current",
        GUA,
        DARK,
        if transistor { "I_{CEO}" } else { "I_{D}" },
        [N, Some(2.0), Some(*ctx.rng.pick(&[10.0, 30.0, 100.0]))],
        "nA",
    )
    .conditions
    .push(at(if transistor { "V_{CE}" } else { "V_{R}" }, 10.0, "V"));
    r.add(
        Tab::Char,
        "",
        GUA,
        LIGHT_CURRENT,
        "I_{L}",
        [Some(if transistor { 0.5 } else { 0.03 }), N, N],
        "mA",
    );
    r.add(
        Tab::Char,
        "wavelength",
        "typical",
        PEAK,
        "λ_{P}",
        [N, Some(nm), N],
        "nm",
    );
    let size = *ctx.rng.pick(&[3.0, 5.0]);
    mounted_with(
        ctx,
        Mounted {
            class: "photodetector",
            title: if transistor {
                w(
                    "Phototransistor",
                    "光电三极管",
                    "フォトトランジスタ",
                    "Fototransistor",
                )
            } else {
                w("Photodiode", "光电二极管", "フォトダイオード", "Fotodiode")
            },
            drawing: "body",
            body: (size + 0.8, size + 0.8, round(size * 1.7, 1)),
            tail: 25.4,
            feet: around_body(2, false),
            names: owned(if transistor {
                &["Emitter", "Collector"]
            } else {
                &["Anode", "Cathode"]
            }),
            round: true,
            rows: r,
            lines: vec![],
            code: (format!("{nm:.0}"), PEAK, format!("{nm:.0} nm")),
        },
        With::default(),
    )
}

fn contact_rows(ctx: &mut Ctx, volts: f64, amps: f64) -> Rows {
    let mut r = Rows::default();
    nominal(
        &mut r,
        "contact_voltage",
        words::RATED_VOLTAGE,
        "U_{N}",
        volts,
        "V",
    );
    nominal(
        &mut r,
        "contact_current",
        words::RATED_CURRENT,
        "I_{N}",
        amps,
        "mA",
    );
    r.add(
        Tab::Spec,
        "contact_resistance",
        GUA,
        words::CONTACT_RESISTANCE,
        "R_{C}",
        [N, N, Some(50.0)],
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
    r.add(
        Tab::Spec,
        "insulation_voltage",
        GUA,
        words::WITHSTAND,
        "U_{T}",
        [Some(300.0), N, N],
        "V",
    );
    ambient(ctx, &mut r, Tab::Spec);
    r
}

pub fn dip(ctx: &mut Ctx) -> Made {
    let n = *ctx.rng.pick(&[2_usize, 3, 4, 6, 8]);
    let r = contact_rows(ctx, 24.0, 25.0);
    let lines = vec![
        line(POSITIONS, "positions", n.to_string()),
        line(
            FORCE,
            "operating_force",
            pick(ctx, &["max. 8 N", "max. 5 N", "max. 10 N"]),
        ),
        line(
            CONTACT,
            "contact_material",
            pick(ctx, &["Phosphor bronze", "Copper alloy"]),
        ),
    ];
    let wiring = json!({"kind": "wiring-dip", "n": n, "region": "contact", "mark": "page:pin:0", "cap": ctx.t(&words::CIRCUIT)});
    let pair = |i: usize| vec![(i + 1).to_string(), (2 * n - i).to_string()];
    let id = data::DRAWN.to_owned();
    let joined = Contacts {
        always: None,
        positions: vec![
            ("OFF".into(), Some(false), Some(vec![])),
            ("ON".into(), Some(false), Some((0..n).map(pair).collect())),
        ],
        id,
    };
    mounted_with(
        ctx,
        Mounted {
            class: "switch",
            title: w("DIP Switch", "拨码开关", "ディップスイッチ", "DIP-Schalter"),
            drawing: "body",
            body: (round(n as f64 * 2.54 + 1.6, 2), 9.8, 5.5),
            tail: 3.3,
            feet: around_body(2 * n, true),
            names: vec![],
            round: false,
            rows: r,
            lines,
            code: (format!("{n:02}"), POSITIONS, n.to_string()),
        },
        With {
            face: "dip",
            circuit: Some((wiring, joined)),
        },
    )
}

pub fn encoder(ctx: &mut Ctx) -> Made {
    let r = contact_rows(ctx, 5.0, 10.0);
    let body = *ctx
        .rng
        .pick(&[(12.0, 11.7, 6.5), (9.8, 9.8, 5.2), (16.0, 14.0, 7.5)]);
    let (pulses, detents) = *ctx
        .rng
        .pick(&[("12", "24"), ("15", "30"), ("20", "20"), ("24", "24")]);
    let lines = vec![
        line(PULSES, "pulses_per_turn", pulses),
        line(DETENTS, "detents", detents),
        line(
            TORQUE,
            "operating_torque",
            pick(ctx, &["12 mN·m", "15 mN·m", "20 mN·m"]),
        ),
        line(
            ROTATIONS,
            "mechanical_life",
            pick(ctx, &["15000", "30000", "100000"]),
        ),
        line(MASS, "mass", pick(ctx, &["4.5 g", "6.8 g"])),
    ];
    mounted_with(
        ctx,
        Mounted {
            class: "switch",
            title: w(
                "Incremental Rotary Encoder",
                "增量式旋转编码器",
                "インクリメンタルロータリエンコーダ",
                "Inkrementaler Drehgeber",
            ),
            drawing: "body",
            body,
            tail: 3.5,
            feet: around_body(3, false),
            names: owned(&["A", "C", "B"]),
            round: true,
            rows: r,
            lines,
            code: (pulses.into(), PULSES, pulses.into()),
        },
        With::default(),
    )
}

pub fn speaker(ctx: &mut Ctx) -> Made {
    let ohms = *ctx.rng.pick(&[4.0, 8.0, 16.0, 32.0]);
    let hz = *ctx.rng.pick(&[450.0, 600.0, 800.0]);
    let mut r = Rows::default();
    nominal(
        &mut r,
        "impedance",
        w("Impedance", "阻抗", "インピーダンス", "Impedanz"),
        "Z",
        ohms,
        "Ω",
    );
    nominal(
        &mut r,
        "operating_frequency",
        w("Resonant frequency", "谐振频率", "共振周波数", "Resonanzfrequenz"),
        "f_{0}",
        hz,
        "Hz",
    );
    r.add(
        Tab::Spec,
        "sound_pressure_level",
        GUA,
        w("Sound pressure level", "声压级", "音圧レベル", "Schalldruckpegel"),
        "SPL",
        [Some(*ctx.rng.pick(&[82.0, 87.0, 91.0])), N, N],
        "dB",
    );
    ambient(ctx, &mut r, Tab::Spec);
    storage(ctx, &mut r, Tab::Spec);
    let lines = vec![
        line(CONE, "material", pick(ctx, &["Mylar", "PET", "Paper"])),
        line(MASS, "mass", pick(ctx, &["3.6 g", "5.2 g", "11 g"])),
    ];
    let d = *ctx.rng.pick(&[15.0, 20.0, 28.0]);
    mounted_with(
        ctx,
        Mounted {
            class: "sounder",
            title: w(
                "Miniature Loudspeaker",
                "微型扬声器",
                "小型スピーカ",
                "Kleinlautsprecher",
            ),
            drawing: "body",
            body: (d, d, round(d * 0.24, 1)),
            tail: 3.0,
            feet: around_body(2, false),
            names: owned(&["+", "−"]),
            round: true,
            rows: r,
            lines,
            code: (
                format!("{ohms:02.0}"),
                w("Impedance", "阻抗", "インピーダンス", "Impedanz"),
                format!("{ohms:.0} Ω"),
            ),
        },
        With::default(),
    )
}
