//! Passive and protective parts sold from a list: one drawing, one table of values, one of whose rows is the target.
//! What that row states of the target becomes its ratings, so table and ratings cannot disagree.

use super::data::{amount, rated};
use super::*;
use crate::part::asked;

const NOM: Option<&str> = Some("nominal");
const TYP: Option<&str> = Some("typical");

const fn w(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}

const DIAMETER: T = w("Diameter", "直径", "直径", "Durchmesser");
const HEIGHT: T = w("Height", "高度", "高さ", "Höhe");
const SPACING: T = w("Lead spacing", "引脚间距", "リード間隔", "Rastermaß");
const RIPPLE: T = w("Ripple current", "纹波电流", "リプル電流", "Rippelstrom");
const LEAKAGE: T = w("Leakage current", "漏电流", "漏れ電流", "Leckstrom");
pub const VALUE_R: T = w("Resistance", "电阻值", "抵抗値", "Widerstand");
const BETA: T = w("B value", "B值", "B定数", "B-Wert");
const AC_VOLTAGE: T = w("AC voltage", "交流电压", "許容AC電圧", "Wechselspannung");
const VARISTOR_VOLTAGE: T = w("Varistor voltage", "压敏电压", "バリスタ電圧", "Varistorspannung");
const CLAMPING: T = w("Clamping voltage", "钳位电压", "制限電圧", "Klemmspannung");
const SURGE_CURRENT: T = w("Surge current", "浪涌电流", "サージ電流", "Stoßstrom");
const PEAK_CURRENT: T = w(
    "Peak pulse current",
    "峰值脉冲电流",
    "ピークパルス電流",
    "Impulsstrom",
);
const STAND_OFF: T = w(
    "Stand-off voltage",
    "反向工作电压",
    "スタンドオフ電圧",
    "Arbeitsspannung",
);
const BREAKDOWN: T = w(
    "Breakdown voltage",
    "击穿电压",
    "ブレークダウン電圧",
    "Durchbruchspannung",
);
const SPARKOVER: T = w(
    "DC spark-over voltage",
    "直流击穿电压",
    "直流放電開始電圧",
    "Ansprechgleichspannung",
);
const HOLD: T = w("Hold current", "保持电流", "保持電流", "Haltestrom");
const TRIP: T = w("Trip current", "动作电流", "トリップ電流", "Auslösestrom");
const BREAKING: T = w("Breaking capacity", "分断能力", "遮断容量", "Ausschaltvermögen");
const MELTING: T = w("Melting integral", "熔化热能值", "溶断I²t値", "Schmelzintegral");
const TURNS: T = w(
    "Turns ratio Np:Ns",
    "匝数比 Np:Ns",
    "巻数比 Np:Ns",
    "Übersetzung Np:Ns",
);
const LEAK_L: T = w(
    "Leakage inductance",
    "漏感",
    "漏れインダクタンス",
    "Streuinduktivität",
);
const ELEMENTS: T = w(
    "Number of resistors",
    "电阻个数",
    "素子数",
    "Anzahl der Widerstände",
);

/// A column of the table of values.
struct Head {
    term: T,
    /// Printed as an upper (`Some(true)`) or lower limit.
    limit: Option<bool>,
    unit: &'static str,
    quantity: &'static str,
    basis: Option<&'static str>,
    form: Form,
    /// The letter of the drawing, printed instead of a word: the target's cell is the dimension of that name.
    letter: &'static str,
}

fn head(term: T, unit: &'static str, quantity: &'static str, basis: Option<&'static str>) -> Head {
    Head {
        term,
        limit: None,
        unit,
        quantity,
        basis,
        form: Form::Number,
        letter: "",
    }
}

fn most(term: T, unit: &'static str, quantity: &'static str) -> Head {
    Head {
        limit: Some(true),
        ..head(term, unit, quantity, Some(GUA))
    }
}

fn least(term: T, unit: &'static str, quantity: &'static str) -> Head {
    Head {
        limit: Some(false),
        ..head(term, unit, quantity, Some(GUA))
    }
}

fn tcr() -> Head {
    Head {
        form: Form::Read,
        ..head(
            words::TCR,
            "ppm/K",
            "resistance_temperature_coefficient",
            Some(GUA),
        )
    }
}

fn size(term: T, quantity: &'static str, letter: &'static str) -> Head {
    Head {
        letter,
        ..head(term, "mm", quantity, None)
    }
}

/// Many houses head their tables with the symbols alone. None of them may contain `max`, which would make it a limit.
const SIGNS: [(&str, &str); 22] = [
    ("resistance", "R"),
    ("power_dissipation", "P_{R}"),
    ("rated_current", "I_{N}"),
    ("inductance", "L"),
    ("dc_resistance", "R_{DC}"),
    ("leakage_inductance", "L_{S}"),
    ("capacitance", "C_{R}"),
    ("rated_voltage", "U_{R}"),
    ("ripple_current", "I_{AC,R}"),
    ("equivalent_series_resistance", "ESR"),
    ("varistor_voltage", "V_{1mA}"),
    ("clamping_voltage", "V_{C}"),
    ("surge_current", "I_{S}"),
    ("b_constant", "B"),
    ("hold_current", "I_{H}"),
    ("trip_current", "I_{T}"),
    ("melting_integral", "I^{2}t"),
    ("sparkover_voltage", "V_{S}"),
    ("standoff_voltage", "V_{RWM}"),
    ("breakdown_voltage", "V_{BR}"),
    ("pulse_current", "I_{PP}"),
    ("reverse_current", "I_{R}"),
];

impl Head {
    fn text(&self, ctx: &Ctx, symbolic: bool) -> String {
        if !self.letter.is_empty() {
            return format!("{} (mm)", self.letter);
        }
        let sign = SIGNS.iter().find(|s| symbolic && s.0 == self.quantity);
        let mut s = sign.map_or_else(|| ctx.t(&self.term), |s| ctx.h.sym(s.1));
        match self.limit {
            Some(true) => s.push_str(" max."),
            Some(false) => s.push_str(" min."),
            None => {}
        }
        if !self.unit.is_empty() {
            s = format!("{s} ({})", self.unit);
        }
        s
    }
}

struct List {
    class: &'static str,
    title: T,
    drawing: &'static str,
    g: Value,
    /// What the drawing measures; those with a column carry their letter, the others their number.
    dims: Vec<Dim>,
    pins: Vec<Pin>,
    /// The name of the size, where the part has one.
    printed: String,
    columns: Vec<Head>,
    /// Code of the value in the part number and the cells.
    rows: Vec<(String, Vec<String>)>,
    target: usize,
    /// What the code of the value stands for; its cell is that of the first column.
    code: T,
    tolerance: Option<(&'static str, &'static str)>,
    limits: Rows,
    groups: Vec<Group>,
}

/// Three figures as they are printed on parts: 4R7, 100, 222.
fn three(v: f64) -> String {
    if v < 1.0 {
        return format!("R{:02.0}", v * 100.0);
    }
    if v < 10.0 {
        return format!("{v:.1}").replace('.', "R");
    }
    let e = v.log10().floor() as i32 - 1;
    format!("{:02.0}{e}", v / 10f64.powi(e))
}

fn list(ctx: &mut Ctx, mut o: List) -> Made {
    for d in &mut o.dims {
        d.symbol = d.key.to_owned();
    }
    let body = |k: &str| {
        o.dims
            .iter()
            .find(|d| d.meaning == k)
            .and_then(|d| d.nom)
            .unwrap_or(1.0)
    };
    let terminals = o.pins.len() as u32;
    let p = free(
        &o.printed,
        terminals,
        (body("body_length"), body("body_width")),
        o.dims.clone(),
    );
    let mut fig = drawing(ctx, o.drawing, &p, o.g, false);
    for c in o.columns.iter().filter(|c| !c.letter.is_empty()) {
        let d = p
            .dims
            .iter()
            .find(|d| d.key == c.letter)
            .expect("a column measures a line of the drawing");
        fig["dims"][c.letter] = f(symbol_id("d/dim", 0, d), c.letter);
    }
    fig["mark"] = "page:dim:0|pin:0".into();

    let letter = *ctx.rng.pick(&["R", "C", "G", "K", "V", "N"]);
    let series = format!("{}{letter}{}", &ctx.maker.prefix[..2], ctx.rng.range(12, 98));
    let dash = *ctx.rng.pick(&["-", "-", "/"]);
    let (tape, mut tapes, _) = packed(ctx, ["T", "R", "B"]);
    // No letter at all is a code too.
    if ctx.flip(0.25)
        && let Some(t) = tapes.iter_mut().find(|t| t.0 != tape)
    {
        t.0.clear();
    }
    let tol = o.tolerance.map_or("", |t| t.0);
    let number = |code: &str| format!("{series}{dash}{code}{tol}{tape}");
    let own = number(&o.rows[o.target].0);

    let symbolic = ctx.flip(0.25);
    let heads: Vec<String> = o.columns.iter().map(|h| h.text(ctx, symbolic)).collect();
    let mut first = vec![ctx.c(&words::ORDER_CODE)];
    first.extend(o.columns.iter().zip(&heads).map(|(h, text)| {
        if h.letter.is_empty() {
            c(text)
        } else {
            f(format!("sym:dim:0:{}", h.letter), text)
        }
    }));
    // A question of the class is answered by the first column that has it.
    let questions = asked(o.class);
    let mut rows = Vec::new();

    let of_tolerance = questions.contains(&("tolerance", "nominal"));
    let mut tolerance_id = None;
    if let Some((_, b)) = o.tolerance.filter(|_| of_tolerance) {
        tolerance_id = Some(rated(&mut o.limits, "tolerance", "nominal", &Amount::read(b)));
    }
    // `330 ±20 %` in one cell.
    let beside = o.tolerance.filter(|_| ctx.flip(0.25)).map(|t| t.1);
    for (i, (code, cells)) in o.rows.iter().enumerate() {
        let hit = i == o.target;
        let no = number(code);
        let mut r = vec![if hit { f("order:0:number", no) } else { c(no) }];
        for (k, ((text, h), name)) in cells.iter().zip(&o.columns).zip(&heads).enumerate() {
            let tolerance = beside.filter(|_| k == 0);
            let text = &tolerance.map_or_else(|| text.clone(), |t| format!("{text} {t}"));
            let mut cell = match h.basis {
                _ if !hit => c(text),
                _ if !h.letter.is_empty() => f(format!("dim:0:{}:nom", h.letter), text),
                Some(b) if questions.contains(&(h.quantity, b)) => {
                    let (value, _) = amount(text, name, h.form, h.unit, ctx.h.range);
                    let lower = o
                        .limits
                        .list
                        .iter()
                        .zip(&o.limits.tabs)
                        .position(|(r, t)| *t == Tab::Cell && r.quantity == Some(h.quantity));
                    // The highest value beside the lowest belongs to the same answer.
                    let id = if let (Some(i), Amount::Range { max, .. }) = (lower, &value) {
                        o.limits.list[i].max = *max;
                        format!("rate:{i}:max")
                    } else {
                        let id = rated(&mut o.limits, h.quantity, b, &value);
                        match h.limit {
                            Some(false) => id.replace(":val", ":min"),
                            _ => id,
                        }
                    };
                    f(id, text)
                }
                _ => c(text),
            };
            if let (true, Some(_), Some(id)) = (hit, tolerance, &tolerance_id) {
                tagged(&mut cell, id);
            }
            r.push(cell);
        }
        rows.push(r);
    }
    let k = o.columns.len();
    let mut widths = vec!["1.5fr"];
    widths.extend(vec!["1fr"; k]);
    let mut t = with(
        table(widths, &format!("l{}", "c".repeat(k)), first, rows),
        "mark",
        "page:order",
    );
    let cols = o
        .columns
        .iter()
        .map(|h| col(h.quantity, h.basis, h.unit, h.form))
        .collect();
    let table_of = measured(ctx, &mut t, 0, "order_code", cols);

    let unit = json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)});
    let mut groups = vec![
        Group::new(Slot::Outline, ctx.c(&words::OUTLINE), vec![fig, unit]),
        Group::new(Slot::Sizes, ctx.c(&words::CHARACTERISTICS), vec![t]),
    ];
    groups.append(&mut o.groups);
    let mut more = More {
        tables: vec![table_of],
        ..More::default()
    };
    if ctx.flip(0.6) || tolerance_id.is_some() && beside.is_none() {
        let (code, cells) = &o.rows[o.target];
        let own_value = format!("{} {}", cells[0], o.columns[0].unit);
        let mut s = vec![
            segment(
                &series,
                words::SERIES,
                vec![(series.clone(), ctx.cell("", &o.title))],
            ),
            segment(code, o.code, vec![(code.clone(), c(own_value))]),
        ];
        if let Some((a, b)) = o.tolerance {
            let cell = match tolerance_id {
                Some(id) => f(id, b),
                None => c(b),
            };
            s.push(segment(a, words::TOLERANCE, vec![(a.to_owned(), cell)]));
        }
        s.push(segment(&tape, words::PACKING, tapes));
        let (g, codes) = key(ctx, &own, s);
        groups.push(g);
        more.codes = codes;
    }
    super::own(Own {
        class: o.class,
        title: o.title,
        package: p,
        pins: o.pins,
        number: own,
        rows: o.limits,
        more,
        groups,
    })
}

const E12: [f64; 12] = [1.0, 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2];

/// `n` rising values of the series E12 (`from` is a power of ten), every one, every second or every third.
fn steps(ctx: &mut Ctx, from: f64, n: usize) -> Vec<f64> {
    let start = ctx.rng.below(6);
    let step = if n > 14 { 1 } else { 1 + ctx.rng.below(3) };
    (0..n)
        .map(|i| {
            let k = start + i * step;
            let v = from * E12[k % 12] * 10f64.powi((k / 12) as i32);
            round(v, if v < 10.0 { 2 } else { 0 })
        })
        .collect()
}

fn fixed(key: &'static str, meaning: &'static str, v: f64, t: f64) -> Dim {
    span(key, meaning, v - t, v, v + t)
}

fn show(ctx: &Ctx, v: f64) -> String {
    ctx.h.num(v)
}

fn climate(ctx: &mut Ctx, r: &mut Rows) {
    ambient(ctx, r, Tab::Spec);
    if ctx.flip(0.5) {
        storage(ctx, r, Tab::Spec);
    }
}

fn poles(names: [&str; 2]) -> Vec<Pin> {
    plain_pins(&names)
        .into_iter()
        .enumerate()
        .map(|(i, signal)| Pin {
            number: (i + 1).to_string(),
            signal,
        })
        .collect()
}

/// The names of both terminals as facts of the drawing.
fn marks(names: [&str; 2]) -> Value {
    json!([f("d/pin:0:1:name", names[0]), f("d/pin:0:2:name", names[1])])
}

/// Body along the wire, thickness, wire: a cylinder between two wires.
fn axial(l: f64, d: f64, wire: f64, lead: f64) -> Vec<Dim> {
    vec![
        fixed("L", "body_length", l, 0.5),
        fixed("D", "body_width", d, 0.3),
        fixed("d", "lead_width", wire, 0.05),
        fixed("H", "lead_length", lead, 2.0),
    ]
}

/// A can or disc on two wires.
fn radial(d: f64, h: f64, p: f64, wire: f64, lead: f64) -> Vec<Dim> {
    vec![
        exact("D", "body_length", d),
        exact("H", "height", h),
        exact("P", "pitch", p),
        fixed("d", "lead_width", wire, 0.05),
        fixed("L", "lead_length", lead, 1.0),
    ]
}

pub fn power_resistor(ctx: &mut Ctx) -> Made {
    let shunt = ctx.flip(0.45);
    let mut r = Rows::default();
    let n = data::many(ctx, (5, 10), 38);
    let target = ctx.rng.below(n);
    let watts = *ctx.rng.pick(if shunt {
        &[1.0, 2.0, 3.0, 5.0][..]
    } else {
        &[2.0, 3.0, 5.0, 7.0, 10.0]
    });
    let values: Vec<f64> = if shunt {
        (1..=n).map(|i| i as f64 * 0.5).collect()
    } else {
        steps(ctx, 0.1, n)
    };
    // The current that heats the element to its rating.
    let amps = |v: f64| round((watts / if shunt { v / 1000.0 } else { v }).sqrt(), 1);
    let rows = values
        .iter()
        .map(|v| {
            let code = if shunt {
                format!("{v:.1}").replace('.', "L")
            } else {
                three(*v)
            };
            let drift = if shunt { "±75" } else { "±300" };
            (
                code,
                vec![
                    show(ctx, *v),
                    show(ctx, watts),
                    show(ctx, amps(*v)),
                    drift.to_owned(),
                ],
            )
        })
        .collect();
    climate(ctx, &mut r);
    let (drawing, g, dims) = if shunt {
        let rng = &mut ctx.rng;
        let d = vec![
            around(rng, "L", "body_length", 6.3, 0.2),
            around(rng, "W", "body_width", 3.2, 0.2),
            around(rng, "T", "height", 0.9, 0.1),
            around(rng, "a", "lead_length", 1.1, 0.1),
        ];
        ("chip", json!({"cap": false, "both": false}), d)
    } else {
        let (l, d) = (round(6.0 + watts * 1.8, 1), round(2.8 + watts * 0.55, 1));
        ("axial", json!({"bands": true}), axial(l, d, 0.8, 28.0))
    };
    let title = if shunt {
        w(
            "Current Sense Resistor",
            "电流检测电阻",
            "電流検出用抵抗器",
            "Strommesswiderstand",
        )
    } else {
        w(
            "Wirewound Power Resistor",
            "线绕功率电阻",
            "巻線形電力抵抗器",
            "Drahtgewickelter Leistungswiderstand",
        )
    };
    list(
        ctx,
        List {
            class: "resistor",
            title,
            drawing,
            g,
            dims,
            pins: unnamed(),
            printed: if shunt { "2512".into() } else { String::new() },
            columns: vec![
                head(VALUE_R, if shunt { "mΩ" } else { "Ω" }, "resistance", NOM),
                head(words::RATED_POWER, "W", "power_dissipation", Some(ABS)),
                head(words::RATED_CURRENT, "A", "rated_current", NOM),
                tcr(),
            ],
            rows,
            target,
            code: VALUE_R,
            tolerance: Some(if shunt { ("F", "±1 %") } else { ("J", "±5 %") }),
            limits: r,
            groups: vec![],
        },
    )
}

pub fn network(ctx: &mut Ctx) -> Made {
    let n = ctx.rng.range(5, 10) as usize;
    // One end of all on pin 1, or pairs.
    let bussed = !n.is_multiple_of(2) || ctx.flip(0.6);
    let elements = if bussed { n - 1 } else { n / 2 };
    let mut r = Rows::default();
    let count = data::many(ctx, (6, 11), 45);
    let target = ctx.rng.below(count);
    let values = steps(ctx, 100.0, count);
    climate(ctx, &mut r);
    let rows = values
        .iter()
        .map(|v| {
            (
                three(*v),
                vec![show(ctx, *v), elements.to_string(), "0.125".into(), "100".into()],
            )
        })
        .collect();
    let dims = vec![
        fixed("L", "body_length", n as f64 * 2.54, 0.3),
        fixed("H", "height", 5.0, 0.3),
        fixed("W", "body_width", 2.3, 0.2),
        exact("P", "pitch", 2.54),
        fixed("d", "lead_width", 0.5, 0.05),
        fixed("T", "lead_length", 3.4, 0.4),
    ];
    let wiring = json!({"kind": "wiring-network", "n": n, "bussed": bussed, "mark": "page:pin:0", "cap": ctx.t(&words::CIRCUIT)});
    let numbers: Vec<String> = (1..=n).map(|i| i.to_string()).collect();
    let circuit = Group::new(Slot::Pins, ctx.c(&words::PINOUT), vec![wiring]);
    list(
        ctx,
        List {
            class: "resistor",
            title: if bussed {
                w(
                    "Bussed Resistor Network",
                    "公共端排阻",
                    "共通端子形抵抗ネットワーク",
                    "Widerstandsnetzwerk mit gemeinsamem Anschluss",
                )
            } else {
                w(
                    "Isolated Resistor Network",
                    "独立式排阻",
                    "独立形抵抗ネットワーク",
                    "Widerstandsnetzwerk mit getrennten Elementen",
                )
            },
            drawing: "sip",
            g: json!({"n": n}),
            dims,
            pins: bare(&numbers),
            printed: format!("SIP-{n}"),
            columns: vec![
                head(VALUE_R, "Ω", "resistance", NOM),
                head(ELEMENTS, "", "", None),
                head(words::RATED_POWER, "W", "power_dissipation", Some(ABS)),
                head(words::MAX_WORKING, "V", "working_voltage", Some(REC)),
            ],
            rows,
            target,
            code: VALUE_R,
            tolerance: Some(("G", "±2 %")),
            limits: r,
            groups: vec![circuit],
        },
    )
}

pub fn thermistor(ctx: &mut Ctx) -> Made {
    let varistor = ctx.flip(0.5);
    let mut r = Rows::default();
    let n = data::many(ctx, (6, 11), 26);
    let target = ctx.rng.below(n);
    let d = *ctx.rng.pick(if varistor {
        &[7.0, 10.0, 14.0, 20.0][..]
    } else {
        &[3.0, 5.0, 8.0, 10.0]
    });
    let pitch = if d < 9.0 { 5.0 } else { 7.5 };
    climate(ctx, &mut r);
    let mut o = List {
        class: "varistor",
        title: w(
            "Metal Oxide Varistor",
            "金属氧化物压敏电阻",
            "金属酸化物バリスタ",
            "Metalloxid-Varistor",
        ),
        drawing: "radial",
        g: json!({"disc": true}),
        dims: radial(d + 1.5, d + 4.5, pitch, if d < 12.0 { 0.6 } else { 0.8 }, 25.0),
        pins: unnamed(),
        printed: String::new(),
        columns: vec![
            head(VARISTOR_VOLTAGE, "V", "varistor_voltage", NOM),
            head(AC_VOLTAGE, "V", "working_voltage", Some(REC)),
            most(CLAMPING, "V", "clamping_voltage"),
            head(SURGE_CURRENT, "A", "surge_current", Some(ABS)),
        ],
        rows: vec![],
        target,
        code: VARISTOR_VOLTAGE,
        tolerance: Some(("K", "±10 %")),
        limits: r,
        groups: vec![],
    };
    if varistor {
        // Varistor voltage and the AC voltage it is sold for.
        let steps = [
            (18.0, 11.0),
            (22.0, 14.0),
            (27.0, 17.0),
            (33.0, 20.0),
            (39.0, 25.0),
            (47.0, 30.0),
            (56.0, 35.0),
            (68.0, 40.0),
            (82.0, 50.0),
            (100.0, 60.0),
            (120.0, 75.0),
            (150.0, 95.0),
            (180.0, 115.0),
            (200.0, 130.0),
            (220.0, 140.0),
            (240.0, 150.0),
            (270.0, 175.0),
            (300.0, 190.0),
            (330.0, 210.0),
            (360.0, 230.0),
            (390.0, 250.0),
            (430.0, 275.0),
            (470.0, 300.0),
            (510.0, 320.0),
            (560.0, 350.0),
            (620.0, 385.0),
        ];
        let amps = show(ctx, round(d * d * 9.0, 0));
        let from = ctx.rng.below(steps.len() - n + 1);
        o.rows = steps[from..from + n]
            .iter()
            .map(|(v, ac)| {
                (
                    three(*v),
                    vec![
                        show(ctx, *v),
                        show(ctx, *ac),
                        show(ctx, round(v * 1.65, 0)),
                        amps.clone(),
                    ],
                )
            })
            .collect();
        return list(ctx, o);
    }
    o.class = "thermistor";
    o.title = w("NTC Thermistor", "NTC热敏电阻", "NTCサーミスタ", "NTC-Heißleiter");
    o.columns = vec![
        head(VALUE_R, "kΩ", "resistance", NOM),
        head(BETA, "K", "b_constant", NOM),
        head(words::RATED_POWER, "mW", "power_dissipation", Some(ABS)),
    ];
    o.code = VALUE_R;
    o.tolerance = Some(("J", "±5 %"));
    let power = show(ctx, d * 40.0);
    o.rows = steps(ctx, 1.0, n)
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let b = 3370 + (i * 75) % 700;
            (
                three(v * 1000.0),
                vec![show(ctx, *v), b.to_string(), power.clone()],
            )
        })
        .collect();
    list(ctx, o)
}

/// Diameter or length, height, lead spacing.
type Can = (f64, f64, f64);
const CANS: [Can; 8] = [
    (5.0, 11.0, 2.0),
    (6.3, 11.0, 2.5),
    (8.0, 11.5, 3.5),
    (10.0, 12.5, 5.0),
    (10.0, 20.0, 5.0),
    (12.5, 20.0, 5.0),
    (16.0, 25.0, 7.5),
    (18.0, 35.5, 7.5),
];
const BOXES: [Can; 7] = [
    (7.2, 8.0, 5.0),
    (7.2, 9.5, 5.0),
    (13.0, 9.0, 10.0),
    (13.0, 11.0, 10.0),
    (18.0, 11.0, 15.0),
    (18.0, 14.5, 15.0),
    (26.5, 17.0, 22.5),
];

struct Cans {
    title: T,
    sizes: &'static [Can],
    volts: f64,
    unit: &'static str,
    /// The power of ten the values begin at.
    from: f64,
    ripple: bool,
    polar: bool,
}

fn capacitors(ctx: &mut Ctx, k: Cans) -> Made {
    // A whole series has several values in each can.
    let each = if ctx.flip(0.35) { 3 } else { 1 };
    let n = k.sizes.len() * each;
    let target = ctx.rng.below(n);
    let values = steps(ctx, k.from, n);
    let mut r = Rows::default();
    climate(ctx, &mut r);
    let rows = values
        .iter()
        .zip(k.sizes.iter().flat_map(|s| vec![s; each]))
        .map(|(v, s)| {
            let x = if k.ripple {
                round(s.0 * s.1 * 3.4, 0)
            } else {
                round(9.0 / (s.0 * s.1).sqrt(), 2)
            };
            let of = [*v, k.volts, s.0, s.1, s.2, x];
            (three(*v), of.map(|x| show(ctx, x)).to_vec())
        })
        .collect();
    let s = k.sizes[target / each];
    let boxed = k.sizes.len() == BOXES.len();
    let names = ["+", "−"];
    let mut g = json!({"disc": false, "boxed": boxed});
    if k.polar {
        g["marks"] = marks(names);
    }
    list(
        ctx,
        List {
            class: "capacitor",
            title: k.title,
            drawing: "radial",
            g,
            dims: radial(s.0, s.1, s.2, 0.6, 15.0),
            pins: if k.polar { poles(names) } else { unnamed() },
            printed: String::new(),
            columns: vec![
                head(words::CAPACITANCE, k.unit, "capacitance", NOM),
                head(words::RATED_VOLTAGE, "V", "rated_voltage", NOM),
                size(DIAMETER, if boxed { "body_length" } else { "diameter" }, "D"),
                size(HEIGHT, "height", "H"),
                size(SPACING, "pitch", "P"),
                if k.ripple {
                    head(RIPPLE, "mA", "ripple_current", Some(ABS))
                } else {
                    most(words::ESR, "Ω", "equivalent_series_resistance")
                },
            ],
            rows,
            target,
            code: words::CAPACITANCE,
            tolerance: Some(if boxed { ("K", "±10 %") } else { ("M", "±20 %") }),
            limits: r,
            groups: vec![],
        },
    )
}

pub fn electrolytic(ctx: &mut Ctx) -> Made {
    let polymer = ctx.flip(0.35);
    let volts = *ctx.rng.pick(if polymer {
        &[6.3, 10.0, 16.0, 25.0][..]
    } else {
        &[16.0, 25.0, 35.0, 50.0, 63.0, 100.0]
    });
    let title = if polymer {
        w(
            "Conductive Polymer Capacitor",
            "导电聚合物固体电容器",
            "導電性高分子コンデンサ",
            "Polymer-Elektrolytkondensator",
        )
    } else {
        w(
            "Aluminium Electrolytic Capacitor",
            "铝电解电容器",
            "アルミ電解コンデンサ",
            "Aluminium-Elektrolytkondensator",
        )
    };
    capacitors(
        ctx,
        Cans {
            title,
            sizes: &CANS,
            volts,
            unit: "µF",
            from: 10.0,
            ripple: true,
            polar: true,
        },
    )
}

pub fn film(ctx: &mut Ctx) -> Made {
    let double = ctx.flip(0.4);
    let volts = *ctx.rng.pick(if double {
        &[2.7, 3.0, 5.5][..]
    } else {
        &[63.0, 100.0, 250.0, 400.0, 630.0]
    });
    let title = if double {
        w(
            "Electric Double-Layer Capacitor",
            "双电层电容器",
            "電気二重層コンデンサ",
            "Doppelschichtkondensator",
        )
    } else {
        w(
            "Metallized Film Capacitor",
            "金属化薄膜电容器",
            "メタライズドフィルムコンデンサ",
            "Metallisierter Folienkondensator",
        )
    };
    capacitors(
        ctx,
        Cans {
            title,
            sizes: if double { &CANS[2..] } else { &BOXES },
            volts,
            unit: if double { "F" } else { "nF" },
            from: if double { 1.0 } else { 10.0 },
            ripple: false,
            polar: double,
        },
    )
}

pub fn fuse(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let n = data::many(ctx, (6, 10), 22);
    let target = ctx.rng.below(n);
    climate(ctx, &mut r);
    if ctx.flip(0.5) {
        let all = [
            0.05, 0.1, 0.17, 0.2, 0.25, 0.3, 0.4, 0.5, 0.65, 0.75, 0.9, 1.1, 1.35, 1.6, 1.85, 2.5, 3.0, 4.0,
            5.0, 6.0, 7.0, 9.0,
        ];
        let from = ctx.rng.below(all.len() - n + 1);
        let amps = &all[from..from + n];
        let volts = *ctx.rng.pick(&[16.0, 30.0, 60.0, 72.0]);
        let at = |i: usize| (round(6.5 + i as f64 * 0.9, 1), round(10.0 + i as f64 * 1.1, 1));
        let rows = amps
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let (d, h) = at(i);
                let of = [
                    *a,
                    round(a * 2.0, 2),
                    volts,
                    round(0.85 / (1.0 + a * 4.0), 3),
                    d,
                    h,
                ];
                (format!("{:03.0}", a * 100.0), of.map(|x| show(ctx, x)).to_vec())
            })
            .collect();
        let (d, h) = at(target);
        return list(
            ctx,
            List {
                class: "resettable_fuse",
                title: w(
                    "Resettable Polymer Fuse",
                    "自恢复保险丝",
                    "リセッタブルヒューズ",
                    "Rückstellbare Polymersicherung",
                ),
                drawing: "radial",
                g: json!({"disc": true}),
                dims: radial(d, h, 5.1, 0.6, 7.6),
                pins: unnamed(),
                printed: String::new(),
                columns: vec![
                    head(HOLD, "A", "hold_current", NOM),
                    head(TRIP, "A", "trip_current", NOM),
                    head(words::RATED_VOLTAGE, "V", "rated_voltage", NOM),
                    most(VALUE_R, "Ω", "resistance"),
                    size(DIAMETER, "body_length", "D"),
                    size(HEIGHT, "height", "H"),
                ],
                rows,
                target,
                code: HOLD,
                tolerance: None,
                limits: r,
                groups: vec![],
            },
        );
    }
    let all = [
        0.1, 0.16, 0.2, 0.25, 0.315, 0.4, 0.5, 0.63, 0.8, 1.0, 1.25, 1.6, 2.0, 2.5, 3.15, 4.0, 5.0, 6.3, 8.0,
        10.0, 12.5, 16.0,
    ];
    let from = ctx.rng.below(all.len() - n + 1);
    let amps = &all[from..from + n];
    let volts = *ctx.rng.pick(&[125.0, 250.0]);
    let rows = amps
        .iter()
        .map(|a| {
            let of = [
                *a,
                volts,
                if *a > 3.0 { 35.0 } else { 50.0 },
                round(a * a * 1.9, 2),
            ];
            (format!("{:05.0}", a * 1000.0), of.map(|x| show(ctx, x)).to_vec())
        })
        .collect();
    list(
        ctx,
        List {
            class: "fuse",
            title: w(
                "Glass Tube Fuse, Time-Lag",
                "延时玻璃管保险丝",
                "タイムラグ形ガラス管ヒューズ",
                "Glasrohrsicherung, träge",
            ),
            drawing: "tube",
            g: json!({}),
            dims: vec![
                fixed("L", "body_length", 20.0, 0.5),
                fixed("D", "body_width", 5.2, 0.2),
                fixed("a", "lead_length", 5.0, 0.4),
            ],
            pins: unnamed(),
            printed: String::new(),
            columns: vec![
                head(words::RATED_CURRENT, "A", "rated_current", NOM),
                head(words::RATED_VOLTAGE, "V", "rated_voltage", NOM),
                head(BREAKING, "A", "breaking_current", Some(ABS)),
                head(MELTING, "A²s", "melting_integral", TYP),
            ],
            rows,
            target,
            code: words::RATED_CURRENT,
            tolerance: None,
            limits: r,
            groups: vec![],
        },
    )
}

pub fn suppressor(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let n = ctx.rng.range(6, 10) as usize;
    let target = ctx.rng.below(n);
    if ctx.flip(0.4) {
        let volts = [75.0, 90.0, 150.0, 230.0, 300.0, 350.0, 420.0, 470.0, 600.0, 800.0];
        let ka = *ctx.rng.pick(&[2.5, 5.0, 10.0, 20.0]);
        climate(ctx, &mut r);
        let rows = volts[..n]
            .iter()
            .map(|v| {
                (
                    three(*v),
                    [*v, ka, round(v * 2.3, 0)].map(|x| show(ctx, x)).to_vec(),
                )
            })
            .collect();
        return list(
            ctx,
            List {
                class: "gas_discharge_tube",
                title: w(
                    "Gas Discharge Tube",
                    "陶瓷气体放电管",
                    "ガス放電管",
                    "Gasentladungsableiter",
                ),
                drawing: "tube",
                g: json!({}),
                dims: vec![
                    fixed("L", "body_length", 6.0, 0.3),
                    fixed("D", "body_width", 8.0, 0.2),
                    fixed("a", "lead_length", 1.2, 0.2),
                ],
                pins: unnamed(),
                printed: String::new(),
                columns: vec![
                    head(SPARKOVER, "V", "sparkover_voltage", NOM),
                    head(SURGE_CURRENT, "kA", "surge_current", Some(ABS)),
                    most(CLAMPING, "V", "clamping_voltage"),
                ],
                rows,
                target,
                code: SPARKOVER,
                tolerance: Some(("M", "±20 %")),
                limits: r,
                groups: vec![],
            },
        );
    }
    let all = [
        5.0, 6.0, 6.5, 7.0, 7.5, 8.0, 8.5, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 20.0,
        22.0, 24.0, 26.0, 28.0, 30.0, 33.0, 36.0, 40.0, 43.0, 45.0, 48.0, 51.0, 54.0, 58.0, 60.0, 64.0, 70.0,
        75.0, 78.0, 85.0, 90.0, 100.0, 110.0, 120.0, 130.0, 150.0, 160.0, 170.0,
    ];
    let n = data::many(ctx, (6, 10), all.len());
    let from = ctx.rng.below(all.len() - n + 1);
    let volts = &all[from..from + n];
    let target = ctx.rng.below(n);
    // Many state the breakdown voltage from its lowest to its highest value.
    let upper = ctx.flip(0.5);
    let watts = *ctx.rng.pick(&[400.0, 600.0, 1500.0]);
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    let rows = volts
        .iter()
        .map(|v| {
            let clamp = round(v * 1.62, 1);
            let leak = if *v < 10.0 { 200.0 } else { 1.0 };
            let mut of = vec![*v, round(v * 1.11, 1), clamp, round(watts / clamp, 1), leak];
            if upper {
                of.insert(2, round(v * 1.23, 1));
            }
            (
                format!("{:03.0}", v * 10.0),
                of.iter().map(|x| show(ctx, *x)).collect(),
            )
        })
        .collect();
    let rng = &mut ctx.rng;
    let dims = vec![
        around(rng, "L", "body_length", 4.6, 0.2),
        around(rng, "W", "body_width", 3.6, 0.2),
        around(rng, "H", "height", 2.3, 0.1),
        around(rng, "a", "lead_length", 1.2, 0.1),
        around(rng, "b", "lead_width", 2.1, 0.1),
    ];
    let printed = *ctx.rng.pick(&["SMB", "DO-214AA"]);

    let mut columns = vec![
        head(STAND_OFF, "V", "standoff_voltage", Some(REC)),
        least(BREAKDOWN, "V", "breakdown_voltage"),
        most(CLAMPING, "V", "clamping_voltage"),
        head(PEAK_CURRENT, "A", "pulse_current", Some(ABS)),
        most(LEAKAGE, "µA", "reverse_current"),
    ];
    if upper {
        columns.insert(2, most(BREAKDOWN, "V", "breakdown_voltage"));
    }
    let names = ["Cathode", "Anode"];
    list(
        ctx,
        List {
            class: "tvs",
            title: w(
                "Transient Voltage Suppressor Diode",
                "瞬态电压抑制二极管",
                "TVSダイオード",
                "Suppressordiode",
            ),
            drawing: "moulded",
            g: json!({"marks": marks(names)}),
            dims,
            pins: poles(names),
            printed: printed.into(),
            columns,
            rows,
            target,
            code: STAND_OFF,
            tolerance: None,
            limits: r,
            groups: vec![],
        },
    )
}

pub fn transformer(ctx: &mut Ctx) -> Made {
    let choke = ctx.flip(0.5);
    let mut r = Rows::default();
    let n = ctx.rng.range(5, 9) as usize;
    let target = ctx.rng.below(n);
    let (l, width) = *ctx
        .rng
        .pick(&[(13.0, 10.5), (17.5, 15.0), (22.0, 18.0), (28.0, 21.0)]);
    let h = round(ctx.rng.between(9.0, 24.0), 1);
    let values = steps(ctx, if choke { 1.0 } else { 100.0 }, n);
    let feet: Vec<(&str, f64, f64)> = if choke {
        vec![
            ("1", 0.15, 1.0),
            ("2", 0.85, 1.0),
            ("3", 0.85, 0.0),
            ("4", 0.15, 0.0),
        ]
    } else {
        vec![
            ("1", 0.12, 1.0),
            ("2", 0.5, 1.0),
            ("3", 0.88, 1.0),
            ("4", 0.88, 0.0),
            ("5", 0.5, 0.0),
            ("6", 0.12, 0.0),
        ]
    };
    climate(ctx, &mut r);
    let volts = *ctx.rng.pick(&[1500.0, 3000.0, 3750.0]);
    r.add(
        Tab::Spec,
        "insulation_voltage",
        GUA,
        words::ISOLATION,
        "U_{iso}",
        [Some(volts), N, N],
        "V",
    );
    let ratios = [1.0, 2.0, 2.5, 4.0, 5.0, 8.0, 10.0, 12.5, 16.0];
    let up = ctx.flip(0.3);
    let rows = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let amps = round(l / 3.0 / (1.0 + i as f64 * 0.5), 2);
            let of = [
                *v,
                amps,
                round(0.034 * (i + 1) as f64, 3),
                round(if choke { v * 9.0 } else { v * 0.02 }, 1),
            ];
            let mut cells: Vec<String> = of.iter().map(|x| show(ctx, *x)).collect();
            if !choke {
                let n = show(ctx, ratios[i]);
                cells.push(if up { format!("1:{n}") } else { format!("{n}:1") });
            }
            let code = three(v * if choke { 1000.0 } else { 1.0 });
            (code, cells)
        })
        .collect();
    let numbers: Vec<String> = feet.iter().map(|x| x.0.to_owned()).collect();
    let wiring =
        json!({"kind": "wiring-coils", "feet": numbers, "mark": "page:pin:0", "cap": ctx.t(&words::CIRCUIT)});
    let circuit = Group::new(Slot::Pins, ctx.c(&words::PINOUT), vec![wiring]);
    let at: Vec<Value> = feet.iter().map(|(n, x, y)| json!([n, x, y])).collect();
    let mut columns = vec![
        head(
            words::INDUCTANCE,
            if choke { "mH" } else { "µH" },
            "inductance",
            NOM,
        ),
        head(words::RATED_CURRENT, "A", "rated_current", NOM),
        most(words::DCR, "Ω", "dc_resistance"),
        most(LEAK_L, "µH", "leakage_inductance"),
    ];
    if !choke {
        columns.push(Head {
            form: Form::Turns,
            ..head(TURNS, "", "turns_ratio", NOM)
        });
    }
    list(
        ctx,
        List {
            class: "transformer",
            title: if choke {
                w(
                    "Common Mode Choke",
                    "共模电感",
                    "コモンモードチョークコイル",
                    "Stromkompensierte Drossel",
                )
            } else {
                w(
                    "Flyback Transformer",
                    "反激式变压器",
                    "フライバックトランス",
                    "Sperrwandlertransformator",
                )
            },
            drawing: "body",
            g: json!({"l": l, "w": width, "h": h, "t": 3.5, "feet": at, "round": false}),
            dims: vec![
                fixed("L", "body_length", l, 0.5),
                fixed("W", "body_width", width, 0.5),
                fixed("H", "height", h, 0.5),
                fixed("T", "lead_length", 3.5, 0.5),
                exact("P", "other", round(l * 0.7, 2)),
                exact("Q", "other", round(width * 0.7, 2)),
            ],
            pins: bare(&numbers),
            printed: String::new(),
            columns,
            rows,
            target,
            code: words::INDUCTANCE,
            tolerance: None,
            limits: r,
            groups: vec![circuit],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_written_as_three_figures() {
        for (v, s) in [
            (0.22, "R22"),
            (4.7, "4R7"),
            (10.0, "100"),
            (470.0, "471"),
            (22000.0, "223"),
        ] {
            assert_eq!(three(v), s);
        }
    }
}
