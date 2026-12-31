//! Invented parts: signals, their order on each package, ratings, orderable numbers.

use crate::package::{Package, round};
use crate::rng::Rng;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// How a sheet writes an active-low name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Low {
    Bar,
    Hash,
    Slash,
    SmallN,
    Suffix,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    /// In the typesetter's markup: `~{RST}`, `V_{DD}`.
    pub name: String,
    pub kind: Kind,
    pub text: String,
    /// Alternate functions by column, empty where there is none.
    pub alts: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    In,
    Out,
    Io,
    Power,
    Ground,
    Analog,
    None,
}

impl Kind {
    /// The word of a sheet's type column in one of four vocabularies.
    pub fn word(self, vocabulary: usize) -> &'static str {
        let i = match self {
            Kind::In => 0,
            Kind::Out => 1,
            Kind::Io => 2,
            Kind::Power => 3,
            Kind::Ground => 4,
            Kind::Analog => 5,
            Kind::None => 6,
        };
        [
            ["I", "O", "I/O", "P", "G", "A", "—"],
            [
                "Input",
                "Output",
                "Input/Output",
                "Supply",
                "Ground",
                "Analog",
                "No connect",
            ],
            ["DI", "DO", "DIO", "PWR", "GND", "AIO", "NC"],
            ["输入", "输出", "输入/输出", "电源", "地", "模拟", "空脚"],
        ][vocabulary][i]
    }
}

type Entry = (&'static str, Kind, &'static str, &'static str);

const POWER: [Entry; 4] = [
    (
        "V_{DD}",
        Kind::Power,
        "Main supply. Place a 100 nF capacitor next to this lead.",
        "主电源，就近放置100nF电容",
    ),
    (
        "V_{IO}",
        Kind::Power,
        "Supply of the digital inputs and outputs.",
        "数字接口电源",
    ),
    (
        "V_{BAT}",
        Kind::Power,
        "Battery connection, 2.2 µF to ground.",
        "电池正极",
    ),
    (
        "PV_{CC}",
        Kind::Power,
        "Supply of the output stage.",
        "输出级电源",
    ),
];
const GROUNDS: [Entry; 3] = [
    ("GND", Kind::Ground, "Ground.", "地"),
    (
        "AGND",
        Kind::Ground,
        "Analog ground. Join it with the other ground at one point.",
        "模拟地",
    ),
    ("PGND", Kind::Ground, "Return of the output stage.", "功率地"),
];

/// Signals of one kind of part. A name with `#` is a channel and gets numbers; `!` marks active low.
const THEMES: [&[Entry]; 6] = [
    &[
        (
            "EN",
            Kind::In,
            "Enable. High starts the converter; do not leave it open.",
            "使能，高电平有效",
        ),
        (
            "FB",
            Kind::Analog,
            "Feedback input. Connect the tap of the output divider.",
            "反馈输入，接输出分压",
        ),
        (
            "SW",
            Kind::Out,
            "Switching node. Keep the copper area small.",
            "开关节点，接电感",
        ),
        (
            "!PGOOD",
            Kind::Out,
            "Open-drain flag, low while the output is in range.",
            "电源正常指示，开漏",
        ),
        (
            "SS",
            Kind::Analog,
            "Soft-start time, set by a capacitor to ground.",
            "软启动电容",
        ),
        (
            "COMP",
            Kind::Analog,
            "Output of the error amplifier.",
            "误差放大器输出",
        ),
        (
            "BST",
            Kind::Analog,
            "Bootstrap capacitor of the upper driver.",
            "自举电容",
        ),
        (
            "SYNC",
            Kind::In,
            "External clock. Tie it to ground if unused.",
            "外部同步时钟",
        ),
        (
            "ILIM",
            Kind::Analog,
            "Resistor that sets the current limit.",
            "限流设定电阻",
        ),
        (
            "MODE",
            Kind::In,
            "Selects forced PWM (high) or light-load operation (low).",
            "工作模式选择",
        ),
        (
            "RT",
            Kind::Analog,
            "Timing resistor of the oscillator.",
            "振荡频率设定",
        ),
        ("VSNS#", Kind::Analog, "Remote sense input.", "远端电压检测"),
    ],
    &[
        ("SDA", Kind::Io, "Bus data, open drain.", "总线数据，开漏"),
        ("SCL", Kind::In, "Bus clock.", "总线时钟"),
        (
            "!INT",
            Kind::Out,
            "Interrupt request, released when the port is read.",
            "中断请求输出",
        ),
        (
            "!RST",
            Kind::In,
            "Reset. The registers return to their defaults.",
            "复位输入",
        ),
        ("AD0", Kind::In, "Address bit 0.", "地址位0"),
        ("AD1", Kind::In, "Address bit 1.", "地址位1"),
        ("P0_#", Kind::Io, "Port 0, input after power-on.", "端口0"),
        ("P1_#", Kind::Io, "Port 1, input after power-on.", "端口1"),
    ],
    &[
        (
            "IN#+",
            Kind::Analog,
            "Non-inverting input of the channel.",
            "同相输入",
        ),
        (
            "IN#−",
            Kind::Analog,
            "Inverting input of the channel.",
            "反相输入",
        ),
        ("OUT#", Kind::Out, "Output of the channel.", "通道输出"),
        (
            "!SHDN",
            Kind::In,
            "Shutdown. The outputs are high-impedance while low.",
            "关断控制",
        ),
        (
            "VREF",
            Kind::Analog,
            "Reference, 1.25 V, may drive 50 µA.",
            "基准输出",
        ),
        ("GAIN", Kind::In, "Gain select, read at power-on.", "增益选择"),
        ("BIAS", Kind::Analog, "Bias point, bypass with 1 µF.", "偏置旁路"),
    ],
    &[
        ("SCLK", Kind::In, "Serial clock.", "串行时钟"),
        (
            "SDI",
            Kind::In,
            "Serial data input, latched at the rising edge.",
            "串行数据输入",
        ),
        (
            "SDO",
            Kind::Out,
            "Serial data output, high-impedance when not selected.",
            "串行数据输出",
        ),
        ("!CS", Kind::In, "Chip select.", "片选"),
        (
            "!FAULT",
            Kind::Out,
            "Fault flag, open drain. Cleared by the status read.",
            "故障指示，开漏",
        ),
        ("DRVH#", Kind::Out, "High-side gate drive.", "上管栅极驱动"),
        ("DRVL#", Kind::Out, "Low-side gate drive.", "下管栅极驱动"),
        (
            "PH#",
            Kind::Analog,
            "Phase node, return of the upper driver.",
            "相节点",
        ),
        (
            "CSA#",
            Kind::Analog,
            "Current-sense output of the leg.",
            "电流检测输出",
        ),
        (
            "VCP",
            Kind::Analog,
            "Charge pump, 1 µF to the supply.",
            "电荷泵电容",
        ),
    ],
    &[
        ("BCLK", Kind::In, "Bit clock of the audio port.", "音频位时钟"),
        (
            "LRCK",
            Kind::In,
            "Word clock, equal to the sample rate.",
            "帧时钟",
        ),
        ("DIN", Kind::In, "Audio data.", "音频数据输入"),
        ("MCLK", Kind::In, "Master clock.", "主时钟"),
        ("!MUTE", Kind::In, "Mutes both channels with a ramp.", "静音控制"),
        ("HPL", Kind::Out, "Left headphone driver.", "左声道耳机输出"),
        ("HPR", Kind::Out, "Right headphone driver.", "右声道耳机输出"),
        (
            "MIC#P",
            Kind::Analog,
            "Microphone input, positive.",
            "麦克风正输入",
        ),
        (
            "MIC#N",
            Kind::Analog,
            "Microphone input, negative.",
            "麦克风负输入",
        ),
        ("LOUT#", Kind::Out, "Line output.", "线路输出"),
        (
            "VCM",
            Kind::Analog,
            "Mid-supply reference, 10 µF to ground.",
            "共模电压",
        ),
    ],
    &[
        ("A#", Kind::In, "Address input.", "地址输入"),
        ("DQ#", Kind::Io, "Data bus.", "数据总线"),
        ("!WE", Kind::In, "Write strobe.", "写使能"),
        ("!OE", Kind::In, "Output enable.", "输出使能"),
        ("!CE", Kind::In, "Chip enable.", "芯片使能"),
        ("RY/!BY", Kind::Out, "Ready or busy, open drain.", "就绪/忙指示"),
        ("!WP", Kind::In, "Write protection of the first sector.", "写保护"),
    ],
];

pub struct Naming {
    pub low: Low,
    /// Whether the sheet sets the index of a supply as a subscript.
    pub sub: bool,
    pub zh: bool,
}

impl Naming {
    fn name(&self, raw: &str) -> String {
        let one = |s: &str| match s.strip_prefix('!') {
            None => s.to_owned(),
            Some(n) => match self.low {
                Low::Bar => format!("~{{{n}}}"),
                Low::Hash => format!("{n}#"),
                Low::Slash => format!("/{n}"),
                Low::SmallN => format!("n{n}"),
                Low::Suffix => format!("{n}_N"),
            },
        };
        let s = raw.split('/').map(one).collect::<Vec<_>>().join("/");
        if self.sub { s } else { crate::doc::unsub(&s) }
    }

    /// `raw` with `!` before an active-low name.
    pub fn plain(&self, raw: &str, kind: Kind, text: &str) -> Signal {
        Signal {
            name: self.name(raw),
            kind,
            text: text.to_owned(),
            alts: Vec::new(),
        }
    }
    fn signal(&self, e: &Entry, channel: Option<usize>) -> Signal {
        let raw = channel.map_or(e.0.to_owned(), |c| e.0.replace('#', &c.to_string()));
        Signal {
            name: self.name(&raw),
            kind: e.1,
            text: if self.zh { e.3 } else { e.2 }.to_owned(),
            alts: Vec::new(),
        }
    }

    pub fn nc(&self) -> Signal {
        Signal {
            name: "NC".into(),
            kind: Kind::None,
            text: if self.zh {
                "空脚，内部未连接"
            } else {
                "Not connected inside. May be tied to ground."
            }
            .into(),
            alts: Vec::new(),
        }
    }
}

/// Exactly `n` signals in blocks whose order is drawn, so that no known part has this pinout.
pub fn signals(rng: &mut Rng, naming: &Naming, n: usize) -> Vec<Signal> {
    let theme = *rng.pick(&THEMES);
    let grounds = 1 + n / 18;
    let powers = 1 + n / 24;
    let mut blocks: Vec<Vec<Signal>> = Vec::new();
    let mut left = n - grounds - powers;
    let power = rng.pick(&POWER);
    for _ in 0..powers {
        blocks.push(vec![naming.signal(power, None)]);
    }
    let ground = rng.pick(&GROUNDS);
    for _ in 0..grounds {
        blocks.push(vec![naming.signal(ground, None)]);
    }
    let (single, channel): (Vec<&Entry>, Vec<&Entry>) = theme.iter().partition(|e| !e.0.contains('#'));
    let mut single = single;
    rng.shuffle(&mut single);
    for e in single.into_iter().take(left) {
        blocks.push(vec![naming.signal(e, None)]);
        left -= 1;
    }
    // Channels in rounds: every name with 1, then every name with 2.
    let zero = rng.chance(0.5);
    let mut runs: Vec<Vec<Signal>> = vec![Vec::new(); channel.len()];
    let per_name = if n > 60 { 14 } else { 10 };
    'fill: for c in 0..per_name {
        for (i, e) in channel.iter().enumerate() {
            if left == 0 {
                break 'fill;
            }
            runs[i].push(naming.signal(e, Some(if zero { c } else { c + 1 })));
            left -= 1;
        }
    }
    // What is left on a large package are more supplies and free leads.
    while left > 0 {
        let s = match left % 3 {
            0 => naming.signal(ground, None),
            1 => naming.nc(),
            _ => naming.signal(&POWER[(left / 3) % POWER.len()], None),
        };
        blocks.push(vec![s]);
        left -= 1;
    }
    for mut r in runs {
        if rng.chance(0.3) {
            r.reverse();
        }
        let size = rng.range(3, 6) as usize;
        for c in r.chunks(size) {
            blocks.push(c.to_vec());
        }
    }
    for _ in 0..50 {
        rng.shuffle(&mut blocks);
        let v: Vec<Signal> = blocks.concat();
        // The corner supplies of the standard logic and amplifier families are what a memory would guess.
        let usual = v[n - 1].kind == Kind::Power && v[n / 2 - 1].kind == Kind::Ground;
        let neighbours = v
            .windows(2)
            .any(|w| w[0].kind == Kind::Power && w[1].kind == Kind::Power);
        if !usual && !(neighbours && n < 40) {
            return v;
        }
    }
    blocks.concat()
}

/// Port pins with alternate functions in columns, as microcontrollers have them.
pub fn ports(rng: &mut Rng, naming: &Naming, n: usize, columns: usize) -> Vec<Signal> {
    let supplies = n / 8;
    let special = ["!RESET", "BOOT0", "XTAL1", "XTAL2", "V_{REF}"];
    let count = n - supplies - special.len();
    let mut units: Vec<String> = Vec::new();
    for (u, sigs) in [
        ("UART", &["TX", "RX", "CTS", "RTS"][..]),
        ("SPI", &["SCK", "MISO", "MOSI", "NSS"]),
        ("I2C", &["SDA", "SCL"]),
        ("TIM", &["CH1", "CH2", "CH3", "CH4"]),
        ("ADC", &["IN1", "IN2", "IN3", "IN5", "IN7"]),
        ("CAN", &["RXD", "TXD"]),
        ("LCD", &["SEG4", "SEG9", "COM1", "COM2"]),
        ("CMP", &["INP", "INM", "OUT"]),
    ] {
        for i in 0..3 {
            for s in sigs {
                units.push(format!("{u}{i}_{s}"));
            }
        }
    }
    let mut out = Vec::new();
    let letters = ["A", "B", "C", "D", "E", "F", "G", "H"];
    let width = 16;
    for i in 0..count {
        let name = format!("P{}{}", letters[i / width % 8], i % width);
        let fill = rng.between(0.25, 0.75);
        let mut alts: Vec<String> = (0..columns)
            .map(|_| {
                if rng.chance(fill) {
                    rng.pick(&units).clone()
                } else {
                    String::new()
                }
            })
            .collect();
        alts[0] = name.clone();
        out.push(Signal {
            name,
            kind: Kind::Io,
            text: String::new(),
            alts,
        });
    }
    for s in special {
        let kind = if s.starts_with('V') { Kind::Power } else { Kind::In };
        out.push(Signal {
            name: naming.name(s),
            kind,
            text: String::new(),
            alts: vec![String::new(); columns],
        });
    }
    let cut = rng.below(out.len());
    out.rotate_left(cut);
    for i in 0..supplies {
        let s = if i % 2 == 0 { "V_{SS}" } else { "V_{DD}" };
        let kind = if i % 2 == 0 { Kind::Ground } else { Kind::Power };
        let at = rng.below(out.len());
        out.insert(
            at,
            Signal {
                name: naming.name(s),
                kind,
                text: String::new(),
                alts: vec![String::new(); columns],
            },
        );
    }
    out
}

/// The same signals on another package: rotated, with free leads added or optional channels left out.
pub fn rearrange(rng: &mut Rng, naming: &Naming, base: &[Signal], n: usize) -> Vec<Signal> {
    let mut v = base.to_vec();
    while v.len() > n {
        let loose: Vec<usize> = (0..v.len())
            .filter(|&i| !matches!(v[i].kind, Kind::Power | Kind::Ground))
            .collect();
        v.remove(*rng.pick(&loose));
    }
    while v.len() < n {
        let at = rng.below(v.len() + 1);
        let mut nc = naming.nc();
        nc.alts = vec![String::new(); base[0].alts.len()];
        v.insert(at, nc);
    }
    let by = rng.range(1, n as i64 - 1) as usize;
    v.rotate_left(by);
    v
}

#[derive(Clone, Debug)]
pub struct Condition {
    /// As printed, with subscripts.
    pub symbol: &'static str,
    pub value: f64,
    pub unit: &'static str,
}

#[derive(Clone, Debug)]
pub struct Rating {
    /// `None`: a row that is printed and not asked.
    pub quantity: Option<&'static str>,
    pub basis: &'static str,
    pub label: String,
    pub symbol: &'static str,
    pub min: Option<f64>,
    pub typ: Option<f64>,
    pub max: Option<f64>,
    /// Printed as ±max.
    pub both: bool,
    pub unit: &'static str,
    pub conditions: Vec<Condition>,
}

struct Rows {
    rows: Vec<Rating>,
    zh: bool,
}

impl Rows {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        quantity: &'static str,
        basis: &'static str,
        label: (&str, &str),
        symbol: &'static str,
        values: [Option<f64>; 3],
        unit: &'static str,
        conditions: Vec<Condition>,
    ) {
        self.rows.push(Rating {
            quantity: (!quantity.is_empty()).then_some(quantity),
            basis,
            label: if self.zh { label.1 } else { label.0 }.to_owned(),
            symbol,
            min: values[0],
            typ: values[1],
            max: values[2],
            both: false,
            unit,
            conditions,
        });
    }
}

fn at(symbol: &'static str, value: f64, unit: &'static str) -> Condition {
    Condition { symbol, value, unit }
}

const ABS: &str = "abs_max";
const REC: &str = "recommended";
const GUA: &str = "guaranteed";

/// The lines of `classes.toml` in their order, which is the order of the labels.
static ASKED: LazyLock<BTreeMap<&'static str, Vec<(&'static str, &'static str)>>> = LazyLock::new(|| {
    let mut out: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    let mut class = "";
    for l in include_str!("../../../../parts/data/truth/classes.toml").lines() {
        if let Some(c) = l.strip_prefix("[class.") {
            class = c.trim_end_matches(']');
        } else if let Some((q, bases)) = l.split_once(" = [").filter(|_| !l.starts_with('#')) {
            let of = bases.split('"').skip(1).step_by(2).map(|b| (q, b));
            out.entry(class).or_default().extend(of);
        }
    }
    out
});

/// What `data/truth/classes.toml` asks per class. Everything else on a sheet is printed and not labelled. A category
/// without classes asks no rating.
pub fn asked(class: &str) -> &'static [(&'static str, &'static str)] {
    if class.is_empty() {
        return &[];
    }
    ASKED.get(class).unwrap_or_else(|| panic!("no class {class}"))
}
/// Rows nobody asks for lose their quantity.
fn only_asked(mut rows: Vec<Rating>, class: &str) -> Vec<Rating> {
    for r in &mut rows {
        r.quantity = r.quantity.filter(|q| asked(class).contains(&(*q, r.basis)));
    }
    rows
}
pub fn ic_ratings(rng: &mut Rng, zh: bool, class: &str) -> Vec<Rating> {
    let mut r = Rows { rows: Vec::new(), zh };
    // Off the usual 5.5, 6 and 7 V, so that a guess from habit is wrong.
    let abs = *rng.pick(&[4.3, 6.3, 6.8, 7.7, 13.2, 19.5, 26.4, 38.5, 44.0]);
    let top = round(abs * rng.between(0.78, 0.9), 1);
    let low = round((top * rng.between(0.3, 0.55)).max(1.4), 1);
    let some = Some;
    let amps = *rng.pick(&[0.12, 0.35, 0.7, 1.3, 2.4, 3.6]);
    let tj = *rng.pick(&[140.0, 145.0, 150.0, 160.0]);
    let ts = *rng.pick(&[-65.0, -60.0, -55.0]);
    let te = *rng.pick(&[145.0, 150.0, 155.0, 165.0]);
    let (ta, tb) = (
        *rng.pick(&[-40.0, -30.0, -25.0]),
        *rng.pick(&[75.0, 85.0, 95.0, 105.0, 115.0]),
    );
    let v = "supply_voltage";
    r.add(
        v,
        ABS,
        ("Supply voltage", "电源电压"),
        "V_{DD}",
        [some(-0.3), None, some(abs)],
        "V",
        vec![],
    );
    r.add(
        "input_voltage",
        ABS,
        ("Voltage at any other pin", "其他引脚电压"),
        "V_{I}",
        [some(-0.3), None, some(round(abs - 0.4, 1))],
        "V",
        vec![],
    );
    r.add(
        "output_current",
        ABS,
        ("Output current", "输出电流"),
        "I_{O}",
        [None, None, some(round(amps * 1.6, 2))],
        "A",
        vec![],
    );
    r.add(
        "power_dissipation",
        ABS,
        ("Power dissipation", "耗散功率"),
        "P_{D}",
        [None, None, some(f64::from(rng.range(38, 190) as i32) * 10.0)],
        "mW",
        vec![at("T_{A}", 25.0, "°C")],
    );
    r.add(
        "junction_temperature",
        ABS,
        ("Junction temperature", "结温"),
        "T_{J}",
        [None, None, some(tj)],
        "°C",
        vec![],
    );
    r.add(
        "storage_temperature",
        ABS,
        ("Storage temperature", "存储温度"),
        "T_{stg}",
        [some(ts), None, some(te)],
        "°C",
        vec![],
    );
    r.add(
        "",
        ABS,
        ("Lead temperature (soldering, 10 s)", "焊接温度（10秒）"),
        "T_{L}",
        [None, None, some(260.0)],
        "°C",
        vec![],
    );
    r.add(
        v,
        REC,
        ("Supply voltage", "电源电压"),
        "V_{DD}",
        [some(low), None, some(top)],
        "V",
        vec![],
    );
    r.add(
        "output_current",
        REC,
        ("Output current", "输出电流"),
        "I_{O}",
        [None, None, some(amps)],
        "A",
        vec![],
    );
    r.add(
        "ambient_temperature",
        REC,
        ("Operating ambient temperature", "工作环境温度"),
        "T_{A}",
        [some(ta), None, some(tb)],
        "°C",
        vec![],
    );
    let iq = f64::from(rng.range(12, 480) as i32);
    let half = round((low + top) / 2.0, 1);
    r.add(
        "quiescent_current",
        GUA,
        ("Quiescent current", "静态电流"),
        "I_{Q}",
        [None, some(iq), some((iq * 1.7).round())],
        "µA",
        vec![at("V_{DD}", half, "V"), at("I_{O}", 0.0, "mA")],
    );
    r.add(
        "shutdown_current",
        GUA,
        ("Shutdown current", "关断电流"),
        "I_{SD}",
        [None, some(round(iq / 300.0, 2)), some(round(iq / 60.0, 1))],
        "µA",
        vec![at("V_{DD}", top, "V")],
    );
    r.add(
        "",
        GUA,
        ("Input high level", "输入高电平"),
        "V_{IH}",
        [some(1.4), None, None],
        "V",
        vec![at("V_{DD}", half, "V")],
    );
    r.add(
        "",
        GUA,
        ("Input low level", "输入低电平"),
        "V_{IL}",
        [None, None, some(0.45)],
        "V",
        vec![at("V_{DD}", half, "V")],
    );
    only_asked(r.rows, class)
}

/// What a three-lead part is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discrete {
    NFet,
    PFet,
    Npn,
    Pnp,
    Rectifier,
    Zener,
}

impl Discrete {
    pub fn class(self) -> &'static str {
        match self {
            Discrete::NFet | Discrete::PFet => "mosfet",
            Discrete::Npn | Discrete::Pnp => "bipolar",
            Discrete::Rectifier | Discrete::Zener => "diode",
        }
    }
}
pub fn discrete_ratings(rng: &mut Rng, d: Discrete, zh: bool) -> Vec<Rating> {
    let mut r = Rows { rows: Vec::new(), zh };
    let some = Some;
    let t = |v: f64| at("T_{A}", v, "°C");
    let pick = |rng: &mut Rng, v: &[f64]| *rng.pick(v);
    match d {
        Discrete::NFet | Discrete::PFet => {
            let s = if d == Discrete::PFet { -1.0 } else { 1.0 };
            let vds = pick(rng, &[23.0, 34.0, 45.0, 65.0, 72.0, 110.0, 130.0]);
            let vgs = pick(rng, &[9.0, 11.0, 14.0, 18.0, 22.0]);
            let id = round(rng.between(0.3, 9.0), 1);
            let ron = round(rng.between(18.0, 420.0), 0);
            r.add(
                "drain_source_voltage",
                ABS,
                ("Drain-source voltage", "漏源电压"),
                "V_{DS}",
                [None, None, some(s * vds)],
                "V",
                vec![],
            );
            r.add(
                "gate_source_voltage",
                ABS,
                ("Gate-source voltage", "栅源电压"),
                "V_{GS}",
                [None, None, some(vgs)],
                "V",
                vec![],
            );
            if let Some(x) = r.rows.last_mut() {
                x.both = true;
            }
            r.add(
                "drain_current",
                ABS,
                ("Continuous drain current", "连续漏极电流"),
                "I_{D}",
                [None, None, some(s * id)],
                "A",
                vec![t(25.0)],
            );
            r.add(
                "drain_current",
                ABS,
                ("Continuous drain current", "连续漏极电流"),
                "I_{D}",
                [None, None, some(s * round(id * 0.72, 1))],
                "A",
                vec![t(75.0)],
            );
            r.add(
                "",
                ABS,
                ("Pulsed drain current", "脉冲漏极电流"),
                "I_{DM}",
                [None, None, some(s * round(id * 4.0, 0))],
                "A",
                vec![],
            );
            r.add(
                "power_dissipation",
                ABS,
                ("Power dissipation", "耗散功率"),
                "P_{D}",
                [None, None, some(round(rng.between(0.3, 2.4), 2))],
                "W",
                vec![t(25.0)],
            );
            r.add(
                "on_resistance",
                GUA,
                ("Drain-source on-resistance", "导通电阻"),
                "R_{DS(on)}",
                [None, some(ron), some((ron * 1.25).round())],
                "mΩ",
                vec![at("V_{GS}", s * 10.0, "V"), at("I_{D}", s * id, "A")],
            );
            r.add(
                "on_resistance",
                GUA,
                ("Drain-source on-resistance", "导通电阻"),
                "R_{DS(on)}",
                [None, some((ron * 1.4).round()), some((ron * 1.85).round())],
                "mΩ",
                vec![
                    at("V_{GS}", s * 4.5, "V"),
                    at("I_{D}", s * round(id * 0.6, 1), "A"),
                ],
            );
            r.add(
                "",
                GUA,
                ("Gate threshold voltage", "阈值电压"),
                "V_{GS(th)}",
                [some(s * 0.8), some(s * 1.3), some(s * 2.1)],
                "V",
                vec![at("I_{D}", s * 250.0, "µA")],
            );
        }
        Discrete::Npn | Discrete::Pnp => {
            let s = if d == Discrete::Pnp { -1.0 } else { 1.0 };
            let v = pick(rng, &[28.0, 38.0, 48.0, 65.0, 90.0, 140.0]);
            r.add(
                "collector_base_voltage",
                ABS,
                ("Collector-base voltage", "集电极-基极电压"),
                "V_{CBO}",
                [None, None, some(s * (v * 1.3).round())],
                "V",
                vec![],
            );
            r.add(
                "collector_emitter_voltage",
                ABS,
                ("Collector-emitter voltage", "集电极-发射极电压"),
                "V_{CEO}",
                [None, None, some(s * v)],
                "V",
                vec![],
            );
            r.add(
                "emitter_base_voltage",
                ABS,
                ("Emitter-base voltage", "发射极-基极电压"),
                "V_{EBO}",
                [None, None, some(s * pick(rng, &[4.0, 5.5, 7.0, 8.0]))],
                "V",
                vec![],
            );
            r.add(
                "collector_current",
                ABS,
                ("Collector current, continuous", "集电极电流"),
                "I_{C}",
                [None, None, some(s * f64::from(rng.range(12, 180) as i32) * 10.0)],
                "mA",
                vec![],
            );
            r.add(
                "power_dissipation",
                ABS,
                ("Total power dissipation", "耗散功率"),
                "P_{tot}",
                [None, None, some(f64::from(rng.range(18, 95) as i32) * 10.0)],
                "mW",
                vec![t(25.0)],
            );
            r.add(
                "",
                GUA,
                ("DC current gain", "直流增益"),
                "h_{FE}",
                [some(110.0), None, some(320.0)],
                "",
                vec![at("I_{C}", s * 10.0, "mA")],
            );
        }
        Discrete::Rectifier => {
            let v = pick(rng, &[35.0, 55.0, 85.0, 130.0, 180.0, 350.0]);
            let i = pick(rng, &[0.8, 1.5, 2.5, 3.5]);
            let f = round(rng.between(0.42, 1.05), 2);
            r.add(
                "reverse_voltage",
                ABS,
                ("Repetitive peak reverse voltage", "反向重复峰值电压"),
                "V_{RRM}",
                [None, None, some(v)],
                "V",
                vec![],
            );
            r.add(
                "forward_current",
                ABS,
                ("Average forward current", "平均正向电流"),
                "I_{F(AV)}",
                [None, None, some(i)],
                "A",
                vec![t(75.0)],
            );
            r.add(
                "surge_current",
                ABS,
                ("Peak forward surge current", "正向浪涌电流"),
                "I_{FSM}",
                [None, None, some((i * 27.0).round())],
                "A",
                vec![at("t_{p}", 8.3, "ms")],
            );
            r.add(
                "forward_voltage",
                GUA,
                ("Forward voltage", "正向压降"),
                "V_{F}",
                [None, some(round(f - 0.06, 2)), some(f)],
                "V",
                vec![at("I_{F}", i, "A")],
            );
            r.add(
                "reverse_current",
                GUA,
                ("Reverse current", "反向电流"),
                "I_{R}",
                [None, None, some(f64::from(rng.range(3, 90) as i32))],
                "µA",
                vec![at("V_{R}", v, "V")],
            );
        }
        Discrete::Zener => {
            let v = pick(rng, &[3.4, 4.9, 6.4, 7.9, 11.5, 17.0]);
            r.add(
                "zener_voltage",
                GUA,
                ("Zener voltage", "稳压值"),
                "V_{Z}",
                [some(round(v * 0.95, 2)), some(v), some(round(v * 1.05, 2))],
                "V",
                vec![at("I_{ZT}", 5.0, "mA")],
            );
            r.add(
                "reverse_current",
                GUA,
                ("Reverse leakage current", "反向漏电流"),
                "I_{R}",
                [None, None, some(f64::from(rng.range(1, 30) as i32) / 10.0)],
                "µA",
                vec![at("V_{R}", round(v * 0.7, 1), "V")],
            );
            r.add(
                "power_dissipation",
                ABS,
                ("Power dissipation", "耗散功率"),
                "P_{D}",
                [None, None, some(f64::from(rng.range(15, 60) as i32) * 10.0)],
                "mW",
                vec![t(25.0)],
            );
            r.add(
                "forward_voltage",
                GUA,
                ("Forward voltage", "正向压降"),
                "V_{F}",
                [None, None, some(0.95)],
                "V",
                vec![at("I_{F}", 10.0, "mA")],
            );
        }
    }
    let tj = pick(rng, &[140.0, 150.0, 160.0, 175.0]);
    r.add(
        "junction_temperature",
        ABS,
        ("Junction temperature", "结温"),
        "T_{J}",
        [None, None, some(tj)],
        "°C",
        vec![],
    );
    r.add(
        "storage_temperature",
        ABS,
        ("Storage temperature range", "存储温度范围"),
        "T_{stg}",
        [some(-55.0), None, some(tj)],
        "°C",
        vec![],
    );
    only_asked(r.rows, d.class())
}

#[derive(Clone, Debug)]
pub struct Order {
    pub number: String,
    pub variant: usize,
    pub packing: String,
    /// Of another device in the same table: printed, not labelled.
    pub foreign: bool,
}

#[derive(Clone, Debug)]
pub struct Pin {
    pub number: String,
    pub signal: Signal,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub package: Package,
    pub pins: Vec<Pin>,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub number: String,
    pub title: String,
    pub variants: Vec<Variant>,
    pub ratings: Vec<Rating>,
    pub orders: Vec<Order>,
    /// Of `data/truth/classes.toml`.
    pub class: &'static str,
}

/// Letters of ball rows; I, O, Q, S, X and Z are left out by the standard.
pub const ROWS: [&str; 20] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "J", "K", "L", "M", "N", "P", "R", "T", "U", "V", "W", "Y",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn naming() -> Naming {
        Naming {
            low: Low::Bar,
            sub: true,
            zh: false,
        }
    }

    #[test]
    fn every_lead_gets_a_signal_and_no_usual_corner() {
        let mut rng = Rng::new(3);
        for n in [5, 8, 14, 16, 24, 48, 100, 144] {
            let v = signals(&mut rng, &naming(), n);
            assert_eq!(v.len(), n);
            assert!(v[n - 1].kind != Kind::Power || v[n / 2 - 1].kind != Kind::Ground);
        }
        assert_eq!(ports(&mut rng, &naming(), 64, 6).len(), 64);
    }

    #[test]
    fn a_smaller_package_keeps_the_supplies() {
        let mut rng = Rng::new(9);
        let base = signals(&mut rng, &naming(), 24);
        let small = rearrange(&mut rng, &naming(), &base, 16);
        assert_eq!(small.len(), 16);
        let supplies = |v: &[Signal]| {
            v.iter()
                .filter(|s| matches!(s.kind, Kind::Power | Kind::Ground))
                .count()
        };
        assert_eq!(supplies(&base), supplies(&small));
        assert_eq!(rearrange(&mut rng, &naming(), &base, 32).len(), 32);
    }
}
