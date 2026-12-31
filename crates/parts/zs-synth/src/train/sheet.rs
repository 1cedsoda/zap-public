//! A whole sheet: the part's own sections, what else real sheets are full of, and the order the house gives them.

use super::parts::{self, Group, Made};
use super::prose;
use super::style::{Caption, STYLES, Slot};
use super::tables::{self, Ctx, Limits, Mount, Tab, cap, table};
use super::words::{self, Lang, T};
use crate::doc::{At, Doc, Look, MakerOut, c, f, land_figure, outline, symbol_id, with};
use crate::layouts::Case;
use crate::package::Shape;
use crate::part::Low;
use crate::rng::Rng;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What the plan drew for a sheet, each from a stream of its own.
#[derive(Clone, Debug)]
pub struct Wish {
    pub style: usize,
    pub class: &'static str,
    pub lang: Lang,
    /// Pages the sheet should have; it comes near, no more.
    pub pages: usize,
}

const fn t(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}

const KIND: T = t(
    "Data sheet|Product data sheet|Product specification|Datasheet",
    "产品规格书",
    "データシート",
    "Datenblatt",
);
const TABLE: T = t("Table", "表", "表", "Tabelle");
const FIGURE: T = t("Figure", "图", "図", "Bild");
const TEST: T = t("Test", "试验项目", "試験項目", "Prüfung");
const RESULT: T = t("Requirement", "要求", "規格", "Anforderung");
const FIELD: T = t("Field", "位域", "ビット名", "Feld");
const STOCK: T = t("Preferred type", "推荐型号", "推奨品", "Vorzugstyp");
const DRAFT: T = t(
    "PRELIMINARY|DRAFT|CONFIDENTIAL|SAMPLE",
    "初稿",
    "暫定版",
    "VORLÄUFIG",
);
const TESTS: [T; 7] = [
    t(
        "Temperature cycling",
        "温度循环",
        "温度サイクル",
        "Temperaturwechsel",
    ),
    t("Humidity storage", "湿热试验", "耐湿性", "Feuchtelagerung"),
    t("Solderability", "可焊性", "はんだ付け性", "Lötbarkeit"),
    t(
        "Resistance to soldering heat",
        "耐焊接热",
        "はんだ耐熱性",
        "Lötwärmebeständigkeit",
    ),
    t("Vibration", "振动", "振動", "Schwingen"),
    t("Load life", "负荷寿命", "負荷寿命", "Dauerbelastung"),
    t("Terminal strength", "端子强度", "端子強度", "Anschlussfestigkeit"),
];

fn paragraph(ctx: &mut Ctx, n: usize) -> Value {
    let v: Vec<String> = prose::some(&mut ctx.rng, ctx.circuit, ctx.mount, n)
        .iter()
        .map(|t| prose(ctx, t))
        .collect();
    json!({"kind": "p", "c": c(v.join(if ctx.lang.han() && ctx.lang != Lang::Bi { "" } else { " " }))})
}

/// A sentence stands in both languages one after the other.
fn prose(ctx: &Ctx, t: &T) -> String {
    if ctx.lang == Lang::Bi {
        format!("{} {}", t.zh, t.en)
    } else {
        t.one(ctx.lang, 0).into()
    }
}

fn h2(title: String) -> Value {
    json!({"kind": "h2", "t": c(title)})
}

// --- What stands in a sheet beside its facts ------------------------------------------------------------------------

/// What a curve of such a part shows: the axis along and the axis up.
fn axes(class: &str) -> &'static [(&'static str, &'static str)] {
    match class {
        c if parts::circuitry(c) => &[
            ("T_{A} (°C)", "I_{Q} (µA)"),
            ("I_{O} (mA)", "η (%)"),
            ("V_{IN} (V)", "I_{Q} (µA)"),
            ("f (kHz)", "ΔV (mV)"),
            ("t (µs)", "ΔV (mV)"),
            ("I_{O} (mA)", "ΔV (mV)"),
            ("T_{A} (°C)", "P/P_{0} (%)"),
        ],
        "capacitor_ceramic" | "capacitor_electrolytic_polymer_tantalum" | "capacitor_film_supercap" => &[
            ("T (°C)", "ΔC/C (%)"),
            ("f (kHz)", "|Z| (Ω)"),
            ("U (V)", "ΔC/C (%)"),
            ("f (kHz)", "ESR (mΩ)"),
            ("I (A)", "ΔT (K)"),
        ],
        "inductor_ferrite" | "transformer_choke" | "filter_rf_passive_antenna" => &[
            ("f (MHz)", "|Z| (Ω)"),
            ("I (A)", "L (µH)"),
            ("I (A)", "ΔT (K)"),
            ("f (MHz)", "a (dB)"),
        ],
        "resistor_chip" | "resistor_power_shunt_tht" | "resistor_network" | "potentiometer_trimmer" => &[
            ("T_{A} (°C)", "P/P_{0} (%)"),
            ("T (°C)", "ΔR/R (%)"),
            ("t (h)", "ΔR/R (%)"),
            ("P (W)", "ΔT (K)"),
        ],
        "thermistor_varistor" | "fuse_ptc" | "tvs_esd_gdt" => &[
            ("T (°C)", "R (Ω)"),
            ("I (A)", "t (s)"),
            ("t (µs)", "I/I_{P} (%)"),
            ("T_{A} (°C)", "P/P_{0} (%)"),
        ],
        "led_display" | "optocoupler_photo" => &[
            ("U_{F} (V)", "I_{F} (mA)"),
            ("I_{F} (mA)", "I_{rel} (%)"),
            ("T_{A} (°C)", "I_{F} (mA)"),
            ("λ (nm)", "I_{rel} (%)"),
        ],
        "diode_rectifier_zener"
        | "bipolar"
        | "mosfet_jfet"
        | "igbt_thyristor_wide_bandgap"
        | "power_module" => &[
            ("T_{C} (°C)", "P/P_{0} (%)"),
            ("U (V)", "I (A)"),
            ("U (V)", "C (pF)"),
            ("t (ms)", "Z_{th} (K/W)"),
            ("I (A)", "E (mJ)"),
        ],
        "crystal_resonator_oscillator" => &[("T (°C)", "Δf/f (ppm)"), ("C_{L} (pF)", "Δf/f (ppm)")],
        "buzzer_speaker_microphone_motor" => &[("f (kHz)", "L_{p} (dB)"), ("U (V)", "I (mA)")],
        "sensor" => &[("T_{A} (°C)", "I_{DD} (µA)"), ("t (h)", "Δ (%)")],
        // Relays, switches, connectors and holders.
        _ => &[
            ("I (A)", "ΔT (K)"),
            ("T_{A} (°C)", "I (A)"),
            ("n (10^{3})", "R (mΩ)"),
        ],
    }
}

fn graphs(ctx: &mut Ctx, class: &str, n: usize, across: usize) -> Value {
    let mut of = axes(class).to_vec();
    ctx.rng.shuffle(&mut of);
    let list: Vec<Value> = (0..n)
        .map(|i| {
            let mut g = crate::doc::graph(&mut ctx.rng, &ctx.h);
            // Its own axes; the labels of the shared drawing are English words.
            let (x, y) = of[i % of.len()];
            if ["P/P", "ΔC/C", "L (", "C (", "|Z|"]
                .iter()
                .any(|s| y.starts_with(s))
                || y.starts_with('I') && x.starts_with("T_")
            {
                for v in g["curves"].as_array_mut().into_iter().flatten() {
                    v.as_array_mut().expect("a curve is a list").reverse();
                }
            }
            g["xl"] = ctx.h.sym(x).into();
            g["yl"] = ctx.h.sym(y).into();
            g["log"] = ctx.rng.chance(0.25).into();
            g
        })
        .collect();
    json!({"kind": "graphs", "list": list, "across": across})
}

fn circuit(ctx: &mut Ctx, part: &str) -> Vec<Value> {
    let n = ctx.rng.range(2, 4);
    let fig = json!({"kind": "circuit", "name": part, "left": n, "right": ctx.rng.range(2, 4), "coil": ctx.rng.chance(0.5), "cap": ctx.t(&words::CIRCUIT)});
    let mut v = vec![paragraph(ctx, 2), fig];
    if ctx.flip(0.6) {
        let rows = (0..ctx.rng.range(3, 7))
            .map(|i| {
                let (r, x) = *ctx.rng.pick(&[
                    ("C", "100 nF, 50 V"),
                    ("C", "10 µF, 25 V"),
                    ("R", "10 kΩ, 1 %"),
                    ("R", "4.7 kΩ"),
                    ("L", "2.2 µH"),
                    ("D", "40 V, 1 A"),
                ]);
                vec![
                    c(format!("{r}{}", i + 1)),
                    c(x),
                    c(["0402", "0603", "0805", "1206"][ctx.rng.below(4)]),
                ]
            })
            .collect();
        v.push(table(
            vec!["60pt", "1fr", "80pt"],
            "lll",
            vec![c("Ref."), ctx.c(&words::VALUE), ctx.c(&words::SIZE)],
            rows,
        ));
    }
    v
}

fn register(ctx: &mut Ctx, address: i64) -> Vec<Value> {
    let name = format!(
        "{}{}",
        ctx.rng
            .pick(&["CTRL", "STAT", "CFG", "IRQ_EN", "TIMER", "GAIN", "MODE", "LIMIT"]),
        ctx.rng.range(0, 7)
    );
    let bits: Vec<String> = (0..8)
        .rev()
        .map(|i| {
            if ctx.rng.chance(0.25) {
                "–".to_owned()
            } else {
                format!("{}{i}", ctx.rng.pick(&["EN", "SEL", "DIV", "TH", "FLT", "PD"]))
            }
        })
        .collect();
    let fields: Vec<Vec<Value>> = bits
        .iter()
        .enumerate()
        .filter(|(_, b)| *b != "–")
        .map(|(i, b)| {
            let text = prose::some(&mut ctx.rng, true, Mount::Surface, 1)[0];
            vec![
                c((7 - i).to_string()),
                c(b),
                c(["R/W", "R"][ctx.rng.below(2)]),
                c(["0", "1"][ctx.rng.below(2)]),
                c(prose(ctx, text)),
            ]
        })
        .collect();
    vec![
        h2(format!("{name} (0x{address:02X})")),
        json!({"kind": "bits", "bits": bits}),
        table(
            vec!["auto", "auto", "auto", "auto", "1fr"],
            "cccll",
            vec![
                c("Bit"),
                ctx.c(&FIELD),
                ctx.c(&words::TYPE),
                c("Reset"),
                ctx.c(&words::FUNCTION),
            ],
            fields,
        ),
    ]
}

fn timing(ctx: &mut Ctx) -> Vec<Value> {
    let rows = ["t_{su}", "t_{h}", "t_{r}", "t_{f}", "t_{pd}", "t_{w}"]
        .iter()
        .map(|s| {
            let a = ctx.rng.range(3, 60);
            vec![
                c(ctx.h.sym(s)),
                c(a.to_string()),
                c((a * 2).to_string()),
                c((a * 3).to_string()),
                c("ns"),
            ]
        })
        .collect();
    let head = [words::SYMBOL, words::MIN, words::TYP, words::MAX, words::UNIT]
        .iter()
        .map(|t| ctx.c(t))
        .collect();
    let shift = ctx.rng.range(4, 20);
    vec![
        json!({"kind": "timing", "names": ["CLK", "DATA", "OUT"], "shift": shift, "cap": ctx.t(&words::TIMING)}),
        table(vec!["1fr"; 5], "ccccc", head, rows),
    ]
}

/// The first ratings of a part with their printed value; a temperature tells no sister from another.
fn sister_columns(ctx: &Ctx, made: &Made) -> Vec<(String, f64)> {
    let mut seen = Vec::new();
    made.rows
        .list
        .iter()
        .zip(&made.rows.terms)
        .zip(&made.rows.tabs)
        .filter(|((r, _), tab)| **tab != Tab::Cell && !r.unit.contains('°') && r.unit != "%")
        .filter_map(|((r, t), _)| {
            let v = r.max.or(r.typ).or(r.min)?;
            (v > 0.0).then(|| {
                let unit = if r.unit.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", r.unit)
                };
                (format!("{}{unit}", ctx.t(t)), v)
            })
        })
        .filter(|(name, _)| {
            // Two rows of one parameter differ in a condition that the head has no room for.
            let new = !seen.contains(name);
            seen.push(name.clone());
            new
        })
        .take(4)
        .collect()
}
/// Sisters of the part with other values in its own first columns. They are other products, so no label takes them.
fn family(ctx: &mut Ctx, made: &Made, n: usize) -> Vec<Value> {
    let columns = sister_columns(ctx, made);
    let rows = (0..n)
        .map(|_| {
            let mut row = vec![c(format!("{}{}", ctx.maker.prefix, ctx.rng.range(1001, 9899)))];
            for (_, v) in &columns {
                let k = *ctx.rng.pick(&[0.5, 0.8, 1.0, 1.0, 1.2, 1.5, 2.0]);
                row.push(c(ctx
                    .h
                    .num(crate::package::round(v * k, if *v < 10.0 { 2 } else { 0 }))));
            }
            row.push(c(["●", "–"][ctx.rng.below(2)]));
            row
        })
        .collect();
    let mut widths = vec!["1.4fr"];
    widths.extend(vec!["1fr"; columns.len()]);
    widths.push("0.8fr");
    let align = format!("l{}", "c".repeat(columns.len() + 1));
    let mut head = vec![ctx.c(&words::ORDER_CODE)];
    head.extend(columns.iter().map(|x| c(&x.0)));
    head.push(ctx.c(&STOCK));
    vec![table(widths, &align, head, rows)]
}

fn tape(ctx: &mut Ctx) -> Vec<Value> {
    let head = ["A_{0}", "B_{0}", "K_{0}", "P_{1}", "W", "Ø"]
        .iter()
        .map(|s| c(ctx.h.sym(s)))
        .collect();
    let (a, b) = (ctx.rng.between(1.2, 7.0), ctx.rng.between(2.0, 11.0));
    let (a, b) = (a.min(b), a.max(b));
    // The pocket has to fit between the holes and the edge, and before the next one.
    let wide = match b {
        b if b < 4.5 => "8.0",
        b if b < 8.3 => "12.0",
        _ => "16.0",
    };
    let row = vec![
        c(format!("{a:.2}")),
        c(format!("{b:.2}")),
        c(format!("{:.2}", ctx.rng.between(0.6, 2.8))),
        c(if a < 3.4 { "4.00" } else { "8.00" }),
        c(wide),
        c(["178", "330"][ctx.rng.below(2)]),
    ];
    vec![
        json!({"kind": "tape", "holes": ctx.rng.range(4, 6), "cap": ctx.t(&words::TAPE)}),
        table(vec!["1fr"; 6], "cccccc", head, vec![row]),
        json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)}),
    ]
}

fn marking(ctx: &mut Ctx) -> Vec<Value> {
    let code: String = (0..4)
        .map(|_| *ctx.rng.pick(&['A', 'C', 'E', 'K', 'M', '2', '4', '7', '9']))
        .collect();
    vec![
        json!({"kind": "marking", "code": code, "maker": ctx.maker.short, "cap": ctx.t(&words::MARKING)}),
        paragraph(ctx, 1),
    ]
}

fn soldering(ctx: &mut Ctx) -> Vec<Value> {
    let peak = *ctx.rng.pick(&[245, 250, 260]);
    let rows = [
        ("150–200 °C", "60–120 s"),
        ("> 217 °C", "60–90 s"),
        ("±5 °C", "20–40 s"),
    ]
    .iter()
    .map(|(a, b)| vec![c(*a), c(*b)])
    .collect();
    vec![
        json!({"kind": "reflow", "peak": peak, "cap": ctx.t(&words::SOLDERING)}),
        table(vec!["1fr", "1fr"], "cc", vec![c("T"), c("t")], rows),
        paragraph(ctx, 2),
    ]
}

fn reliability(ctx: &mut Ctx) -> Vec<Value> {
    let conditions = [
        "−40 °C / +125 °C, 500 ×",
        "40 °C, 95 % RH, 500 h",
        "245 °C, 3 s",
        "260 °C, 10 s",
        "10–55 Hz, 1.5 mm, 6 h",
        "70 °C, 1000 h",
        "5 N, 10 s",
    ];
    // The tests of the solder joint say nothing about a part without terminals.
    let tests: &[usize] = if ctx.mount == Mount::Bare {
        &[0, 1, 4]
    } else {
        &[0, 1, 2, 3, 4, 5, 6]
    };
    let rows = tests
        .iter()
        .copied()
        .map(|i| {
            vec![
                ctx.c(&TESTS[i]),
                c(conditions[i]),
                c(["Δ ≤ 1 %", "≥ 95 %", "Δ ≤ 2 %", "0 / 77"][ctx.rng.below(4)]),
            ]
        })
        .collect();
    vec![table(
        vec!["1.3fr", "1.4fr", "1fr"],
        "llc",
        vec![ctx.c(&TEST), ctx.c(&words::CONDITIONS), ctx.c(&RESULT)],
        rows,
    )]
}

fn revisions(ctx: &mut Ctx, last: &str) -> Vec<Value> {
    let n = ctx.rng.range(2, 5) as usize;
    let year = 2025 - n as i64;
    let rows = (0..n)
        .map(|i| {
            let text = if i == 0 {
                &words::changes()[0]
            } else {
                ctx.rng.pick(&words::changes()[1..])
            };
            let no = if i + 1 == n {
                last.to_owned()
            } else {
                format!("0.{}", i + 1)
            };
            vec![
                c(no),
                c(format!(
                    "{}-{:02}-{:02}",
                    year + i as i64,
                    ctx.rng.range(1, 12),
                    ctx.rng.range(1, 28)
                )),
                ctx.c(text),
            ]
        })
        .collect();
    vec![table(
        vec!["auto", "auto", "1fr"],
        "ccl",
        vec![
            ctx.c(&words::REVISION),
            ctx.c(&words::DATE),
            ctx.c(&words::CHANGE),
        ],
        rows,
    )]
}

/// Sections that hold no fact, until about `pages` pages are full.
fn clutter(ctx: &mut Ctx, made: &Made, class: &str, pages: f64, last: &str) -> Vec<Group> {
    let circuitry = parts::circuitry(class);
    let digital = parts::digital(class);
    let soldered = ctx.mount != Mount::Bare;
    let surface = ctx.mount == Mount::Surface;
    let sisters = sister_columns(ctx, made).len() > 1;
    let mut out: Vec<Group> = Vec::new();
    let mut left = pages;
    let group = |ctx: &Ctx, slot, t: &T, items| Group::new(slot, ctx.c(t), items);
    let mut once: Vec<usize> = (0..11).collect();
    ctx.rng.shuffle(&mut once);
    let name = made.part.number.clone();
    for k in once {
        if left < 0.3 {
            break;
        }
        let (g, weight) = match k {
            0 | 10 if soldered && !out.iter().any(|g| g.slot == Slot::Curves) => {
                let (n, across) = if left < 0.8 {
                    (2, 2)
                } else {
                    *ctx.rng.pick(&[(4, 2), (6, 2), (6, 3), (3, 3)])
                };
                let mut g = group(ctx, Slot::Curves, &words::CURVES, vec![]);
                g.items.push(graphs(ctx, class, n, across));
                (g, n as f64 / 6.0)
            }
            1 if circuitry => (
                Group {
                    items: circuit(ctx, &name),
                    ..group(ctx, Slot::Circuit, &words::CIRCUIT, vec![])
                },
                0.6,
            ),
            2 if left > 1.0 => {
                let items = (0..3).map(|_| paragraph(ctx, 5)).collect();
                (group(ctx, Slot::Text, &words::INFORMATION, items), 0.5)
            }
            3 if digital => (
                Group {
                    items: timing(ctx),
                    ..group(ctx, Slot::Text, &words::TIMING, vec![])
                },
                0.5,
            ),
            4 if sisters => (
                Group {
                    items: family(ctx, made, 8),
                    ..group(ctx, Slot::Rest, &words::FAMILY, vec![])
                },
                0.4,
            ),
            5 if surface => (
                Group {
                    items: tape(ctx),
                    ..group(ctx, Slot::Packing, &words::TAPE, vec![])
                },
                0.5,
            ),
            6 if soldered => (
                Group {
                    items: marking(ctx),
                    ..group(ctx, Slot::Packing, &words::MARKING, vec![])
                },
                0.3,
            ),
            7 if surface => (
                Group {
                    items: soldering(ctx),
                    ..group(ctx, Slot::Packing, &words::SOLDERING, vec![])
                },
                0.5,
            ),
            8 => (
                Group {
                    items: reliability(ctx),
                    ..group(ctx, Slot::Rest, &words::RELIABILITY, vec![])
                },
                0.35,
            ),
            9 if circuitry => {
                let mut b = json!({"kind": "block", "cap": ctx.t(&words::BLOCK)});
                b["words"] = json!(["REF", "OSC", "LOGIC", "DRV", "PROT", "I/O"]);
                (group(ctx, Slot::Text, &words::BLOCK, vec![b]), 0.35)
            }
            _ => continue,
        };
        left -= weight;
        out.push(g);
    }
    // Long sheets are long by one kind of chapter: registers, application notes, or a catalogue of sisters and curves.
    let mut address = ctx.rng.range(0, 16);
    let mut registers = Vec::new();
    let mut chapters: BTreeMap<&str, usize> = BTreeMap::new();
    let mut topics: Vec<&T> = prose::TOPICS.iter().collect();
    // Nobody writes of heat, load or repair in the sheet of a screw.
    topics.retain(|t| soldered || !["Derating", "Repair", "Board design", "Thermal design"].contains(&t.en));
    ctx.rng.shuffle(&mut topics);
    while left > 0.6 {
        if digital && registers.len() < 120 && ctx.rng.chance(0.8) {
            registers.extend(register(ctx, address));
            address += 1;
            left -= 0.42;
        } else {
            let (t, items) = match ctx.rng.below(4) {
                0 if soldered => (
                    &words::CURVES,
                    vec![paragraph(ctx, 6), graphs(ctx, class, 4, 2), paragraph(ctx, 4)],
                ),
                1 if circuitry => (&words::CIRCUIT, circuit(ctx, &name)),
                2 if sisters => (
                    &words::FAMILY,
                    [vec![paragraph(ctx, 5)], family(ctx, made, 14)].concat(),
                ),
                _ => (
                    topics.pop().unwrap_or(&words::INFORMATION),
                    (0..5).map(|_| paragraph(ctx, 6)).collect(),
                ),
            };
            left -= 0.85;
            let nth = chapters.entry(t.en).or_default();
            *nth += 1;
            let mut g = group(ctx, Slot::Text, t, items);
            if *nth > 1 {
                g.title = c(format!("{} {nth}", ctx.t(t)));
            }
            out.push(g);
        }
    }
    if !registers.is_empty() {
        out.push(group(ctx, Slot::Text, &words::REGISTERS, registers));
    }
    if pages > 1.5 && ctx.flip(0.7) {
        let r = revisions(ctx, last);
        out.push(group(ctx, Slot::Rest, &words::REVISIONS, r));
    }
    if pages > 1.0 && ctx.flip(0.75) {
        let n = if pages > 4.0 { 6 } else { 3 };
        let items = words::notices(&mut ctx.rng, n)
            .iter()
            .map(|t| json!({"kind": "small", "c": c(prose(ctx, t))}))
            .collect();
        out.push(group(ctx, Slot::Rest, &words::LEGAL, items));
    }
    out
}

// --- The facts every class has -----------------------------------------------------------------------------------------

fn limit_groups(ctx: &mut Ctx, made: &Made) -> Vec<Group> {
    let mut out = Vec::new();
    let form = *ctx
        .rng
        .pick(&[Limits::One, Limits::One, Limits::MinMax, Limits::Leaders]);
    let symbols = ctx.flip(0.75);
    for (tab, t, slot) in [
        (Tab::Abs, words::ABS, Slot::Limits),
        (Tab::Rec, words::REC, Slot::Limits),
        (Tab::Spec, words::SPECIFICATIONS, Slot::Limits),
        (Tab::Char, words::CHARACTERISTICS, Slot::Data),
    ] {
        if !made.rows.has(tab) {
            continue;
        }
        let form = match (tab, form) {
            (Tab::Char, _) => Limits::MinTypMax,
            (Tab::Spec, Limits::MinMax) => Limits::MinTypMax,
            (Tab::Spec, f) => f,
            (Tab::Rec, _) if ctx.rng.chance(0.4) => Limits::MinMax,
            (_, f) => f,
        };
        let v = tables::limits(ctx, &made.rows, tab, form, symbols);
        let v = if form == Limits::Leaders {
            v
        } else {
            cap(v, ctx.t(&t))
        };
        out.push(Group::new(slot, ctx.c(&t), vec![v]));
    }
    out
}

fn outlines(ctx: &mut Ctx, made: &Made) -> Vec<Group> {
    let mut out = Vec::new();
    let form = *ctx.rng.pick(&[
        tables::Dims::MinNomMax,
        tables::Dims::MinMax,
        tables::Dims::Inches,
        tables::Dims::Tolerance,
        tables::Dims::Strip,
    ]);
    let letters = ctx.flip(0.75);
    let at = *ctx.rng.pick(&[At::PlusMinus, At::Limits, At::Inches]);
    let lands = ctx.flip(0.4);
    let packages: Vec<_> = made.part.variants.iter().map(|v| v.package.clone()).collect();
    for (v, p) in packages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.shape != Shape::Free)
    {
        // The numbers at the lines of a drawing of many letters would not fit.
        let letters = letters || p.shape == Shape::Quad && p.span > p.body.0;
        let numbers = ctx.flip(0.7);
        let mut fig = outline(
            &ctx.h,
            v,
            p,
            &Look {
                at: if letters { At::Letters } else { at },
                numbers,
                fig: None,
                frame: ctx.st.frame,
            },
        );
        fig["cap"] = ctx.t(&words::OUTLINE).into();
        let mut items = vec![fig];
        if letters {
            let form = if form == tables::Dims::Strip && p.dims.len() > 10 {
                tables::Dims::MinMax
            } else {
                form
            };
            items.push(tables::dims(ctx, v, p, form));
        }
        let inch = if letters {
            form == tables::Dims::Inches
        } else {
            at == At::Inches
        };
        items.push(
            json!({"kind": "small", "c": ctx.c(if inch { &words::UNIT_MM_INCH } else { &words::UNIT_MM })}),
        );
        if let Some(s) = p.standard.as_ref().filter(|_| ctx.h.size > 8.0) {
            items.push(json!({"kind": "small", "c": {"p": [{"f": format!("std:{v}"), "t": s}]}}));
        }
        let title = json!({"p": [{"f": format!("pkg:{v}:title"), "t": p.printed}, {"t": format!(" – {}", ctx.t(&words::OUTLINE)), "words": true}]});
        out.push(Group::new(Slot::Outline, title, items));
        if lands && !p.lands.is_empty() {
            let solid = ctx.flip(0.5);
            let letters = ctx.flip(0.5);
            let fig = land_figure(
                &ctx.h,
                v,
                p,
                if letters { At::Letters } else { At::Limits },
                solid,
                None,
            );
            let mut items = vec![cap(fig, ctx.t(&words::LAND))];
            if letters {
                let head = p
                    .lands
                    .iter()
                    .map(|d| f(symbol_id("land", v, d), &d.symbol))
                    .collect();
                let row = p
                    .lands
                    .iter()
                    .map(|d| {
                        f(
                            format!("land:{v}:{}:nom", d.key),
                            ctx.h.fixed(
                                d.nom.unwrap_or_default(),
                                crate::doc::digits(d.nom.unwrap_or_default()),
                            ),
                        )
                    })
                    .collect();
                items.push(with(
                    table(
                        vec!["52pt"; p.lands.len()],
                        &"c".repeat(p.lands.len()),
                        head,
                        vec![row],
                    ),
                    "center",
                    true,
                ));
            }
            items.push(json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)}));
            out.push(Group::new(
                Slot::Outline,
                json!({"p": [{"t": format!("{} – {}", p.printed, ctx.t(&words::LAND))}]}),
                items,
            ));
        }
    }
    out
}

fn upper(ctx: &Ctx, cell: &mut Value) {
    if !ctx.st.caps || !matches!(ctx.lang, Lang::En | Lang::De) {
        return;
    }
    // Facts keep the letters the label has.
    for p in cell["p"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter(|p| p.get("f").is_none())
    {
        p["t"] = p["t"].as_str().unwrap_or_default().to_uppercase().into();
    }
}

/// Numbers of headings, tables and figures, in the order of the page.
fn number(ctx: &Ctx, groups: &mut [Group]) -> Vec<String> {
    let (mut tables, mut figures) = (0, 0);
    let mut out = Vec::new();
    for (i, g) in groups.iter_mut().enumerate() {
        out.push(ctx.st.numbered(i + 1, 0));
        upper(ctx, &mut g.title);
        let mut sub = 0;
        for it in &mut g.items {
            if it["kind"] == "h2" {
                sub += 1;
                it["no"] = ctx.st.numbered(i + 1, sub).into();
            }
            let Some(text) = it.get("cap").cloned() else {
                continue;
            };
            let is_table = it["kind"] == "table";
            let mut text = if text.is_string() {
                json!({"p": [{"t": text}]})
            } else {
                text
            };
            let word = if is_table { &TABLE } else { &FIGURE };
            let word = if ctx.lang == Lang::Bi {
                word.zh
            } else {
                word.one(ctx.lang, 0)
            };
            let lead = match (ctx.st.caption, is_table) {
                (Caption::None, _) | (Caption::Figures, true) => None,
                (_, true) => {
                    tables += 1;
                    Some(format!("{word} {tables}. "))
                }
                (c, false) => {
                    figures += 1;
                    let word = if c == Caption::Figures && ctx.lang == Lang::En {
                        "Fig."
                    } else {
                        word
                    };
                    Some(format!("{word} {figures}. "))
                }
            };
            // A house without captions still names the package under its pins.
            let own = text["p"]
                .as_array()
                .is_some_and(|p| p.iter().any(|x| x.get("f").is_some()));
            match lead {
                Some(l) => {
                    if let Some(p) = text["p"].as_array_mut() {
                        p.insert(0, json!({"t": l}));
                    }
                    it["cap"] = text;
                }
                None if own => it["cap"] = text,
                None => it["cap"] = Value::Null,
            }
        }
    }
    out
}

/// Categories whose sheet may be a single drawing.
const DRAWN: [&str; 8] = [
    "battery_holder_fuse_holder",
    "connector_board_wire",
    "connector_interface",
    "fastener_spacer_insert",
    "heatsink_shield_enclosure_clip",
    "potentiometer_trimmer",
    "relay_contactor",
    "switch_button_encoder",
];
pub fn make(seed: u64, name: &str, wish: &Wish) -> Case {
    let mut rng = Rng::stream(seed, name);
    let st = &STYLES[wish.style];
    let who = rng.below(2);
    let maker = &st.makers[who];
    let h = st.house(&mut rng, wish.lang, who);
    let low = *rng.pick(&[
        Low::Bar,
        Low::Bar,
        Low::Bar,
        Low::Hash,
        Low::Slash,
        Low::SmallN,
        Low::Suffix,
    ]);
    let mut ctx = Ctx {
        rng,
        h,
        st,
        lang: wish.lang,
        circuit: parts::circuitry(wish.class),
        mount: Mount::Surface,
        maker,
        low,
        k: wish.style * 2 + who,
        zh: BTreeMap::new(),
    };
    let mut made = parts::make(&mut ctx, wish.class);
    ctx.mount = parts::mount(&made.part);
    let pages = match ctx.mount {
        Mount::Bare => wish.pages.min(4),
        Mount::Leaded => wish.pages.min(12),
        Mount::Surface => wish.pages,
    };
    made.more.mechanical.extend(parts::mechanical_rows(&made.rows));
    let revision = match ctx.rng.below(3) {
        0 => format!("{}.{}", ctx.rng.range(1, 4), ctx.rng.range(0, 9)),
        1 => ["A", "B", "C", "D"][ctx.rng.below(4)].to_owned(),
        _ => format!("{:02}", ctx.rng.range(1, 12)),
    };
    let short = pages == 1;

    // A part of metal or plastic is often shown on one drawing with a border and a title block, its tables beside it.
    let drawing = pages <= 3 && DRAWN.contains(&wish.class) && ctx.flip(0.55);
    let pages = if drawing { 1 } else { pages };
    let mut groups = std::mem::take(&mut made.groups);
    groups.extend(limit_groups(&mut ctx, &made));
    groups.extend(outlines(&mut ctx, &made));
    let rows: usize = made.more.tables.iter().map(|t| t.rows.len()).sum();
    let own = 1.0 + 0.35 * groups.len() as f64 + rows.saturating_sub(12) as f64 / 40.0;
    groups.extend(clutter(
        &mut ctx,
        &made,
        wish.class,
        pages as f64 - own,
        &revision,
    ));
    let rank = |s: Slot| st.order.iter().position(|x| *x == s).unwrap_or(st.order.len());
    groups.sort_by_key(|g| rank(g.slot));
    let numbers = number(&ctx, &mut groups);
    let long = pages > 9;
    // Of some sheets the drawings are pictures.
    if ctx.flip(0.07) {
        let mut n = 0;
        for it in groups.iter_mut().flat_map(|g| &mut g.items) {
            let k = it["kind"].as_str().unwrap_or_default();
            if k.starts_with("outline-")
                || k.starts_with("pins-")
                || matches!(
                    k,
                    "chip" | "choke" | "header" | "body" | "crystal" | "led" | "lands"
                )
            {
                n += 1;
                it["fig"] = format!("pic{n}").into();
            }
        }
    }
    let list: Vec<Value> = groups
        .iter()
        .zip(numbers)
        .map(|(g, no)| json!({"no": no, "title": g.title, "items": g.items, "landscape": g.landscape, "break": long && ctx.rng.chance(0.2)}))
        .collect();

    let series = {
        let n = &made.number;
        let end = if made.loose {
            n.find(['-', '/', ' ']).unwrap_or(n.len().min(7))
        } else {
            made.part.number.len()
        };
        if made.loose {
            n[..end].to_owned()
        } else {
            made.part.number.clone()
        }
    };
    let title = ctx.t(&made.title);
    let count = |ctx: &mut Ctx, a, b| {
        if short {
            a
        } else {
            ctx.rng.range(a as i64, b) as usize
        }
    };
    let (nf, nu) = (count(&mut ctx, 3, 7), count(&mut ctx, 2, 6));
    let features: Vec<String> = words::features(&mut ctx.rng, ctx.circuit, ctx.mount, nf)
        .iter()
        .map(|t| ctx.t(t))
        .collect();
    let uses: Vec<String> = words::uses(&mut ctx.rng, nu).iter().map(|t| ctx.t(t)).collect();
    let mut about = vec![format!("{series} – {title}")];
    let sentences = count(&mut ctx, 1, 5);
    about.extend(
        prose::some(&mut ctx.rng, ctx.circuit, ctx.mount, sentences)
            .iter()
            .map(|t| prose(&ctx, t)),
    );
    let head = |ctx: &Ctx, t: &T| {
        let mut v = ctx.c(t);
        upper(ctx, &mut v);
        v
    };
    let told = made.rows.tabs.iter().filter(|t| **t != Tab::Cell).count();
    let quick: Option<Value> = (!short && told > 2 && ctx.flip(0.4)).then(|| {
        // Plain text: the label quotes the table of limits, not the first page.
        let rows = made
            .rows
            .list
            .iter()
            .zip(&made.rows.terms)
            .zip(&made.rows.tabs)
            .filter(|(_, tab)| **tab != Tab::Cell)
            .map(|(x, _)| x)
            .take(4)
            .map(|(r, t)| {
                vec![
                    ctx.c(t),
                    c(format!("{} {}", tables::one_value(&ctx.h, r), r.unit)),
                ]
            })
            .collect();
        table(vec!["1fr", "auto"], "lr", vec![], rows)
    });
    let front = json!({"features": features, "features-title": head(&ctx, &words::FEATURES), "uses": uses, "uses-title": head(&ctx, &words::APPLICATIONS),
        "about": about, "about-title": head(&ctx, &words::DESCRIPTION), "quick": quick, "quick-title": head(&ctx, &words::QUICK),
        "contents": long, "contents-title": head(&ctx, &words::CONTENTS), "short": short});
    let (y, m, d) = (
        ctx.rng.range(1998, 2026),
        ctx.rng.range(1, 12),
        ctx.rng.range(1, 28),
    );
    let date = match ctx.lang {
        Lang::De => format!("{d:02}.{m:02}.{y}"),
        Lang::Ja | Lang::Zh => format!("{y}年{m}月{d}日"),
        _ if ctx.st.minus == "-" => format!("{y}-{m:02}-{d:02}"),
        _ => format!(
            "{} {y}",
            [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
            ][m as usize - 1]
        ),
    };
    let company = match ctx.lang {
        Lang::En => format!(
            "{} {}",
            maker.name,
            ["Electronics", "Components Inc.", "Devices Ltd."][wish.style % 3]
        ),
        Lang::Zh => format!("{}电子有限公司", maker.name),
        Lang::Bi => format!("{} Electronics Co., Ltd.", maker.name),
        Lang::Ja => format!("{}電子工業株式会社", maker.name),
        Lang::De => format!("{} Elektronik GmbH", maker.name),
    };
    let docno = format!(
        "{}-{}",
        ["DS", "PDS", "SP", "E"][wish.style % 4],
        ctx.rng.range(10_211, 98_760)
    );
    let watermark = if ctx.flip(0.03) {
        ctx.one(&DRAFT)
    } else {
        String::new()
    };
    let mut extra = BTreeMap::new();
    for (k, v) in [
        ("groups", Value::from(list)),
        ("front", front),
        (
            "rev",
            json!(format!(
                "{} {revision}",
                if ctx.lang == Lang::En || ctx.lang == Lang::Bi {
                    "Rev."
                } else {
                    ctx.lang_word()
                }
            )),
        ),
        ("bilingual", json!(ctx.lang == Lang::Bi)),
        ("drawing", json!(drawing)),
        ("cover", json!(pages > 6)),
    ] {
        extra.insert(k.to_owned(), v);
    }
    let doc = Doc {
        maker: MakerOut {
            name: company,
            short: maker.short.into(),
            logo: (wish.style * 2 + who) % 5,
        },
        title: series,
        subtitle: title,
        kind: ctx.t(&KIND),
        docno,
        foot: String::new(),
        date,
        lang: ctx.lang.code(),
        watermark,
        wmsize: 76.0,
        wmgrey: 160,
        images: BTreeMap::new(),
        sections: vec![],
        train: true,
        extra,
        house: ctx.h,
    };
    Case {
        doc,
        part: made.part,
        target: 0,
        number: made.number,
        revision,
        maker: maker.name.into(),
        conflict: None,
        loose: made.loose,
        more: Some(crate::facts::More {
            category: wish.class,
            generator: super::VERSION,
            ..made.more
        }),
    }
}

impl Ctx {
    fn lang_word(&self) -> &'static str {
        words::REVISION.one(self.lang, 0)
    }
}
