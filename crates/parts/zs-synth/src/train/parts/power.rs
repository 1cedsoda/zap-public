//! Power semiconductors in leaded packages: IGBTs, thyristors, wide-bandgap transistors, junction FETs, modules.

use super::*;

const fn w(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}

const GATE_EMITTER: T = w(
    "Gate-emitter voltage",
    "栅极-发射极电压",
    "ゲート・エミッタ間電圧",
    "Gate-Emitter-Spannung",
);
const SATURATION: T = w(
    "Collector-emitter saturation voltage",
    "集电极-发射极饱和电压",
    "コレクタ・エミッタ間飽和電圧",
    "Kollektor-Emitter-Sättigungsspannung",
);
const OFF_STATE: T = w(
    "Repetitive peak off-state voltage",
    "断态重复峰值电压",
    "繰り返しピークオフ電圧",
    "Periodische Spitzensperrspannung",
);
const ON_CURRENT: T = w(
    "RMS on-state current",
    "通态方均根电流",
    "実効オン電流",
    "Effektiver Durchlassstrom",
);
const TRIGGER: T = w(
    "Gate trigger current",
    "门极触发电流",
    "ゲートトリガ電流",
    "Zündstrom",
);
const HOLDING: T = w("Holding current", "维持电流", "保持電流", "Haltestrom");
const IDSS: T = w(
    "Zero-gate-voltage drain current",
    "零栅压漏极电流",
    "ドレイン飽和電流",
    "Drain-Sättigungsstrom",
);
const PINCH: T = w(
    "Gate-source cut-off voltage",
    "栅源截止电压",
    "ゲート・ソース間遮断電圧",
    "Gate-Source-Abschnürspannung",
);
const GATE_DRAIN: T = w(
    "Gate-drain voltage",
    "栅漏电压",
    "ゲート・ドレイン間電圧",
    "Gate-Drain-Spannung",
);

const IGBT: T = w(
    "Trench-Gate IGBT with Diode",
    "带二极管的沟槽栅IGBT",
    "ダイオード内蔵トレンチゲートIGBT",
    "Trench-Gate-IGBT mit Diode",
);
const TRIAC: T = w("Triac", "双向晶闸管", "トライアック", "Triac");
const THYRISTOR: T = w(
    "Silicon Controlled Rectifier",
    "单向晶闸管",
    "サイリスタ",
    "Thyristor",
);
const SIC: T = w(
    "Silicon Carbide MOSFET",
    "碳化硅MOSFET",
    "SiC MOSFET",
    "Siliziumkarbid-MOSFET",
);
const JFET: T = w(
    "N-Channel Junction FET",
    "N沟道结型场效应管",
    "Nチャネル接合形FET",
    "N-Kanal-Sperrschicht-FET",
);

type Body = (&'static str, f64, f64, f64, f64, f64, f64);
/// Name, width, height of the body, thickness, pitch, lead width, lead length.
const BODIES: [Body; 4] = [
    ("TO-220", 10.1, 15.3, 4.5, 2.54, 0.8, 13.2),
    ("TO-220F", 10.2, 15.8, 4.6, 2.54, 0.75, 13.0),
    ("TO-247", 15.9, 20.9, 5.0, 5.45, 1.2, 20.0),
    ("TO-92", 4.6, 4.6, 3.6, 1.27, 0.45, 13.5),
];

fn leaded(ctx: &mut Ctx, b: &Body) -> Package {
    let rng = &mut ctx.rng;
    let mut d = vec![
        around(rng, "E", "body_width", b.1, 0.2),
        around(rng, "D", "body_length", b.2, 0.25),
        around(rng, "A", "height", b.3, 0.15),
        exact("e", "pitch", b.4),
        around(rng, "b", "lead_width", b.5, 0.08),
        around(rng, "L", "lead_length", b.6, 0.4),
    ];
    if b.0 != "TO-92" {
        // A hole for the screw is no dimension the guideline has a name for.
        d.push(around(rng, "Q", "other", 3.6, 0.1));
    }
    lettered(ctx, &mut d);
    let mut p = free(b.0, 3, (b.1, b.2), d);
    p.pitch = b.4;
    p
}

/// A leaded part: the drawing carries the terminal numbers, a table or the drawing itself their names.
fn standing(ctx: &mut Ctx, class: &'static str, t: T, body: &Body, names: &[&str; 3], r: Rows) -> Made {
    let p = leaded(ctx, body);
    let letters = ctx.flip(0.7);
    let hole = body.0 != "TO-92";
    let mut out = outline(ctx, "leaded", &p, json!({"hole": hole}), letters);
    out.items[0]["mark"] = "page:dim:0|pin:0".into();
    let pins: Vec<Pin> = plain_pins(names)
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
        class,
    };
    let form = if ctx.flip(0.5) { Pins::Flat } else { Pins::Prose };
    let items = super::super::tables::pins(ctx, &list, &[0], form, None, false);
    let g = Group::new(Slot::Pins, ctx.c(&words::PINOUT), items);
    let vs = vec![Variant { package: p, pins }];
    whole(ctx, class, t, vs, r, vec![out, g])
}

fn power(ctx: &mut Ctx, r: &mut Rows, watts: &[f64]) {
    let p = *ctx.rng.pick(watts);
    r.add(
        Tab::Abs,
        "power_dissipation",
        ABS,
        words::DISSIPATION,
        "P_{tot}",
        [N, N, Some(p)],
        "W",
    )
    .conditions
    .push(at("T_{C}", 25.0, "°C"));
    junction(ctx, r);
    storage(ctx, r, Tab::Abs);
}

pub fn igbt_thyristor(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let tc = |v| at("T_{C}", v, "°C");
    let big = &BODIES[*ctx.rng.pick(&[0, 1, 2, 2])];
    match ctx.rng.below(4) {
        0 => {
            let (v, i) = (
                *ctx.rng.pick(&[620.0, 670.0, 1180.0, 1330.0]),
                *ctx.rng.pick(&[15.0, 25.0, 35.0, 55.0]),
            );
            r.add(
                Tab::Abs,
                "collector_emitter_voltage",
                ABS,
                words::COLLECTOR_EMITTER,
                "V_{CES}",
                [N, N, Some(v)],
                "V",
            );
            r.add(
                Tab::Abs,
                "gate_emitter_voltage",
                ABS,
                GATE_EMITTER,
                "V_{GES}",
                [N, N, Some(20.0)],
                "V",
            )
            .both = true;
            for (t, k) in [(25.0, 2.0), (100.0, 1.0)] {
                r.add(
                    Tab::Abs,
                    "collector_current",
                    ABS,
                    words::COLLECTOR,
                    "I_{C}",
                    [N, N, Some(i * k)],
                    "A",
                )
                .conditions
                .push(tc(t));
            }
            r.add(
                Tab::Char,
                "saturation_voltage",
                GUA,
                SATURATION,
                "V_{CE(sat)}",
                [N, Some(1.65), Some(2.1)],
                "V",
            )
            .conditions
            .push(at("I_{C}", i, "A"));
            power(ctx, &mut r, &[95.0, 165.0, 235.0, 310.0]);
            standing(ctx, "igbt", IGBT, big, &["Gate", "Collector", "Emitter"], r)
        }
        1 => {
            let v = *ctx.rng.pick(&[670.0, 880.0, 1250.0]);
            let i = *ctx.rng.pick(&[24.0, 37.0, 58.0]);
            r.add(
                Tab::Abs,
                "drain_source_voltage",
                ABS,
                words::DRAIN_SOURCE,
                "V_{DS}",
                [N, N, Some(v)],
                "V",
            );
            r.add(
                Tab::Abs,
                "gate_source_voltage",
                ABS,
                words::GATE_SOURCE,
                "V_{GS}",
                [Some(-8.0), N, Some(22.0)],
                "V",
            );
            for (t, k) in [(25.0, 1.0), (100.0, 0.7)] {
                r.add(
                    Tab::Abs,
                    "drain_current",
                    ABS,
                    words::DRAIN,
                    "I_{D}",
                    [N, N, Some(round(i * k, 1))],
                    "A",
                )
                .conditions
                .push(tc(t));
            }
            let ron = ctx.rng.range(22, 160) as f64;
            r.add(
                Tab::Char,
                "on_resistance",
                GUA,
                words::ON_RESISTANCE,
                "R_{DS(on)}",
                [N, Some(ron), Some((ron * 1.3).round())],
                "mΩ",
            )
            .conditions
            .extend([at("V_{GS}", 18.0, "V"), at("I_{D}", round(i * 0.5, 1), "A")]);
            power(ctx, &mut r, &[110.0, 185.0, 260.0]);
            standing(ctx, "mosfet", SIC, &BODIES[2], &["Gate", "Drain", "Source"], r)
        }
        kind => {
            let triac = kind == 2;
            let v = *ctx.rng.pick(&[420.0, 630.0, 820.0]);
            let i = *ctx.rng.pick(&[4.5, 9.0, 13.0, 17.0, 26.0]);
            r.add(
                Tab::Abs,
                "off_state_voltage",
                ABS,
                OFF_STATE,
                "V_{DRM}, V_{RRM}",
                [N, N, Some(v)],
                "V",
            );
            r.add(
                Tab::Abs,
                "on_state_current",
                ABS,
                ON_CURRENT,
                "I_{T(RMS)}",
                [N, N, Some(i)],
                "A",
            )
            .conditions
            .push(tc(95.0));
            r.add(
                Tab::Abs,
                "surge_current",
                ABS,
                words::SURGE,
                "I_{TSM}",
                [N, N, Some((i * 9.0).round())],
                "A",
            )
            .conditions
            .push(at("t_{p}", 10.0, "ms"));
            junction(ctx, &mut r);
            storage(ctx, &mut r, Tab::Abs);
            r.add(
                Tab::Char,
                "gate_trigger_current",
                GUA,
                TRIGGER,
                "I_{GT}",
                [N, N, Some(*ctx.rng.pick(&[5.0, 10.0, 35.0]))],
                "mA",
            );
            r.add(
                Tab::Char,
                "holding_current",
                GUA,
                HOLDING,
                "I_{H}",
                [N, N, Some(45.0)],
                "mA",
            );
            let names = if triac {
                ["MT1", "MT2", "Gate"]
            } else {
                ["Cathode", "Anode", "Gate"]
            };
            let small = i < 5.0 && ctx.flip(0.5);
            let body = if small {
                &BODIES[3]
            } else {
                &BODIES[ctx.rng.below(2)]
            };
            standing(
                ctx,
                "thyristor",
                if triac { TRIAC } else { THYRISTOR },
                body,
                &names,
                r,
            )
        }
    }
}

pub fn jfet(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let v = *ctx.rng.pick(&[23.0, 28.0, 38.0]);
    r.add(
        Tab::Abs,
        "drain_source_voltage",
        ABS,
        words::DRAIN_SOURCE,
        "V_{DS}",
        [N, N, Some(v)],
        "V",
    );
    r.add(
        Tab::Abs,
        "gate_source_voltage",
        ABS,
        words::GATE_SOURCE,
        "V_{GS}",
        [N, N, Some(-v)],
        "V",
    );
    r.add(Tab::Abs, "", ABS, GATE_DRAIN, "V_{GD}", [N, N, Some(-v)], "V");
    let p = ctx.rng.range(20, 62) as f64 * 10.0;
    r.add(
        Tab::Abs,
        "power_dissipation",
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
    let lo = ctx.rng.range(1, 9) as f64;
    r.add(
        Tab::Char,
        "zero_gate_drain_current",
        GUA,
        IDSS,
        "I_{DSS}",
        [Some(lo), N, Some(lo * 4.0)],
        "mA",
    );
    r.add(
        Tab::Char,
        "cutoff_voltage",
        GUA,
        PINCH,
        "V_{GS(off)}",
        [Some(-5.5), N, Some(-0.6)],
        "V",
    );
    let names = if ctx.flip(0.5) {
        ["Drain", "Source", "Gate"]
    } else {
        ["Drain", "Gate", "Source"]
    };
    standing(ctx, "jfet", JFET, &BODIES[3], &names, r)
}
