//! Parts one mounts: with terminals and a housing (trimmers, sockets, buzzers, motors, holders, modules), and without
//! any (screws, spacers, inserts, heatsinks, shields, enclosures).

use super::data::{Line, mechanics, rated};
use super::*;

pub(super) const fn w(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}

const MATERIAL: T = w("Material", "材料", "材質", "Werkstoff");
const HOUSING: T = w("Housing", "外壳材料", "ハウジング材質", "Gehäusewerkstoff");
const FINISH: T = w("Surface", "表面处理", "表面処理", "Oberfläche");
const CONTACT_FINISH: T = w("Contact material", "触点材料", "接点材質", "Kontaktwerkstoff");
const FLAME: T = w("Flammability", "阻燃等级", "難燃性", "Brennbarkeitsklasse");
const COLOUR: T = w("Colour", "颜色", "色", "Farbe");
const MASS: T = w("Weight", "重量", "質量", "Gewicht");
const CYCLES: T = w("Mating cycles", "插拔次数", "挿抜回数", "Steckzyklen");
const INSERTION: T = w("Insertion force", "插入力", "挿入力", "Steckkraft");
const WITHDRAWAL: T = w("Withdrawal force", "拔出力", "抜去力", "Ziehkraft");
const TORQUE: T = w("Operating torque", "转动力矩", "回転トルク", "Betätigungsmoment");
const TIGHTENING: T = w("Tightening torque", "拧紧力矩", "締付トルク", "Anzugsdrehmoment");
const ANGLE: T = w("Rotation angle", "旋转角度", "回転角度", "Drehwinkel");
const FITS: T = w("Fits", "适用规格", "適合品", "Passend für");
const PANEL: T = w("Panel thickness", "面板厚度", "パネル厚", "Frontplattenstärke");
const HOLE: T = w("Mounting hole", "安装孔径", "取付穴径", "Montagebohrung");
const DRIVE: T = w("Drive", "槽型", "駆動部", "Antrieb");
const THREAD: T = w("Thread", "螺纹", "ねじ", "Gewinde");
const LENGTH: T = w("Length", "长度", "長さ", "Länge");
const WIDTH: T = w("Width", "宽度", "幅", "Breite");
const HEIGHT: T = w("Height", "高度", "高さ", "Höhe");
const FLATS: T = w("Width across flats", "对边宽度", "二面幅", "Schlüsselweite");
const HEAD_D: T = w("Head diameter", "头部直径", "頭部径", "Kopfdurchmesser");
const OUTER: T = w("Outer diameter", "外径", "外径", "Außendurchmesser");
const THICKNESS: T = w("Thickness", "厚度", "板厚", "Dicke");
const THERMAL: T = w("Thermal resistance", "热阻", "熱抵抗", "Wärmewiderstand");
const PRESSURE: T = w("Sound pressure level", "声压级", "音圧レベル", "Schalldruckpegel");
const RESONANCE: T = w("Resonant frequency", "谐振频率", "共振周波数", "Resonanzfrequenz");
const SPEED: T = w("No-load speed", "空载转速", "無負荷回転数", "Leerlaufdrehzahl");
const NO_LOAD: T = w("No-load current", "空载电流", "無負荷電流", "Leerlaufstrom");
const STALL: T = w("Stall torque", "堵转转矩", "停動トルク", "Anhaltemoment");
const SNR: T = w(
    "Signal-to-noise ratio",
    "信噪比",
    "S/N比",
    "Signal-Rausch-Verhältnis",
);
const SENSITIVITY: T = w("Sensitivity", "灵敏度", "感度", "Empfindlichkeit");
const GAIN: T = w("Peak gain", "峰值增益", "ピーク利得", "Gewinn");
const BAND: T = w("Frequency range", "频率范围", "周波数範囲", "Frequenzbereich");
const LOSS: T = w("Insertion loss", "插入损耗", "挿入損失", "Einfügedämpfung");
const POWER_IN: T = w("Input power", "输入功率", "入力電力", "Eingangsleistung");
const IMPEDANCE: T = w("Impedance", "阻抗", "インピーダンス", "Impedanz");

pub(super) fn line(t: T, quantity: &'static str, text: impl Into<String>) -> Line {
    (t, quantity, c(text), None)
}

pub(super) fn pick(ctx: &mut Ctx, of: &[&'static str]) -> &'static str {
    ctx.rng.pick(of)
}

// --- With terminals ---------------------------------------------------------------------------------------------------

pub(super) struct Mounted {
    pub class: &'static str,
    pub title: T,
    pub drawing: &'static str,
    pub body: (f64, f64, f64),
    pub tail: f64,
    pub feet: Vec<(String, f64, f64)>,
    /// Empty names where the sheet prints numbers only.
    pub names: Vec<String>,
    pub round: bool,
    pub rows: Rows,
    pub lines: Vec<Line>,
    /// Code, what it means, printed value.
    pub code: (String, T, String),
}

/// Terminals in one row or two, numbered around the body.
pub(super) fn around_body(n: usize, two: bool) -> Vec<(String, f64, f64)> {
    let low = if two { n.div_ceil(2) } else { n };
    let at = |i: usize, k: usize| {
        if k == 1 {
            0.5
        } else {
            0.1 + 0.8 * i as f64 / (k - 1) as f64
        }
    };
    (0..n)
        .map(|i| {
            let (x, y) = if i < low {
                (at(i, low), 1.0)
            } else {
                (at(n - 1 - i, n - low), 0.0)
            };
            ((i + 1).to_string(), x, y)
        })
        .collect()
}

const ALTERNATE: T = w("Alternate function", "复用功能", "兼用機能", "Alternativfunktion");

/// What the free pins of a wireless module do besides, by their number.
fn twofold(mut s: Signal) -> Signal {
    const OTHER: [&str; 12] = [
        "ADC1_CH0", "ADC1_CH1", "I2C_SDA", "I2C_SCL", "SPI_CLK", "SPI_MOSI", "SPI_MISO", "SPI_CS", "U1_TXD",
        "U1_RXD", "PWM0", "PWM1",
    ];
    let n = s.name.strip_prefix("IO").and_then(|n| n.parse::<usize>().ok());
    if let Some(o) = n.and_then(|n| OTHER.get(n)) {
        s.alts = vec![(*o).to_owned()];
    }
    s
}
/// What only some of these parts have.
#[derive(Default)]
pub(super) struct With {
    /// Drawn on the top: `digit`, `dip`, or nothing.
    pub face: &'static str,
    /// The drawing of the contacts and what it says.
    pub circuit: Option<(Value, Contacts)>,
}

fn mounted(ctx: &mut Ctx, m: Mounted) -> Made {
    mounted_with(ctx, m, With::default())
}

pub(super) fn mounted_with(ctx: &mut Ctx, m: Mounted, with: With) -> Made {
    let (l, b, h) = m.body;
    let fixed = |key, meaning, v: f64, t: f64| span(key, meaning, v - t, v, v + t);
    let low: Vec<f64> = m.feet.iter().filter(|x| x.2 == 1.0).map(|x| x.1).collect();
    let mut d = vec![
        fixed("L", "body_length", l, 0.3),
        fixed("W", "body_width", b, 0.3),
        fixed("H", "height", h, 0.3),
        fixed("T", "lead_length", m.tail, 0.3),
        exact("P", "other", round((low[low.len() - 1] - low[0]) * l, 2)),
    ];
    if m.feet.iter().any(|x| x.2 == 0.0) {
        d.push(exact("Q", "other", round(b * 0.78, 2)));
    }
    lettered(ctx, &mut d);
    let p = free("", m.feet.len() as u32, (l, b), d);
    let at: Vec<Value> = m.feet.iter().map(|(n, x, y)| json!([n, x, y])).collect();
    let letters = m.drawing == "castell" || ctx.flip(0.4);
    let g = json!({"l": l, "w": b, "h": h, "t": m.tail, "feet": at, "round": m.round, "face": with.face});
    let mut out = outline(ctx, m.drawing, &p, g, letters);
    out.items[0]["mark"] = "page:dim:0|pin:0".into();
    let mut groups = vec![out];
    let numbers: Vec<String> = m.feet.iter().map(|x| x.0.clone()).collect();
    let pins: Vec<Pin> = if m.names.is_empty() {
        bare(&numbers)
    } else {
        let names: Vec<&str> = m.names.iter().map(String::as_str).collect();
        numbers
            .iter()
            .zip(plain_pins(&names))
            .map(|(n, signal)| (n, twofold(signal)))
            .map(|(n, signal)| Pin {
                number: n.clone(),
                signal,
            })
            .collect()
    };
    if !m.names.is_empty() {
        let list = Part {
            number: String::new(),
            title: String::new(),
            variants: vec![Variant {
                package: p.clone(),
                pins: pins.clone(),
            }],
            ratings: vec![],
            orders: vec![],
            class: m.class,
        };
        let form = if pins.len() > 24 {
            Pins::Sets(3)
        } else {
            *ctx.rng.pick(&[Pins::Flat, Pins::Prose])
        };
        let more = pins.iter().any(|x| !x.signal.alts.is_empty());
        let items = if more && ctx.flip(0.7) {
            let ctx = &*ctx;
            let other = |s: &Signal| Some(("alt0", s.alts.first()?.clone()));
            let mut head = ctx.c(&ALTERNATE);
            head["p"][0]["f"] = "head:alt0".into();
            let beside = [Beside { head, of: &other }];
            vec![banked(ctx, &list, 2, &beside)]
        } else {
            super::super::tables::pins(ctx, &list, &[0], form, None, false)
        };
        groups.push(Group::new(Slot::Pins, ctx.c(&words::PINOUT), items));
    }
    let mut more = More::default();
    if let Some((drawing, contacts)) = with.circuit {
        groups.push(Group::new(Slot::Pins, ctx.c(&words::PINOUT), vec![drawing]));
        more.contacts = Some(contacts);
    }
    if !m.lines.is_empty() {
        let (g, facts) = mechanics(ctx, m.lines);
        groups.push(g);
        more.mechanical = facts;
    }
    let series = format!("{}{}", &ctx.maker.prefix[..2], ctx.rng.range(102, 978));
    let (tape, tapes, _) = if m.drawing == "castell" {
        packed(ctx, ["T", "R", "B"])
    } else {
        let of = [words::PACKINGS[3], words::PACKINGS[2], words::PACKINGS[4]];
        packed_in(ctx, ["Y", "U", "B"], of)
    };
    let (code, means, text) = m.code;
    let number = format!("{series}-{code}{tape}");
    let (k, codes) = key(
        ctx,
        &number,
        vec![
            segment(
                &series,
                words::SERIES,
                vec![(series.clone(), ctx.cell("", &m.title))],
            ),
            segment(&code, means, vec![(code.clone(), c(text))]),
            segment(&tape, words::PACKING, tapes),
        ],
    );
    groups.push(k);
    more.codes = codes;
    own(Own {
        class: m.class,
        title: m.title,
        package: p,
        pins,
        number,
        rows: m.rows,
        more,
        groups,
    })
}

pub(super) fn nominal(
    r: &mut Rows,
    quantity: &'static str,
    t: T,
    symbol: &'static str,
    v: f64,
    unit: &'static str,
) {
    r.add(Tab::Spec, quantity, "nominal", t, symbol, [N, Some(v), N], unit);
}

fn typical(r: &mut Rows, quantity: &'static str, t: T, symbol: &'static str, v: f64, unit: &'static str) {
    r.add(Tab::Spec, quantity, "typical", t, symbol, [N, Some(v), N], unit);
}

pub(super) fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

pub fn trimmer(ctx: &mut Ctx) -> Made {
    let turns = ctx.flip(0.5);
    let mut r = Rows::default();
    let (code, ohms) = *ctx.rng.pick(&[
        ("101", "100 Ω"),
        ("501", "500 Ω"),
        ("102", "1 kΩ"),
        ("502", "5 kΩ"),
        ("103", "10 kΩ"),
        ("503", "50 kΩ"),
        ("104", "100 kΩ"),
    ]);
    let Amount::Range {
        nom: Some(v), unit, ..
    } = Amount::read(ohms)
    else {
        unreachable!("{ohms} is a number")
    };
    nominal(
        &mut r,
        "resistance",
        words::RESISTANCE,
        "R",
        v,
        if unit == "Ω" { "Ω" } else { "kΩ" },
    );
    let watts = *ctx.rng.pick(&[0.1, 0.25, 0.5]);
    r.add(
        Tab::Spec,
        "power_dissipation",
        ABS,
        words::RATED_POWER,
        "P_{70}",
        [N, N, Some(watts)],
        "W",
    );
    r.add(
        Tab::Spec,
        "working_voltage",
        REC,
        words::MAX_WORKING,
        "U_{max}",
        [N, N, Some(200.0)],
        "V",
    );
    ambient(ctx, &mut r, Tab::Spec);
    let force = pick(ctx, &["20 mN·m", "35 mN·m", "5 mN·m"]);
    let angle = pick(ctx, &["270 °", "260 °", "300 °"]);
    let names = if ctx.flip(0.6) {
        owned(&["CCW", "Wiper", "CW"])
    } else {
        vec![]
    };
    let mut lines = vec![
        line(TORQUE, "operating_torque", force),
        line(HOUSING, "material", pick(ctx, &["PBT", "PA66", "LCP"])),
        line(FLAME, "flammability", "UL 94 V-0"),
    ];
    if !turns {
        lines.push(line(ANGLE, "rotation_angle", angle));
    }
    mounted(
        ctx,
        Mounted {
            class: "resistor",
            title: if turns {
                w(
                    "Multi-Turn Trimmer",
                    "多圈微调电位器",
                    "多回転トリマ",
                    "Mehrgang-Trimmer",
                )
            } else {
                w(
                    "Single-Turn Trimmer",
                    "单圈微调电位器",
                    "単回転トリマ",
                    "Eingang-Trimmer",
                )
            },
            drawing: "body",
            body: if turns { (9.5, 4.8, 10.0) } else { (6.8, 6.6, 4.9) },
            tail: 3.2,
            feet: around_body(3, false),
            names,
            round: !turns,
            rows: r,
            lines,
            code: (code.into(), catalogue::VALUE_R, ohms.into()),
        },
    )
}

pub fn sounder(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    match ctx.rng.below(4) {
        0 | 1 => {
            let piezo = ctx.flip(0.5);
            let volts = *ctx.rng.pick(&[3.0, 5.0, 12.0]);
            let khz = *ctx.rng.pick(&[2.3, 2.7, 4.0]);
            nominal(&mut r, "rated_voltage", words::RATED_VOLTAGE, "U_{N}", volts, "V");
            r.add(
                Tab::Spec,
                "supply_voltage",
                REC,
                words::SUPPLY,
                "U",
                [Some(round(volts * 0.6, 1)), N, Some(round(volts * 1.6, 1))],
                "V",
            );
            nominal(
                &mut r,
                "rated_current",
                words::RATED_CURRENT,
                "I_{N}",
                if piezo { 6.0 } else { 30.0 },
                "mA",
            );
            nominal(&mut r, "operating_frequency", RESONANCE, "f_{0}", khz, "kHz");
            r.add(
                Tab::Spec,
                "sound_pressure_level",
                GUA,
                PRESSURE,
                "SPL",
                [Some(85.0), N, N],
                "dB",
            );
            ambient(ctx, &mut r, Tab::Spec);
            storage(ctx, &mut r, Tab::Spec);
            let d = *ctx.rng.pick(&[9.6, 12.0, 14.0]);
            let lines = vec![
                line(HOUSING, "material", pick(ctx, &["PPO", "PBT", "LCP"])),
                line(COLOUR, "colour", pick(ctx, &["Black", "White"])),
                line(MASS, "mass", pick(ctx, &["1.4 g", "2.1 g", "0.8 g"])),
            ];
            mounted(
                ctx,
                Mounted {
                    class: "sounder",
                    title: if piezo {
                        w("Piezo Buzzer", "压电蜂鸣器", "圧電ブザー", "Piezo-Summer")
                    } else {
                        w(
                            "Magnetic Buzzer",
                            "电磁式蜂鸣器",
                            "電磁ブザー",
                            "Magnetischer Signalgeber",
                        )
                    },
                    drawing: "body",
                    body: (d, d, round(d * 0.7, 1)),
                    tail: 4.0,
                    feet: around_body(2, false),
                    names: owned(&["+", "−"]),
                    round: true,
                    rows: r,
                    lines,
                    code: (
                        format!("{:02.0}", volts),
                        words::RATED_VOLTAGE,
                        format!("{volts:.0} V"),
                    ),
                },
            )
        }
        2 => {
            r.add(
                Tab::Abs,
                "supply_voltage",
                ABS,
                words::SUPPLY,
                "V_{DD}",
                [Some(-0.3), N, Some(4.3)],
                "V",
            );
            r.add(
                Tab::Spec,
                "supply_voltage",
                REC,
                words::SUPPLY,
                "V_{DD}",
                [Some(1.6), N, Some(3.6)],
                "V",
            );
            r.add(
                Tab::Spec,
                "supply_current",
                GUA,
                words::QUIESCENT,
                "I_{DD}",
                [N, Some(620.0), Some(850.0)],
                "µA",
            );
            typical(&mut r, "sensitivity", SENSITIVITY, "S", -26.0, "dBFS");
            typical(
                &mut r,
                "signal_to_noise_ratio",
                SNR,
                "SNR",
                *ctx.rng.pick(&[61.0, 64.0, 67.0]),
                "dB",
            );
            ambient(ctx, &mut r, Tab::Spec);
            storage(ctx, &mut r, Tab::Abs);
            let lines = vec![
                line(MATERIAL, "material", "Brass"),
                line(FINISH, "finish", "Ni/Au"),
                line(MASS, "mass", "0.03 g"),
            ];
            mounted(
                ctx,
                Mounted {
                    class: "microphone",
                    title: w(
                        "Digital MEMS Microphone",
                        "数字硅麦克风",
                        "デジタルMEMSマイクロホン",
                        "Digitales MEMS-Mikrofon",
                    ),
                    drawing: "castell",
                    body: (3.5, 2.65, 0.98),
                    tail: 0.6,
                    feet: around_body(5, true),
                    names: owned(&["VDD", "CLK", "DATA", "LR", "GND"]),
                    round: false,
                    rows: r,
                    lines,
                    code: ("26".into(), SENSITIVITY, "26 dB".into()),
                },
            )
        }
        _ => {
            let volts = *ctx.rng.pick(&[3.0, 6.0, 12.0, 24.0]);
            nominal(&mut r, "rated_voltage", words::RATED_VOLTAGE, "U_{N}", volts, "V");
            nominal(
                &mut r,
                "no_load_speed",
                SPEED,
                "n_{0}",
                ctx.rng.range(28, 98) as f64 * 100.0,
                "rpm",
            );
            nominal(&mut r, "no_load_current", NO_LOAD, "I_{0}", 45.0, "mA");
            nominal(
                &mut r,
                "rated_current",
                words::RATED_CURRENT,
                "I_{N}",
                280.0,
                "mA",
            );
            nominal(
                &mut r,
                "stall_torque",
                STALL,
                "M_{H}",
                *ctx.rng.pick(&[4.5, 9.0, 16.0]),
                "mN·m",
            );
            ambient(ctx, &mut r, Tab::Spec);
            let lines = vec![
                line(MASS, "mass", pick(ctx, &["28 g", "42 g", "55 g"])),
                line(HOUSING, "material", "Steel"),
            ];
            mounted(
                ctx,
                Mounted {
                    class: "motor",
                    title: w(
                        "Brushed DC Motor",
                        "有刷直流电机",
                        "ブラシ付きDCモータ",
                        "Bürstenbehafteter Gleichstrommotor",
                    ),
                    drawing: "body",
                    body: (24.4, 24.4, 30.8),
                    tail: 4.6,
                    feet: around_body(2, false),
                    names: owned(&["+", "−"]),
                    round: true,
                    rows: r,
                    lines,
                    code: (
                        format!("{volts:02.0}"),
                        words::RATED_VOLTAGE,
                        format!("{volts:.0} V"),
                    ),
                },
            )
        }
    }
}

pub fn holder(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let fuse = ctx.flip(0.5);
    let (fits, volts, amps, body): (&str, f64, f64, (f64, f64, f64)) = if fuse {
        *ctx.rng.pick(&[
            ("5x20", 250.0, 6.3, (22.6, 9.6, 11.2)),
            ("6.3x32", 500.0, 16.0, (36.0, 12.0, 14.5)),
        ])
    } else {
        *ctx.rng.pick(&[
            ("CR2032", 30.0, 1.0, (23.6, 20.4, 5.6)),
            ("18650", 60.0, 5.0, (77.7, 20.6, 15.0)),
            ("AA", 30.0, 2.0, (58.0, 16.9, 14.8)),
            ("CR1220", 30.0, 1.0, (15.9, 13.4, 3.9)),
        ])
    };
    nominal(&mut r, "rated_voltage", words::RATED_VOLTAGE, "U_{N}", volts, "V");
    nominal(&mut r, "rated_current", words::RATED_CURRENT, "I_{N}", amps, "A");
    r.add(
        Tab::Spec,
        "contact_resistance",
        GUA,
        words::CONTACT_RESISTANCE,
        "R_{C}",
        [N, N, Some(30.0)],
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
    ambient(ctx, &mut r, Tab::Spec);
    let lines = vec![
        line(FITS, "fits", fits),
        line(HOUSING, "material", pick(ctx, &["PA66", "PBT", "LCP"])),
        line(
            CONTACT_FINISH,
            "contact_material",
            pick(ctx, &["Phosphor bronze", "Stainless steel", "Brass"]),
        ),
        line(
            FINISH,
            "finish",
            pick(ctx, &["Tin plated", "Nickel plated", "Gold plated"]),
        ),
        line(FLAME, "flammability", "UL 94 V-0"),
        line(MASS, "mass", pick(ctx, &["1.6 g", "3.4 g", "7.8 g"])),
    ];
    mounted(
        ctx,
        Mounted {
            class: "holder",
            title: if fuse {
                w(
                    "Fuse Holder for Board Mounting",
                    "板装保险丝座",
                    "基板用ヒューズホルダ",
                    "Sicherungshalter für Leiterplatten",
                )
            } else {
                w("Battery Holder", "电池座", "電池ホルダ", "Batteriehalter")
            },
            drawing: "body",
            body,
            tail: 3.4,
            feet: around_body(2, false),
            names: if fuse { vec![] } else { owned(&["+", "−"]) },
            round: false,
            rows: r,
            lines,
            code: (fits.replace(['x', '.'], ""), FITS, fits.into()),
        },
    )
}

pub fn socket(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    type Socket = (
        T,
        &'static [&'static str],
        (f64, f64, f64),
        f64,
        f64,
        &'static str,
    );
    let of: [Socket; 5] = [
        (
            w(
                "USB Type-C Receptacle",
                "USB Type-C插座",
                "USB Type-Cレセプタクル",
                "USB-Typ-C-Buchse",
            ),
            &[
                "GND", "VBUS", "CC1", "D+", "D−", "SBU1", "SBU2", "CC2", "VBUS", "GND",
            ],
            (8.94, 7.35, 3.26),
            20.0,
            5.0,
            "10000",
        ),
        (
            w(
                "Modular Jack 8P8C",
                "8P8C模块化插座",
                "8P8Cモジュラジャック",
                "Modularbuchse 8P8C",
            ),
            &["TD+", "TD−", "RD+", "CT1", "CT2", "RD−", "NC", "GND"],
            (21.3, 16.0, 13.4),
            125.0,
            1.5,
            "750",
        ),
        (
            w(
                "DC Power Jack",
                "直流电源插座",
                "DC電源ジャック",
                "Hohlstecker-Buchse",
            ),
            &["Centre", "Sleeve", "Switch"],
            (14.4, 9.0, 11.0),
            24.0,
            5.0,
            "5000",
        ),
        (
            w(
                "Audio Jack 3.5 mm",
                "3.5 mm音频插座",
                "3.5 mmオーディオジャック",
                "Klinkenbuchse 3,5 mm",
            ),
            &["Sleeve", "Tip", "Ring 1", "Ring 2"],
            (12.1, 6.5, 5.0),
            20.0,
            0.5,
            "5000",
        ),
        (
            w(
                "Memory Card Socket",
                "存储卡座",
                "メモリカードソケット",
                "Speicherkartenhalter",
            ),
            &["DAT2", "CD/DAT3", "CMD", "VDD", "CLK", "VSS", "DAT0", "DAT1"],
            (14.7, 14.5, 1.85),
            30.0,
            0.5,
            "5000",
        ),
    ];
    let (title, names, body, volts, amps, cycles) = *ctx.rng.pick(&of);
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
        [N, N, Some(40.0)],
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
        [Some(*ctx.rng.pick(&[100.0, 250.0, 500.0])), N, N],
        "V",
    );
    ambient(ctx, &mut r, Tab::Spec);
    let mut lines = vec![
        line(CYCLES, "mating_cycles", cycles),
        line(HOUSING, "material", pick(ctx, &["LCP", "PA9T", "PBT"])),
        line(
            CONTACT_FINISH,
            "contact_material",
            pick(ctx, &["Copper alloy", "Phosphor bronze"]),
        ),
        line(
            FINISH,
            "finish",
            pick(ctx, &["Gold flash", "Gold plated", "Tin plated"]),
        ),
        line(FLAME, "flammability", "UL 94 V-0"),
        (
            INSERTION,
            "insertion_force",
            c(format!("max. {}", pick(ctx, &["20 N", "25 N", "35 N"]))),
            Some(GUA),
        ),
        (
            WITHDRAWAL,
            "withdrawal_force",
            c(format!("min. {}", pick(ctx, &["3 N", "6 N", "8 N"]))),
            Some(GUA),
        ),
    ];
    ctx.rng.shuffle(&mut lines);
    let plate = *ctx.rng.pick(&[("G", "Gold"), ("S", "Tin")]);
    mounted(
        ctx,
        Mounted {
            class: "plug_connector",
            title,
            drawing: "body",
            body,
            tail: 2.4,
            feet: around_body(names.len(), names.len() > 8),
            names: owned(names),
            round: false,
            rows: r,
            lines,
            code: (plate.0.into(), FINISH, plate.1.into()),
        },
    )
}

pub fn power_module(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let bridge = ctx.flip(0.4);
    let volts = *ctx.rng.pick(&[650.0, 1200.0, 1700.0]);
    let amps = *ctx.rng.pick(&[25.0, 50.0, 75.0, 100.0]);
    if bridge {
        r.add(
            Tab::Abs,
            "reverse_voltage",
            ABS,
            words::REVERSE,
            "V_{RRM}",
            [N, N, Some(volts)],
            "V",
        );
        r.add(
            Tab::Abs,
            "forward_current",
            ABS,
            words::FORWARD,
            "I_{F(AV)}",
            [N, N, Some(amps)],
            "A",
        )
        .conditions
        .push(at("T_{C}", 100.0, "°C"));
        r.add(
            Tab::Abs,
            "surge_current",
            ABS,
            words::SURGE,
            "I_{FSM}",
            [N, N, Some(amps * 11.0)],
            "A",
        )
        .conditions
        .push(at("t_{p}", 10.0, "ms"));
        r.add(
            Tab::Char,
            "forward_voltage",
            GUA,
            words::FORWARD_VOLTAGE,
            "V_{F}",
            [N, Some(1.05), Some(1.35)],
            "V",
        )
        .conditions
        .push(at("I_{F}", amps, "A"));
    } else {
        r.add(
            Tab::Abs,
            "collector_emitter_voltage",
            ABS,
            words::COLLECTOR_EMITTER,
            "V_{CES}",
            [N, N, Some(volts)],
            "V",
        );
        r.add(
            Tab::Abs,
            "collector_current",
            ABS,
            words::COLLECTOR,
            "I_{C}",
            [N, N, Some(amps)],
            "A",
        )
        .conditions
        .push(at("T_{C}", 80.0, "°C"));
        r.add(
            Tab::Abs,
            "power_dissipation",
            ABS,
            words::DISSIPATION,
            "P_{tot}",
            [N, N, Some(amps * 5.2)],
            "W",
        )
        .conditions
        .push(at("T_{C}", 25.0, "°C"));
    }
    junction(ctx, &mut r);
    storage(ctx, &mut r, Tab::Abs);
    let names: &[&str] = if bridge {
        &["L1", "L2", "L3", "DC+", "DC−"]
    } else {
        &[
            "U", "V", "W", "G1", "E1", "G2", "E2", "G3", "E3", "N", "P", "G4", "E4", "G5", "E5", "G6", "E6",
            "NTC1", "NTC2", "P1",
        ]
    };
    let lines = vec![
        (
            TIGHTENING,
            "tightening_torque",
            c(format!("max. {}", pick(ctx, &["2.5 N·m", "3.5 N·m", "5 N·m"]))),
            Some(ABS),
        ),
        line(MASS, "mass", pick(ctx, &["24 g", "39 g", "160 g"])),
        line(MATERIAL, "material", pick(ctx, &["Copper", "Aluminium oxide"])),
        line(HOLE, "hole_diameter", pick(ctx, &["4.3 mm", "5.5 mm", "6.4 mm"])),
    ];
    let body = *ctx
        .rng
        .pick(&[(56.7, 48.0, 12.0), (62.8, 56.7, 16.4), (107.5, 45.0, 17.0)]);
    mounted(
        ctx,
        Mounted {
            class: if bridge { "diode" } else { "igbt" },
            title: if bridge {
                w(
                    "Three-Phase Rectifier Module",
                    "三相整流模块",
                    "3相整流モジュール",
                    "Dreiphasen-Gleichrichtermodul",
                )
            } else {
                w(
                    "Six-Pack IGBT Module",
                    "六单元IGBT模块",
                    "6素子入りIGBTモジュール",
                    "IGBT-Modul, Drehstrombrücke",
                )
            },
            drawing: "body",
            body,
            tail: 6.5,
            feet: around_body(names.len(), true),
            names: owned(names),
            round: false,
            rows: r,
            lines,
            code: (
                format!("{:03.0}", amps),
                words::RATED_CURRENT,
                format!("{amps:.0} A"),
            ),
        },
    )
}

pub fn wireless(ctx: &mut Ctx) -> Made {
    let gnss = ctx.flip(0.35);
    let mut r = Rows::default();
    r.add(
        Tab::Abs,
        "supply_voltage",
        ABS,
        words::SUPPLY,
        "V_{CC}",
        [Some(-0.3), N, Some(*ctx.rng.pick(&[3.9, 4.3]))],
        "V",
    );
    storage(ctx, &mut r, Tab::Abs);
    r.add(
        Tab::Rec,
        "supply_voltage",
        REC,
        words::SUPPLY,
        "V_{CC}",
        [Some(*ctx.rng.pick(&[1.8, 2.7, 3.0])), N, Some(3.6)],
        "V",
    );
    ambient(ctx, &mut r, Tab::Rec);
    r.add(
        Tab::Char,
        "",
        GUA,
        SENSITIVITY,
        "P_{RX}",
        [N, Some(if gnss { -163.0 } else { -97.0 }), N],
        "dBm",
    );
    r.add(
        Tab::Char,
        "",
        GUA,
        words::QUIESCENT,
        "I_{CC}",
        [N, Some(ctx.rng.range(9, 90) as f64), N],
        "mA",
    );
    let n = *ctx.rng.pick(if gnss {
        &[18_usize, 24][..]
    } else {
        &[16, 22, 28, 38]
    });
    let mut names: Vec<String> = owned(if gnss {
        &[
            "VCC",
            "GND",
            "RF_IN",
            "GND",
            "TXD",
            "RXD",
            "SDA",
            "SCL",
            "TIMEPULSE",
            "RESET_N",
            "V_BCKP",
            "VCC_RF",
            "EXTINT",
        ]
    } else {
        &[
            "VCC", "GND", "ANT", "GND", "TXD", "RXD", "EN", "BOOT", "SWDIO", "SWCLK",
        ]
    });
    let mut i = 0;
    while names.len() < n {
        names.push(if i % 6 == 5 {
            "GND".into()
        } else if gnss {
            "Reserved".into()
        } else {
            format!("IO{i}")
        });
        i += 1;
    }
    names.truncate(n);
    let by = ctx.rng.below(n);
    names.rotate_left(by);
    let lines = vec![
        line(MASS, "mass", pick(ctx, &["0.9 g", "1.6 g", "2.4 g"])),
        line(MATERIAL, "material", "FR-4"),
        line(FINISH, "finish", pick(ctx, &["ENIG", "Gold over nickel"])),
    ];
    let long = round(n as f64 / 2.0 * 1.27 + ctx.rng.between(3.0, 8.0), 1);
    let antenna = ctx.flip(0.5);
    let code = if antenna {
        ("P", "PCB antenna")
    } else {
        ("U", "Antenna connector")
    };
    let mut feet = around_body(n, true);
    // Pads of two long rows are numbered down one side and up the other: the drawing turns them itself.
    feet.iter_mut().for_each(|x| x.1 = round(x.1, 4));
    mounted(
        ctx,
        Mounted {
            class: "module",
            title: if gnss {
                w(
                    "GNSS Receiver Module",
                    "GNSS接收模块",
                    "GNSS受信モジュール",
                    "GNSS-Empfängermodul",
                )
            } else {
                w(
                    "Bluetooth Low Energy Module",
                    "低功耗蓝牙模块",
                    "Bluetooth Low Energyモジュール",
                    "Bluetooth-Low-Energy-Modul",
                )
            },
            drawing: "castell",
            body: (long, round(long * 0.68, 1), 2.4),
            tail: 0.9,
            feet,
            names,
            round: false,
            rows: r,
            lines,
            code: (
                code.0.into(),
                w("Antenna", "天线", "アンテナ", "Antenne"),
                code.1.into(),
            ),
        },
    )
}

pub fn filter(ctx: &mut Ctx) -> Made {
    let mut r = Rows::default();
    let antenna = ctx.flip(0.45);
    let (low, high, unit, name) = *ctx.rng.pick(&[
        (2400.0, 2500.0, "MHz", "2450"),
        (863.0, 870.0, "MHz", "0868"),
        (1559.0, 1606.0, "MHz", "1580"),
        (5150.0, 5850.0, "MHz", "5500"),
    ]);
    r.add(
        Tab::Spec,
        "operating_frequency",
        REC,
        BAND,
        "f",
        [Some(low), N, Some(high)],
        unit,
    );
    nominal(&mut r, "impedance", IMPEDANCE, "Z", 50.0, "Ω");
    if antenna {
        typical(&mut r, "gain", GAIN, "G", *ctx.rng.pick(&[0.5, 1.6, 2.2]), "dBi");
    } else {
        r.add(
            Tab::Spec,
            "insertion_loss",
            GUA,
            LOSS,
            "IL",
            [N, N, Some(*ctx.rng.pick(&[1.2, 1.8, 2.6]))],
            "dB",
        );
    }
    r.add(
        Tab::Spec,
        "power_dissipation",
        ABS,
        POWER_IN,
        "P_{in}",
        [N, N, Some(*ctx.rng.pick(&[1.0, 2.0, 3.0]))],
        "W",
    );
    ambient(ctx, &mut r, Tab::Spec);
    let body = *ctx
        .rng
        .pick(&[(3.2, 1.6, 0.9), (2.0, 1.25, 0.7), (5.0, 3.0, 1.3)]);
    mounted(
        ctx,
        Mounted {
            class: if antenna { "antenna" } else { "filter" },
            title: if antenna {
                w(
                    "Ceramic Chip Antenna",
                    "陶瓷贴片天线",
                    "セラミックチップアンテナ",
                    "Keramische Chipantenne",
                )
            } else {
                w(
                    "Band Pass Filter",
                    "带通滤波器",
                    "バンドパスフィルタ",
                    "Bandpassfilter",
                )
            },
            drawing: "castell",
            body,
            tail: 0.4,
            feet: around_body(if antenna { 2 } else { 4 }, !antenna),
            names: owned(if antenna {
                &["Feed", "NC"]
            } else {
                &["IN", "GND", "OUT", "GND"]
            }),
            round: false,
            rows: r,
            lines: vec![],
            code: (
                name.into(),
                words::FREQUENCY,
                format!("{:.0} MHz", (low + high) / 2.0),
            ),
        },
    )
}

// --- Without terminals --------------------------------------------------------------------------------------------------

struct Size {
    head: T,
    quantity: &'static str,
    unit: &'static str,
    /// The letter in the drawing, if it is a size of it.
    letter: &'static str,
    form: Form,
}

fn size(head: T, quantity: &'static str, letter: &'static str) -> Size {
    Size {
        head,
        quantity,
        unit: "mm",
        letter,
        form: Form::Number,
    }
}

struct Loose {
    class: &'static str,
    title: T,
    drawing: &'static str,
    g: Value,
    columns: Vec<Size>,
    rows: Vec<(String, Vec<String>)>,
    /// Sizes the drawing prints and the table lacks: letter, quantity, value in millimetres.
    drawn: Vec<(&'static str, &'static str, f64)>,
    lines: Vec<Line>,
}

/// A part without terminals: every size is a mechanical fact and the package has none.
fn loose(ctx: &mut Ctx, o: Loose) -> Made {
    let target = ctx.rng.below(o.rows.len());
    let series = format!("{}{}", &ctx.maker.prefix[..2], ctx.rng.range(12, 98));
    let dash = *ctx.rng.pick(&["-", "-", "/", "."]);
    let mut limits = Rows::default();
    let (group, mut facts) = mechanics(ctx, o.lines);
    let mut state = |quantity: &'static str, id: String, value: Amount| {
        facts.push(Mechanical {
            on: data::piece(quantity, o.drawing),
            quantity,
            basis: None,
            conditions: vec![],
            stated: Stated {
                id,
                value,
                scaled: false,
            },
        });
    };
    let mut head = vec![ctx.c(&words::ORDER_CODE)];
    head.extend(o.columns.iter().map(|s| {
        let name = if s.letter.is_empty() {
            ctx.t(&s.head)
        } else {
            s.letter.to_owned()
        };
        c(if s.unit.is_empty() {
            name
        } else {
            format!("{name} ({})", s.unit)
        })
    }));
    let mut number = String::new();
    let mut rows = Vec::new();
    for (i, (code, cells)) in o.rows.iter().enumerate() {
        let no = format!("{series}{dash}{code}");
        let hit = i == target;
        let mut r = vec![if hit { f("order:0:number", &no) } else { c(&no) }];
        for (k, (text, s)) in cells.iter().zip(&o.columns).enumerate() {
            if !hit || s.quantity.is_empty() {
                r.push(c(text));
                continue;
            }
            let value = match s.form {
                Form::Words => Amount::words(text.clone()),
                _ => Amount::nom(text.parse().expect("a printed size"), s.unit),
            };
            let id = if s.quantity == "thermal_resistance" {
                rated(&mut limits, s.quantity, "typical", &value)
            } else {
                let id = format!("mech:t{k}");
                state(s.quantity, id.clone(), value);
                id
            };
            r.push(f(id, text));
        }
        if hit {
            number = no;
        }
        rows.push(r);
    }
    let k = o.columns.len();
    let mut widths = vec!["1.4fr"];
    widths.extend(vec!["1fr"; k]);
    let mut t = with(
        table(widths, &format!("l{}", "c".repeat(k)), head, rows),
        "mark",
        "page:order",
    );
    let cols = o
        .columns
        .iter()
        .map(|s| {
            let basis = if s.quantity == "thermal_resistance" {
                Some("typical")
            } else {
                (!s.quantity.is_empty()).then_some("nominal")
            };
            col(s.quantity, basis, s.unit, s.form)
        })
        .collect();
    let table_of = measured(ctx, &mut t, 0, "order_code", cols);

    let mut dims = serde_json::Map::new();
    for s in o.columns.iter().filter(|s| !s.letter.is_empty()) {
        dims.insert(s.letter.into(), c(s.letter));
    }
    for (letter, quantity, v) in o.drawn {
        let id = format!("mech:d{letter}");
        state(quantity, id.clone(), Amount::nom(v, "mm"));
        dims.insert(letter.into(), f(id, ctx.h.num(v)));
    }
    let fig = json!({"kind": o.drawing, "dims": dims, "g": o.g, "frame": ctx.st.frame, "mark": "page:dim:0", "cap": ctx.t(&words::OUTLINE), "size": 7});
    let unit = json!({"kind": "small", "c": ctx.c(&words::UNIT_MM)});
    own(Own {
        class: o.class,
        title: o.title,
        package: free("", 0, (1.0, 1.0), vec![]),
        pins: vec![],
        number,
        rows: limits,
        more: More {
            tables: vec![table_of],
            mechanical: facts,
            ..More::default()
        },
        groups: vec![
            Group::new(Slot::Outline, ctx.c(&words::OUTLINE), vec![fig, unit]),
            Group::new(Slot::Sizes, ctx.c(&words::SIZES), vec![t]),
            group,
        ],
    })
}

type Metric = (&'static str, f64, f64, f64, &'static str);
/// Thread, width across flats of a spacer, head of a screw, bore for an insert, torque.
const METRIC: [Metric; 5] = [
    ("M2", 4.0, 3.8, 3.2, "0.25 N·m"),
    ("M2.5", 5.0, 4.7, 3.9, "0.4 N·m"),
    ("M3", 5.5, 5.6, 4.0, "0.6 N·m"),
    ("M4", 7.0, 8.0, 5.6, "1.5 N·m"),
    ("M5", 8.0, 9.5, 6.4, "3 N·m"),
];

pub fn fastener(ctx: &mut Ctx) -> Made {
    let kind = ctx.rng.below(3);
    // Inserts are pressed into plastic hot and are of brass; plastic and stainless steel are not plated.
    let metal = if kind == 2 {
        "Brass"
    } else {
        pick(ctx, &["Brass", "Stainless steel A2", "Steel", "PA66"])
    };
    let finish = match metal {
        "Brass" => pick(ctx, &["Nickel plated", "Plain"]),
        "Steel" => pick(ctx, &["Nickel plated", "Zinc plated"]),
        _ => "Plain",
    };
    let lengths: &[f64] = match kind {
        2 => &[3.0, 4.0, 5.7, 7.2, 8.5],
        _ => &[5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 25.0],
    };
    let first = ctx.rng.below(3);
    let threads = &METRIC[first..first + 2];
    let mut rows = Vec::new();
    for m in threads {
        for l in lengths {
            let d = [m.1, m.2, round(m.3 + 0.6, 1)][kind];
            let mut cells = vec![m.0.to_owned(), ctx.h.num(*l), ctx.h.num(d)];
            if kind == 2 {
                cells.push(ctx.h.num(m.3));
            }
            rows.push((format!("{}-{}", m.0.replace('.', ""), ctx.h.num(*l)), cells));
        }
    }
    let mut columns = vec![
        Size {
            unit: "",
            form: Form::Words,
            ..size(THREAD, "thread", "")
        },
        size(LENGTH, "length", "L"),
        match kind {
            0 => size(FLATS, "width", "S"),
            1 => size(HEAD_D, "diameter", "D"),
            _ => size(OUTER, "diameter", "D"),
        },
    ];
    if kind == 2 {
        columns.push(size(HOLE, "hole_diameter", ""));
    }
    let mut lines = vec![line(MATERIAL, "material", metal), line(FINISH, "finish", finish)];
    if kind != 2 {
        // Of a range of threads only the lowest torque holds for all.
        lines.push((
            TIGHTENING,
            "tightening_torque",
            c(format!("max. {}", threads[0].4)),
            Some(ABS),
        ));
    }
    if kind == 1 {
        lines.push(line(
            DRIVE,
            "drive",
            pick(ctx, &["Pozidriv", "Torx", "Phillips", "Hexagon socket"]),
        ));
    }
    loose(
        ctx,
        Loose {
            class: "",
            title: match kind {
                0 => w(
                    "Hexagonal Spacer",
                    "六角隔离柱",
                    "六角スペーサ",
                    "Sechskant-Distanzbolzen",
                ),
                1 => w("Machine Screw", "机螺钉", "小ねじ", "Gewindeschraube"),
                _ => w(
                    "Threaded Insert",
                    "热熔螺母",
                    "インサートナット",
                    "Gewindeeinsatz",
                ),
            },
            drawing: ["spacer", "screw", "insert"][kind],
            g: json!({}),
            columns,
            rows,
            drawn: vec![],
            lines,
        },
    )
}

pub fn heatsink(ctx: &mut Ctx) -> Made {
    let kind = ctx.rng.below(3);
    let n = ctx.rng.range(4, 8) as usize;
    let (wide, high) = (ctx.rng.range(12, 60) as f64, ctx.rng.range(6, 35) as f64);
    let rows = (0..n)
        .map(|i| {
            let l = [10.0, 15.0, 20.0, 25.0, 37.5, 50.0, 75.0, 100.0][i];
            let mut v = vec![l, wide, high];
            if kind == 0 {
                v.push(round(950.0 / (l * (wide + 6.0 * high)).powf(0.62), 1));
            }
            (format!("{:03.0}", l), v.iter().map(|x| ctx.h.num(*x)).collect())
        })
        .collect();
    let mut columns = vec![
        size(LENGTH, "length", "L"),
        size(WIDTH, "width", "W"),
        size(HEIGHT, "height", "H"),
    ];
    if kind == 0 {
        columns.push(Size {
            unit: "K/W",
            ..size(THERMAL, "thermal_resistance", "")
        });
    }
    let thick = *ctx.rng.pick(&[0.2_f64, 0.3, 1.5, 2.0]);
    let sink = pick(ctx, &["Aluminium 6063-T5", "Aluminium 6063-T5", "Copper"]);
    let lines = match kind {
        0 => vec![
            line(MATERIAL, "material", sink),
            line(
                FINISH,
                "finish",
                if sink == "Copper" {
                    pick(ctx, &["Plain", "Nickel plated", "Tin plated"])
                } else {
                    pick(ctx, &["Black anodised", "Plain"])
                },
            ),
            line(FITS, "fits", pick(ctx, &["TO-220", "TO-247", "TO-263", "BGA"])),
        ],
        1 => vec![
            line(
                MATERIAL,
                "material",
                pick(ctx, &["Tinplate", "Nickel silver", "Stainless steel"]),
            ),
            line(
                THICKNESS,
                "thickness",
                format!("{} mm", ctx.h.num(thick.min(0.3))),
            ),
        ],
        _ => vec![
            line(
                MATERIAL,
                "material",
                pick(ctx, &["ABS", "Polycarbonate", "Die-cast aluminium"]),
            ),
            line(COLOUR, "colour", pick(ctx, &["Light grey", "Black", "RAL 7035"])),
            line(
                w("Protection class", "防护等级", "保護等級", "Schutzart"),
                "ingress_protection",
                pick(ctx, &["IP54", "IP65", "IP67"]),
            ),
            line(
                THICKNESS,
                "thickness",
                format!("{} mm", ctx.h.num(thick.max(1.5))),
            ),
            line(PANEL, "", "1.5 mm"),
        ],
    };
    loose(
        ctx,
        Loose {
            class: "heatsink",
            title: match kind {
                0 => w(
                    "Extruded Heatsink",
                    "挤压型散热器",
                    "押出形ヒートシンク",
                    "Strangkühlkörper",
                ),
                1 => w("Shielding Cover", "屏蔽罩", "シールドケース", "Abschirmhaube"),
                _ => w("Small Enclosure", "小型机壳", "小型ケース", "Kleingehäuse"),
            },
            drawing: if kind == 0 { "heatsink" } else { "box" },
            g: json!({"lid": kind == 2}),
            columns,
            rows,
            drawn: if kind == 0 {
                vec![("B", "thickness", 2.5)]
            } else {
                vec![]
            },
            lines,
        },
    )
}
