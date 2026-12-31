//! The hard tier: long documents in which the target's facts stand among others that look the same. Whatever
//! belongs to a sister part or to another package is set by the same functions and then loses its ids.

use super::*;
use crate::package::round;
use crate::wear::Grade;

/// Name and number of documents.
pub const HARD: [(&str, usize); 9] = [
    ("hard-family", 5),
    ("hard-dense", 5),
    ("hard-groups", 5),
    ("hard-rotated", 5),
    ("hard-lookalike", 5),
    ("hard-variant", 4),
    ("hard-footnote", 3),
    ("hard-scan", 4),
    ("hard-photo", 4),
];

/// Pages of a document of this tier.
pub const PAGES: std::ops::RangeInclusive<usize> = 20..=60;

/// What was done to the paper; `None` for a file straight from the typesetter.
pub fn wear(layout: &str) -> Option<Grade> {
    match layout {
        "hard-scan" => Some(Grade::Poor),
        "hard-photo" => Some(Grade::Photo),
        _ => None,
    }
}

// --- Ids ---------------------------------------------------------------------------------------------------------

/// Take the ids `which` names out of sections. The text stays and no label can come from it.
fn mute(v: &mut Value, which: &dyn Fn(&str) -> bool) {
    match v {
        Value::Object(m) => {
            if m.get("f").and_then(Value::as_str).is_some_and(which) {
                m.remove("f");
            }
            if m.get("mark").and_then(Value::as_str).is_some_and(which) {
                m.remove("mark");
            }
            m.values_mut().for_each(|x| mute(x, which));
        }
        Value::Array(a) => a.iter_mut().for_each(|x| mute(x, which)),
        _ => {}
    }
}

fn mute_all(v: &mut [Value]) {
    v.iter_mut().for_each(|x| mute(x, &|_| true));
}

/// Set a footnote's mark behind the text with this id.
fn mark(v: &mut Value, id: &dyn Fn(&str) -> bool, sign: &str) -> bool {
    match v {
        Value::Object(m) => {
            if let Some(Value::Array(p)) = m.get_mut("p")
                && let Some(i) = p.iter().position(|x| x["f"].as_str().is_some_and(id))
            {
                p.insert(i + 1, json!({"t": format!("^{{{sign}}}")}));
                return true;
            }
            m.values_mut().any(|x| mark(x, id, sign))
        }
        Value::Array(a) => a.iter_mut().any(|x| mark(x, id, sign)),
        _ => false,
    }
}

/// Whether one of the pins of an id such as `pin:0:17:name|pin:1:4:name` is among `numbers` on variant `v`.
fn of_pins(id: &str, v: usize, numbers: &[String]) -> bool {
    id.split('|').any(|x| {
        let x = x.strip_prefix("d/").unwrap_or(x);
        let mut f = x.split(':').skip(1);
        f.next() == Some(&v.to_string()) && f.next().is_some_and(|n| numbers.iter().any(|m| m == n))
    })
}

// --- Signals -------------------------------------------------------------------------------------------------------

type Entry = (&'static str, Kind, &'static str, &'static str);

const SPECIAL: [Entry; 46] = [
    ("!RESET", Kind::In, "Debug and system", "Reset, active low."),
    ("BOOT0", Kind::In, "Debug and system", "Boot source, bit 0."),
    ("BOOT1", Kind::In, "Debug and system", "Boot source, bit 1."),
    ("TCK", Kind::In, "Debug and system", "Test clock."),
    ("TMS", Kind::In, "Debug and system", "Test mode select."),
    ("TDO", Kind::Out, "Debug and system", "Test data output."),
    ("!TRST", Kind::In, "Debug and system", "Test reset, active low."),
    (
        "WKUP",
        Kind::In,
        "Debug and system",
        "Wake-up input; also ends the backup mode.",
    ),
    (
        "XIN",
        Kind::Analog,
        "Clocks",
        "Crystal of the main oscillator, input.",
    ),
    (
        "XOUT",
        Kind::Analog,
        "Clocks",
        "Crystal of the main oscillator, output.",
    ),
    ("X32I", Kind::Analog, "Clocks", "Watch crystal, input."),
    ("X32O", Kind::Analog, "Clocks", "Watch crystal, output."),
    ("DAC0", Kind::Analog, "Analog", "Converter output, channel 0."),
    ("DAC1", Kind::Analog, "Analog", "Converter output, channel 1."),
    ("AIN0", Kind::Analog, "Analog", "Converter input, channel 0."),
    ("AIN1", Kind::Analog, "Analog", "Converter input, channel 1."),
    ("AIN2", Kind::Analog, "Analog", "Converter input, channel 2."),
    ("AIN3", Kind::Analog, "Analog", "Converter input, channel 3."),
    (
        "VREF+",
        Kind::Analog,
        "Analog",
        "Reference of the converters, high side.",
    ),
    (
        "VREF−",
        Kind::Analog,
        "Analog",
        "Reference of the converters, low side.",
    ),
    ("USB_DP", Kind::Io, "Interfaces", "USB data, positive."),
    ("USB_DM", Kind::Io, "Interfaces", "USB data, negative."),
    ("USB_ID", Kind::In, "Interfaces", "Role of the USB port."),
    ("ETXD0", Kind::Out, "Interfaces", "Ethernet transmit data, bit 0."),
    ("ETXD1", Kind::Out, "Interfaces", "Ethernet transmit data, bit 1."),
    ("ERXD0", Kind::In, "Interfaces", "Ethernet receive data, bit 0."),
    ("ERXD1", Kind::In, "Interfaces", "Ethernet receive data, bit 1."),
    ("ETXEN", Kind::Out, "Interfaces", "Ethernet transmit enable."),
    (
        "ECRSDV",
        Kind::In,
        "Interfaces",
        "Ethernet carrier sense and data valid.",
    ),
    (
        "MDC",
        Kind::Out,
        "Interfaces",
        "Management clock of the Ethernet port.",
    ),
    (
        "MDIO",
        Kind::Io,
        "Interfaces",
        "Management data of the Ethernet port.",
    ),
    (
        "CANTX",
        Kind::Out,
        "Interfaces",
        "Transmit line of the CAN controller.",
    ),
    (
        "CANRX",
        Kind::In,
        "Interfaces",
        "Receive line of the CAN controller.",
    ),
    ("!WE", Kind::Out, "External memory", "Write enable."),
    ("!OE", Kind::Out, "External memory", "Output enable."),
    ("!CE0", Kind::Out, "External memory", "Chip enable of bank 0."),
    ("!CE1", Kind::Out, "External memory", "Chip enable of bank 1."),
    ("!BLE", Kind::Out, "External memory", "Enable of the lower byte."),
    ("!BHE", Kind::Out, "External memory", "Enable of the upper byte."),
    ("ALE", Kind::Out, "External memory", "Address latch enable."),
    (
        "RDY",
        Kind::In,
        "External memory",
        "Wait request of a slow memory.",
    ),
    ("PWMU", Kind::Out, "Motor bridge", "Bridge output of phase U."),
    ("PWMV", Kind::Out, "Motor bridge", "Bridge output of phase V."),
    ("PWMW", Kind::Out, "Motor bridge", "Bridge output of phase W."),
    ("!BRK", Kind::In, "Motor bridge", "Emergency stop of the bridge."),
    ("HALL1", Kind::In, "Motor bridge", "Position sensor 1."),
];

/// Names that differ in one look-alike character from each other or from a port's name.
const ALIKE: [Entry; 40] = [
    (
        "PAO",
        Kind::Out,
        "Motor bridge",
        "Phase A, output to the upper switch.",
    ),
    (
        "PBO",
        Kind::Out,
        "Motor bridge",
        "Phase B, output to the upper switch.",
    ),
    (
        "PCO",
        Kind::Out,
        "Motor bridge",
        "Phase C, output to the upper switch.",
    ),
    (
        "PAl",
        Kind::In,
        "Motor bridge",
        "Phase A, current of the low side.",
    ),
    (
        "PBl",
        Kind::In,
        "Motor bridge",
        "Phase B, current of the low side.",
    ),
    ("SDIO", Kind::Io, "Interfaces", "Data line of the card slot."),
    ("SDI0", Kind::In, "Interfaces", "Serial data input, port 0."),
    ("SDI1", Kind::In, "Interfaces", "Serial data input, port 1."),
    ("CLKO", Kind::Out, "Clocks", "Clock output of the loop."),
    ("CLK0", Kind::In, "Clocks", "Clock input 0."),
    ("CLK1", Kind::In, "Clocks", "Clock input 1."),
    ("CLKI", Kind::In, "Clocks", "Clock input of the loop."),
    ("TDI", Kind::In, "Debug and system", "Test data input."),
    ("TD1", Kind::Out, "Interfaces", "Transmit data, lane 1."),
    ("TDO", Kind::Out, "Debug and system", "Test data output."),
    ("TD0", Kind::Out, "Interfaces", "Transmit data, lane 0."),
    ("RX1", Kind::In, "Interfaces", "Receive data, lane 1."),
    ("RXI", Kind::Analog, "Radio", "Receive path, in phase."),
    ("RXQ", Kind::Analog, "Radio", "Receive path, quadrature."),
    ("RXO", Kind::Out, "Radio", "Receive path, detector output."),
    ("RX0", Kind::In, "Interfaces", "Receive data, lane 0."),
    ("IN1", Kind::Analog, "Analog", "Comparator input 1."),
    ("INl", Kind::Analog, "Analog", "Comparator input, low side."),
    ("INh", Kind::Analog, "Analog", "Comparator input, high side."),
    ("AI1", Kind::Analog, "Analog", "Converter input 1."),
    ("AIl", Kind::Analog, "Analog", "Converter input, low range."),
    ("AIO", Kind::Analog, "Analog", "Analog test bus."),
    ("AI0", Kind::Analog, "Analog", "Converter input 0."),
    ("S5", Kind::In, "Key matrix", "Row 5 of the key matrix."),
    ("SS", Kind::In, "Interfaces", "Select line of the serial slave."),
    ("S0", Kind::In, "Key matrix", "Row 0 of the key matrix."),
    ("SO", Kind::Out, "Interfaces", "Serial output of the slave."),
    ("S1", Kind::In, "Key matrix", "Row 1 of the key matrix."),
    ("SI", Kind::In, "Interfaces", "Serial input of the slave."),
    ("B8", Kind::Out, "Display", "Blue, bit 8."),
    ("BB", Kind::Out, "Display", "Burst blanking."),
    ("B0", Kind::Out, "Display", "Blue, bit 0."),
    ("BO", Kind::Out, "Debug and system", "Brown-out flag."),
    ("CS1", Kind::Out, "External memory", "Chip select of bank 1."),
    ("CSl", Kind::Analog, "Analog", "Current sense, low side."),
];

const SUPPLY: [Entry; 6] = [
    ("V_{SS}", Kind::Ground, POWER, "Ground of core and ports."),
    ("V_{DD}", Kind::Power, POWER, "Supply of core and ports."),
    (
        "V_{DDIO}",
        Kind::Power,
        POWER,
        "Supply of the external memory port.",
    ),
    ("V_{DDA}", Kind::Power, POWER, "Supply of the converters."),
    ("V_{SSA}", Kind::Ground, POWER, "Ground of the converters."),
    (
        "V_{BAT}",
        Kind::Power,
        POWER,
        "Supply of clock and backup registers.",
    ),
];
const POWER: &str = "Power supply";

/// Group headings by printed name.
type Groups = BTreeMap<String, String>;

const UNITS: [&str; 24] = [
    "UART0_TX",
    "UART0_RX",
    "UART1_TX",
    "UART1_RX",
    "UART1_CTS",
    "SPI0_SCK",
    "SPI0_MISO",
    "SPI0_MOSI",
    "SPI1_SCK",
    "SPI1_MISO",
    "SPI1_NSS",
    "I2C0_SDA",
    "I2C0_SCL",
    "I2C1_SDA",
    "TIM1_CH1",
    "TIM1_CH2",
    "TIM1_CH1N",
    "TIM2_CH4",
    "TIM8_BKIN",
    "ADC0_IN4",
    "ADC1_IN14",
    "LCD_SEG11",
    "LCD_SEG17",
    "CMP0_OUT",
];

/// `n` signals of a controller: supplies, special functions, ports, in blocks whose order is drawn.
fn controller(
    rng: &mut Rng,
    naming: &Naming,
    n: usize,
    alike: bool,
    columns: usize,
) -> (Vec<Signal>, Groups) {
    let mut groups = Groups::new();
    let mut make = |e: &Entry| {
        let s = naming.plain(e.0, e.1, e.3);
        groups.insert(s.name.clone(), e.2.to_owned());
        s
    };
    let mut blocks: Vec<Vec<Signal>> = Vec::new();
    let supplies = n / 8;
    for i in 0..supplies {
        let e = &SUPPLY[if i < 4 { i + 2 } else { i % 2 }];
        blocks.push(vec![make(e)]);
    }
    let mut left = n - supplies;
    if alike {
        let v: Vec<Signal> = ALIKE.iter().map(&mut make).collect();
        left -= v.len();
        blocks.extend(v.chunks(2).map(<[Signal]>::to_vec));
    } else {
        let take = SPECIAL.len().min(left * 2 / 5);
        let mut of: Vec<usize> = (0..SPECIAL.len()).collect();
        rng.shuffle(&mut of);
        of.truncate(take);
        of.sort_unstable();
        let v: Vec<Signal> = of.iter().map(|&i| make(&SPECIAL[i])).collect();
        left -= take;
        blocks.extend(v.chunks(3).map(<[Signal]>::to_vec));
    }
    let mut ports = Vec::new();
    for i in 0..left {
        let letter = ["A", "B", "C", "D", "E", "F", "G", "H", "J", "K"][i / 16];
        let bit = i % 16;
        let mut s = naming.plain(
            &format!("P{letter}{bit}"),
            Kind::Io,
            &format!("Port {letter}, bit {bit}."),
        );
        s.alts = (0..columns)
            .map(|_| {
                if rng.chance(0.6) {
                    (*rng.pick(&UNITS)).to_owned()
                } else {
                    String::new()
                }
            })
            .collect();
        groups.insert(s.name.clone(), format!("Port {letter}"));
        ports.push(s);
    }
    let mut rest = &ports[..];
    while !rest.is_empty() {
        let k = (rng.range(3, 9) as usize).min(rest.len());
        blocks.push(rest[..k].to_vec());
        rest = &rest[k..];
    }
    rng.shuffle(&mut blocks);
    let mut v = blocks.concat();
    for s in &mut v {
        s.alts.resize(columns, String::new());
    }
    groups.insert("NC".into(), "Not connected".into());
    (v, groups)
}

// --- Tables --------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Big<'a> {
    variants: &'a [usize],
    groups: Option<&'a Groups>,
    name_first: bool,
    /// Type and description, or the alternate functions.
    text: bool,
    size: f64,
    pad: f64,
    repeat: bool,
    upright: bool,
}

/// `PA10` after `PA9`.
fn natural(name: &str) -> (String, u32) {
    let plain = unsub(name).replace(['~', '{', '}', '/'], "");
    let head = plain.trim_end_matches(|c: char| c.is_ascii_digit());
    (head.to_uppercase(), plain[head.len()..].parse().unwrap_or(0))
}

struct Table {
    head: Vec<Value>,
    cols: Vec<&'static str>,
    align: Vec<&'static str>,
    rows: Vec<Value>,
    size: f64,
    pad: f64,
    repeat: bool,
}

impl Table {
    fn value(&self, rows: &[Value], caption: Option<String>) -> Value {
        let mut t = json!({"kind": "table", "cols": self.cols, "align": self.align, "head": [self.head], "rows": rows,
            "size": self.size, "pad": self.pad, "hair": 0.35, "repeat": self.repeat});
        if let Some(c) = caption {
            t["caption"] = c.into();
        }
        t
    }

    fn whole(&self, caption: Option<String>) -> Value {
        self.value(&self.rows, caption)
    }

    /// Turned by a quarter, as many rows to a page as fit across it.
    fn turned(&self, h: &House, caption: &str) -> Vec<Value> {
        let (across, down) = if h.paper == "a4" {
            (595.0, 842.0)
        } else {
            (612.0, 792.0)
        };
        let room = across - 2.0 * h.margin - 44.0;
        let row = self.size * 0.95 + 2.0 * self.pad;
        let fit = (room / row) as usize - 2;
        let mut out = Vec::new();
        let mut last: Option<Value> = None;
        for (i, chunk) in self.rows.chunks(fit).enumerate() {
            let mut rows = chunk.to_vec();
            // A table cut in pieces repeats the heading of the group that goes on.
            if let Some(g) = last.clone().filter(|_| rows[0].get("group").is_none()) {
                rows.insert(0, g);
            }
            last = chunk
                .iter()
                .rev()
                .find(|r| r.get("group").is_some())
                .cloned()
                .or(last);
            let c = if i == 0 {
                caption.to_owned()
            } else {
                format!("{caption} (continued)")
            };
            out.push(json!({"kind": "rot", "w": down - 136.0, "items": [self.value(&rows, Some(c))]}));
        }
        out
    }
}

fn big_table(h: &House, part: &Part, o: &Big) -> Table {
    let table = PinTable {
        variants: o.variants,
        ..PinTable::default()
    };
    let mut rows = rows(part, &table);
    if let Some(g) = o.groups {
        let of = |r: &Row| g.get(&r.pin.signal.name).map_or(POWER, String::as_str).to_owned();
        rows.sort_by_key(|r| (of(r), natural(&r.pin.signal.name)));
    }
    let up = |v: Value| {
        let mut v = v;
        if o.upright {
            v["up"] = true.into();
        }
        v
    };
    let numbers: Vec<Value> = if o.variants.len() == 1 {
        vec![up(c("Pin"))]
    } else {
        o.variants
            .iter()
            .map(|&v| up(c(&part.variants[v].package.printed)))
            .collect()
    };
    let n = numbers.len();
    let columns = part.variants[o.variants[0]].pins[0].signal.alts.len();
    let mut head = numbers;
    let mut cols = vec!["auto"; n];
    let mut align = vec!["c"; n];
    let at = if o.name_first { 0 } else { n };
    head.insert(at, c("Pin name"));
    cols.insert(at, "auto");
    align.insert(at, "l");
    if o.text {
        head.extend([c("Type"), c("Description")]);
        cols.extend(["auto", "1fr"]);
        align.extend(["c", "l"]);
    } else {
        head.extend((0..columns).map(|i| c(format!("ALT{i}"))));
        cols.extend(vec!["1fr"; columns]);
        align.extend(vec!["l"; columns]);
    }
    let mut body = Vec::new();
    let mut group = String::new();
    for r in &rows {
        let s = &r.pin.signal;
        if let Some(g) = o.groups {
            let own = g.get(&s.name).map_or(POWER, String::as_str);
            if own != group {
                group = own.to_owned();
                body.push(json!({"group": group}));
            }
        }
        let mut row: Vec<Value> = o
            .variants
            .iter()
            .zip(&r.numbers)
            .map(|(v, ns)| {
                ns.first()
                    .map_or_else(|| c("—"), |n| f(format!("num:{v}:{n}"), n))
            })
            .collect();
        row.insert(at, f(pin_ids(&table, &r.numbers, "name"), &s.name));
        if o.text {
            row.push(f(pin_ids(&table, &r.numbers, "type"), s.kind.word(h.words)));
            row.push(f(pin_ids(&table, &r.numbers, "function"), &s.text));
        } else {
            row.extend(s.alts.iter().map(c));
        }
        body.push(Value::from(row));
    }
    Table {
        head,
        cols,
        align,
        rows: body,
        size: o.size,
        pad: o.pad,
        repeat: o.repeat,
    }
}

// --- What a long sheet is full of -------------------------------------------------------------------------------------

const BLOCKS: [&str; 10] = [
    "CTRL", "STAT", "MASK", "TIMR", "BAUD", "PSC", "DMAC", "GATE", "TRIM", "WDOG",
];
const FIELDS: [(&str, &str); 14] = [
    ("EN", "Turns the unit on."),
    ("IE", "Enables the interrupt of the unit."),
    ("OVF", "Set by an overflow, cleared by writing 1."),
    ("DIV", "Divider of the clock, value plus one."),
    ("MODE", "Selects one of four modes."),
    ("POL", "Polarity of the output."),
    ("SRC", "Source of the trigger."),
    ("LVL", "Threshold of the queue."),
    ("ERR", "Error flag of the last transfer."),
    ("LEN", "Length of the transfer in words."),
    ("CH", "Channel the unit works for."),
    ("LOCK", "Locks the register until the next reset."),
    ("DLY", "Delay in periods of the clock."),
    ("Reserved", "Write 0."),
];

fn register(s: &mut Sheet, unit: usize, number: usize) -> Vec<Value> {
    let name = format!("{}{}", BLOCKS[number % BLOCKS.len()], unit);
    let mut bit = 31_i64;
    let mut rows = Vec::new();
    while bit >= 0 {
        let w = s.rng.range(2, 7).min(bit + 1);
        let (field, text) = *s.rng.pick(&FIELDS);
        let bits = if w == 1 {
            bit.to_string()
        } else {
            format!("{bit}:{}", bit - w + 1)
        };
        rows.push(json!([
            c(bits),
            c(field),
            c(*s.rng.pick(&["R/W", "R", "R/W1C"])),
            c(format!("0x{:X}", s.rng.range(0, (1 << w.min(8)) - 1))),
            c(text)
        ]));
        bit -= w;
    }
    vec![
        h2(format!("{name} register, offset 0x{:02X}", number * 4)),
        p(names::paragraph(&mut s.rng, 2)),
        json!({"kind": "table", "cols": ["auto", "auto", "auto", "auto", "1fr"], "align": ["c", "l", "c", "c", "l"],
            "head": [[c("Bits"), c("Field"), c("Access"), c("Reset"), c("Description")]], "rows": rows, "size": 7.5, "pad": 2.0}),
    ]
}

/// Dense characteristics of something else than what is asked: timing by speed grade.
fn timing(s: &mut Sheet, title: &str) -> Vec<Value> {
    let what = [
        "Setup time",
        "Hold time",
        "Clock period",
        "Clock high time",
        "Clock low time",
        "Output delay",
        "Output float time",
        "Data valid time",
    ];
    let of = [
        "address",
        "data",
        "chip enable",
        "write enable",
        "output enable",
        "frame signal",
    ];
    let mut rows = Vec::new();
    for (i, w) in what.iter().enumerate() {
        for (k, o) in of.iter().enumerate() {
            let a = s.rng.between(0.8, 14.0);
            let n = |v: f64| c(number(round(v, 1)));
            rows.push(json!([
                c(format!("T{}", i * 6 + k + 1)),
                c(format!("{w}, {o}")),
                n(a),
                n(a * 1.7),
                n(a * 1.3),
                n(a * 2.2),
                n(a * 1.8),
                n(a * 3.1),
                c("ns")
            ]));
        }
    }
    let head = [
        "No.",
        "Parameter",
        "Min",
        "Max",
        "Min",
        "Max",
        "Min",
        "Max",
        "Unit",
    ]
    .map(c);
    vec![
        h1(title),
        p("Grades 1, 2 and 3 from left to right. Load 30 pF, measured at half the supply."),
        json!({"kind": "table", "cols": ["auto", "1fr", "auto", "auto", "auto", "auto", "auto", "auto", "auto"],
            "align": ["c", "l", "c", "c", "c", "c", "c", "c", "c"], "head": [head], "rows": rows, "size": 5.8, "pad": 1.5, "hair": 0.35}),
    ]
}

/// Chapters of about so many pages.
fn chapters(s: &mut Sheet, pages: f64, first: usize) -> Vec<Value> {
    let titles = [
        "Clock system",
        "Serial ports",
        "Timers",
        "Converters",
        "Memory controller",
        "Direct memory access",
        "Watchdog",
        "Power management",
        "Event router",
        "Bridge control",
    ];
    let mut out = Vec::new();
    let mut left = pages;
    let mut unit = first;
    while left > 0.0 {
        out.push(page());
        out.push(h1(titles[unit % titles.len()]));
        for _ in 0..2 {
            out.push(p(names::paragraph(&mut s.rng, 5)));
        }
        out.push(blocks(&mut s.rng, &s.h));
        let n = s.rng.range(3, 6) as usize;
        for i in 0..n {
            out.extend(register(s, unit, i));
        }
        left -= 0.6 + n as f64 * 0.42;
        if unit % 3 == 1 {
            out.extend(timing(
                s,
                &format!("Timing of the {}", titles[unit % titles.len()].to_lowercase()),
            ));
            left -= 0.9;
        }
        if unit % 3 == 2 {
            out.extend(s.filler());
            left -= 0.6;
        }
        unit += 1;
    }
    out
}

fn notes(items: Vec<(String, Value)>) -> Value {
    let (marks, items): (Vec<String>, Vec<Value>) = items.into_iter().unzip();
    json!({"kind": "notes", "items": items, "marks": marks})
}

// --- The documents ----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// Packages in columns, alternate functions, tiny type.
    Columns,
    /// Repeated group headings over many pages.
    Grouped,
    Turned,
    /// Number, name, type, description by number.
    Plain,
    /// Only a map of balls.
    Map,
}

/// How a sister part's pins relate to the target's.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kin {
    /// Another pinout in a table of its own.
    Other,
    /// Two whole tables, three pins apart.
    Whole,
    /// The sister's table and a short one with the three pins that differ.
    Short,
    /// One table with a column of names per part.
    Beside,
}

struct Shape3 {
    style: Style,
    kin: Kin,
    size: f64,
    packages: Vec<Want>,
    /// Balls along a side, for a ball grid as the last package.
    balls: Option<u32>,
    pages: f64,
    rating_note: bool,
    pin_note: bool,
    alike: bool,
}

fn shape(layout: &str, i: usize, rng: &mut Rng) -> Shape3 {
    let large = || want(Family::Qfp, 100, 176);
    let mut o = Shape3 {
        style: Style::Grouped,
        kin: Kin::Other,
        size: *rng.pick(&[5.4, 5.8, 6.0]),
        packages: vec![large()],
        balls: None,
        pages: rng.between(14.0, 34.0),
        rating_note: !i.is_multiple_of(2),
        pin_note: false,
        alike: false,
    };
    match layout {
        "hard-family" => {
            o.packages.push(want(Family::Qfp, 80, 128));
            o.balls = Some([12, 10, 11, 12, 13][i]);
            o.pages = rng.between(18.0, 30.0);
            o.pin_note = i == 2;
        }
        "hard-dense" => {
            o.style = Style::Columns;
            o.size = [5.0, 5.2, 5.0, 5.4, 5.2][i];
            o.packages.push(want(Family::Qfp, 80, 128));
            o.balls = (i % 2 == 1).then_some(12);
        }
        "hard-groups" => {
            o.size = [8.0, 7.5, 8.5, 6.0, 8.0][i];
            o.balls = (i > 2).then_some(13);
            o.pin_note = i == 3;
        }
        "hard-rotated" => {
            o.style = Style::Turned;
            o.balls = i.is_multiple_of(2).then_some(11);
        }
        "hard-lookalike" => {
            o.alike = true;
            o.style = [
                Style::Plain,
                Style::Grouped,
                Style::Map,
                Style::Turned,
                Style::Plain,
            ][i];
            if i == 2 || i == 4 {
                o.packages.clear();
                o.balls = Some(12);
            }
        }
        "hard-variant" => {
            o.style = Style::Plain;
            o.kin = [Kin::Whole, Kin::Short, Kin::Beside, Kin::Whole][i];
        }
        "hard-footnote" => {
            o.style = [Style::Plain, Style::Grouped, Style::Plain][i];
            (o.rating_note, o.pin_note) = (true, true);
        }
        _ => {
            o.style = [Style::Plain, Style::Grouped, Style::Plain, Style::Plain][i];
            o.kin = [Kin::Whole, Kin::Other, Kin::Short, Kin::Other][i];
            // A worn page loses small type altogether, and that would leave nothing to ask.
            o.size = [7.0, 7.5, 7.0, 6.6][i];
            o.pages = rng.between(10.0, 14.0);
            o.rating_note = i.is_multiple_of(2);
            o.alike = i == 3;
        }
    }
    o
}

/// The same part with three pins that carry each other's signals.
fn three_apart(rng: &mut Rng, part: &Part) -> (Part, Vec<String>) {
    let mut other = part.clone();
    let pins = &mut other.variants[0].pins;
    let mut free: Vec<usize> = (0..pins.len())
        .filter(|&i| pins[i].signal.kind == Kind::Io)
        .collect();
    rng.shuffle(&mut free);
    let [a, b, d] = [free[0], free[1], free[2]];
    let was = [a, b, d].map(|i| pins[i].signal.clone());
    let [x, y, z] = was;
    (pins[a].signal, pins[b].signal, pins[d].signal) = (y, z, x);
    let mut at = [a, b, d];
    at.sort_unstable();
    let numbers = at.map(|i| pins[i].number.clone()).to_vec();
    (other, numbers)
}

pub(super) fn hard(mut s: Sheet, layout: &'static str, index: usize) -> Case {
    let o = shape(layout, index, &mut s.rng);
    s.h.numbered = true;
    s.h.words = s.rng.below(3);
    if o.alike {
        // In these faces I, l and 1 differ, and so do O and 0.
        s.h.font = (*s.rng.pick(&["Liberation Serif", "Libertinus Serif"])).into();
        s.h.figfont = "Liberation Serif".into();
    }
    let scheme = s.letters();
    let mut packages: Vec<Package> = Vec::new();
    for w in &o.packages {
        let p = package::from_table(&mut s.rng, w, scheme, false);
        if packages.iter().all(|q| q.printed != p.printed) {
            packages.push(p);
        }
    }
    if let Some(side) = o.balls {
        packages.push(package::large_grid(&mut s.rng, scheme, side));
    }
    let most = packages.iter().map(|p| p.terminals as usize).max().unwrap_or(100);
    let columns = if o.style == Style::Columns { 7 } else { 0 };
    let naming = s.naming();
    let (base, groups) = controller(&mut s.rng, &naming, most, o.alike, columns);
    let mut part = s.part_of(packages, base);
    let stem = part.number.trim_end_matches(char::is_alphabetic).to_owned();
    let mut digits = ["1", "2", "3", "5", "7"];
    s.rng.shuffle(&mut digits);
    let family: Vec<String> = digits[..3].iter().map(|d| format!("{stem}{d}")).collect();
    let own = family[0].clone();
    let sister = family[1].clone();
    part.number = own.clone();
    let mut orders = s.orders(&own, &part.variants);
    for x in &family[1..] {
        orders.extend(
            s.orders(x, &part.variants)
                .into_iter()
                .map(|o| Order { foreign: true, ..o }),
        );
    }
    orders.sort_by(|a, b| a.number.cmp(&b.number));
    part.orders = orders;
    // Any package of 100 pins or more can be the target.
    let able: Vec<usize> = (0..part.variants.len())
        .filter(|&i| part.variants[i].package.terminals >= 100)
        .collect();
    let target = if o.kin == Kin::Other && o.style != Style::Map {
        *s.rng.pick(&able)
    } else {
        0
    };

    let pins = pin_chapter(&mut s, &part, &o, &groups, target, &own, &sister);
    let mut names = family.clone();
    names.sort();
    // The sheet is the family's; only the ordering code tells which member is asked for.
    let series = Part {
        number: format!("{stem}x"),
        ..part.clone()
    };
    let mut v = s.front(&series);
    v.push(page());
    v.push(json!({"kind": "contents"}));
    v.push(page());
    v.push(h1("Device overview"));
    v.push(p(format!("This data sheet covers the {}, the {} and the {}. They differ in their pinout and in some limits; where the text names no device it holds for all.", names[0], names[1], names[2])));
    let rows: Vec<Value> = names
        .iter()
        .map(|n| {
            json!([
                c(n),
                c(format!("{} KB", s.rng.pick(&[64, 128, 256, 512]))),
                c(format!("{} MHz", s.rng.pick(&[48, 72, 96, 120]))),
                c(part
                    .variants
                    .iter()
                    .map(|v| v.package.printed.clone())
                    .collect::<Vec<_>>()
                    .join(", "))
            ])
        })
        .collect();
    v.push(json!({"kind": "table", "cols": ["auto", "auto", "auto", "auto"], "align": ["l", "c", "c", "l"], "head": [[c("Device"), c("Memory"), c("Clock"), c("Packages")]], "rows": rows}));
    let early = s.rng.chance(0.5);
    let before = if early { 0.2 } else { 0.7 };
    let order_first = s.rng.chance(0.4);
    if order_first {
        v.extend(s.ordering(&part));
    }
    v.extend(chapters(&mut s, o.pages * before, 1));
    v.extend(pins);
    v.extend(chapters(&mut s, o.pages * (1.0 - before), 6));
    v.push(page());
    v.extend(limits(&mut s, &part, &o, &own, &sister));
    v.extend(timing(&mut s, "Bus timing"));
    v.push(page());
    v.push(h1("Package information"));
    let at = s.at();
    let mut all: Vec<Vec<Value>> = (0..part.variants.len())
        .map(|i| s.mechanical(&part, i, at, false, false))
        .collect();
    // Packages of the family's smaller members, which this part does not come in.
    for w in [want(Family::Qfn, 32, 64), want(Family::Qfp, 48, 64)] {
        let mut small = part.clone();
        small.variants[0].package = package::from_table(&mut s.rng, &w, scheme, false);
        let mut m = s.mechanical(&small, 0, at, false, false);
        mute_all(&mut m);
        all.push(m);
    }
    s.rng.shuffle(&mut all);
    v.extend(all.concat());
    if !order_first {
        v.extend(s.ordering(&part));
    }
    v.push(h1("Revision history"));
    let rows: Vec<Value> = [
        "First release.",
        "Limits of the converters corrected.",
        "Package drawings added.",
        "Timing of the memory port revised.",
    ]
    .iter()
    .enumerate()
    .map(|(i, t)| json!([c(format!("{}", i + 1)), c(*t)]))
    .collect();
    v.push(json!({"kind": "table", "cols": ["auto", "1fr"], "align": ["c", "l"], "head": [[c("Revision"), c("Change")]], "rows": rows}));
    let mut case = s.finish(part, target, v, None);
    case.doc.title = series.number;
    case
}

/// Every pin drawing and table, the target's and the others'.
fn pin_chapter(
    s: &mut Sheet,
    part: &Part,
    o: &Shape3,
    groups: &Groups,
    target: usize,
    own: &str,
    sister: &str,
) -> Vec<Value> {
    let h = s.h.clone();
    let (mut kin, apart) = match o.kin {
        Kin::Other => {
            let mut other = part.clone();
            let naming = s.naming();
            for v in &mut other.variants {
                let n = v.package.terminals as usize;
                let base: Vec<Signal> = v.pins.iter().take(n).map(|x| x.signal.clone()).collect();
                for (x, signal) in v.pins.iter_mut().zip(rearrange(&mut s.rng, &naming, &base, n)) {
                    x.signal = signal;
                }
            }
            (other, Vec::new())
        }
        _ => three_apart(&mut s.rng, part),
    };
    kin.number = sister.to_owned();
    let all: Vec<usize> = (0..part.variants.len()).collect();
    let one = [target];
    let single = matches!(o.style, Style::Plain | Style::Map) || o.kin != Kin::Other;
    let big = Big {
        variants: if single { &one } else { &all },
        groups: matches!(o.style, Style::Grouped | Style::Turned | Style::Columns).then_some(groups),
        name_first: s.rng.chance(0.4),
        text: o.style != Style::Columns,
        size: o.size,
        pad: if o.size < 6.5 { 1.4 } else { 2.2 },
        repeat: s.rng.chance(0.7),
        upright: o.style == Style::Columns,
    };
    let caption = |n: &str| format!("Pin description of the {n}");
    let printed = &part.variants[target].package.printed;
    let mut lists: Vec<Vec<Value>> = Vec::new();

    if o.style == Style::Map {
        for (q, n) in [(part, own), (&kin, sister)] {
            let mut f = s.figure(q, target, None);
            f["caption"] = format!("Ball map of the {n}, {printed}, top view").into();
            let mut m = vec![h2(format!("Balls of the {n}")), f];
            if n == sister {
                mute_all(&mut m);
            }
            lists.push(m);
        }
    } else if o.kin == Kin::Short {
        // The target's table is its sister's, but for the pins of the short table.
        let mut t = big_table(&h, &kin, &big).whole(Some(format!("Pin description, {printed}")));
        mute(&mut t, &|id| of_pins(id, target, &apart));
        let rows: Vec<Value> = part.variants[target]
            .pins
            .iter()
            .filter(|x| apart.contains(&x.number))
            .map(|x| {
                let id = |k: &str| format!("pin:{target}:{}:{k}", x.number);
                json!([
                    f(format!("num:{target}:{}", x.number), &x.number),
                    f(id("name"), &x.signal.name),
                    f(id("type"), x.signal.kind.word(h.words)),
                    f(id("function"), &x.signal.text)
                ])
            })
            .collect();
        lists.push(vec![
            h2("Pin description"),
            p(format!("The table shows the {sister}. The {own} has the same pinout except for the pins listed under \"Deviations of the {own}\".")),
            t,
            h2(format!("Deviations of the {own}")),
            json!({"kind": "table", "cols": ["auto", "auto", "auto", "1fr"], "align": ["c", "l", "c", "l"],
                "head": [[c("Pin"), c("Pin name"), c("Type"), c("Description")]], "rows": rows, "size": o.size, "pad": big.pad}),
        ]);
    } else if o.kin == Kin::Beside {
        let mut head = [(own, true), (sister, false)];
        s.rng.shuffle(&mut head);
        let rows: Vec<Value> = part.variants[target]
            .pins
            .iter()
            .zip(&kin.variants[target].pins)
            .map(|(x, y)| {
                let mut r = vec![f(format!("num:{target}:{}", x.number), &x.number)];
                r.extend(head.map(|(_, mine)| {
                    if mine {
                        f(format!("pin:{target}:{}:name", x.number), &x.signal.name)
                    } else {
                        c(&y.signal.name)
                    }
                }));
                Value::from(r)
            })
            .collect();
        lists.push(vec![
            h2(format!("Pins of the {} and the {}", head[0].0, head[1].0)),
            json!({"kind": "table", "cols": ["auto", "120pt", "120pt"], "align": ["c", "l", "l"],
                "head": [[c("Pin"), c(head[0].0), c(head[1].0)]], "rows": rows, "size": o.size, "pad": big.pad}),
        ]);
    } else {
        for (q, n) in [(part, own), (&kin, sister)] {
            let mut m = vec![h2(format!("Pin description of the {n}"))];
            if n == own && o.pin_note {
                m.extend(noted_table(s, part, &big, target, own, sister));
            } else {
                let t = big_table(&h, q, &big);
                if o.style == Style::Turned {
                    m.extend(t.turned(&h, &caption(n)));
                } else {
                    m.push(t.whole(Some(caption(n))));
                }
            }
            if n == sister {
                mute_all(&mut m);
            }
            lists.push(m);
        }
    }
    s.rng.shuffle(&mut lists);

    let mut v = vec![page(), h1("Pin assignment")];
    // A drawing of the target would settle what the notes and the short table are there to ask.
    if o.style != Style::Map && !o.pin_note && o.kin != Kin::Short {
        let mut figs = Vec::new();
        for (q, n) in [(part, own), (&kin, sister)] {
            if n == own && s.rng.chance(0.5) {
                continue;
            }
            let mut f = s.figure(q, target, None);
            f["caption"] = format!("Pinout of the {n}, {printed}, top view").into();
            if n == sister {
                mute(&mut f, &|_| true);
            }
            figs.push(f);
        }
        s.rng.shuffle(&mut figs);
        v.extend(figs);
    }
    v.extend(lists.concat());
    v
}

/// The target's table as the family prints it; two pins of the target are told by notes below it.
fn noted_table(s: &mut Sheet, part: &Part, big: &Big, target: usize, own: &str, sister: &str) -> Vec<Value> {
    let mut shown = part.clone();
    let pins = &mut shown.variants[target].pins;
    let mut free: Vec<usize> = (0..pins.len())
        .filter(|&i| pins[i].signal.kind == Kind::Io)
        .collect();
    s.rng.shuffle(&mut free);
    let nc = Signal {
        alts: vec![String::new(); pins[0].signal.alts.len()],
        ..s.naming().nc()
    };
    let changed: Vec<Pin> = free[..2].iter().map(|&i| pins[i].clone()).collect();
    for &i in &free[..2] {
        pins[i].signal = nc.clone();
    }
    let decoy = pins[free[2]].clone();
    let mut t =
        big_table(&s.h, &shown, big).whole(Some(format!("Pin description of the {own} and the {sister}")));
    let mut items = Vec::new();
    for (k, x) in changed.iter().enumerate() {
        let sign = format!("({})", k + 1);
        let only = [x.number.clone()];
        mark(
            &mut t,
            &|id| id.ends_with(":name") && of_pins(id, target, &only),
            &sign,
        );
        mute(&mut t, &|id| of_pins(id, target, &only));
        let id = |field: &str| format!("pin:{target}:{}:{field}", x.number);
        items.push((
            sign,
            json!({"p": [{"t": format!("{own} only: pin ")}, {"f": format!("num:{target}:{}", x.number), "t": x.number}, {"t": " — "},
                {"f": id("name"), "t": x.signal.name}, {"t": " — "}, {"f": id("type"), "t": x.signal.kind.word(s.h.words)}, {"t": " — "},
                {"f": id("function"), "t": x.signal.text}]}),
        ));
    }
    let only = [decoy.number.clone()];
    mark(
        &mut t,
        &|id| id.ends_with(":name") && of_pins(id, target, &only),
        "(3)",
    );
    items.push((
        "(3)".into(),
        c(format!("{sister} only: pin {} is not connected.", decoy.number)),
    ));
    vec![t, notes(items)]
}

/// Ratings. With notes, one row prints the family's value and the note below it the target's.
fn limits(s: &mut Sheet, part: &Part, o: &Shape3, own: &str, sister: &str) -> Vec<Value> {
    if !o.rating_note {
        return s.ratings(part);
    }
    let whole: Vec<usize> = (0..part.ratings.len())
        .filter(|&i| {
            let r = &part.ratings[i];
            r.quantity.is_some() && !r.both && r.min.is_some() && r.max.is_some()
        })
        .collect();
    let i = *s.rng.pick(&whole);
    let other = *s
        .rng
        .pick(&whole.iter().copied().filter(|&j| j != i).collect::<Vec<_>>());
    let r = part.ratings[i].clone();
    let shifted = |r: &Rating, by: f64| {
        let v = r.max.unwrap_or_default();
        let step = if r.unit == "°C" {
            by * 10.0
        } else {
            round(v * 0.1, 1).max(0.2) * by
        };
        round(v + step, 1)
    };
    let mut family = part.clone();
    family.ratings[i].max = Some(shifted(&r, 2.0));
    let mut v = s.ratings(&family);
    let has = |v: &Value, i: usize| v.to_string().contains(&format!("\"rate:{i}:"));
    let of = |i: usize| move |id: &str| id == format!("rate:{i}:max") || id == format!("rate:{i}:val");
    let first = v.iter().position(|x| has(x, i)).expect("the row is in a table");
    let second = v
        .iter()
        .position(|x| has(x, other))
        .expect("the row is in a table");
    mark(&mut v[first], &of(i), "(1)");
    let start = format!("rate:{i}:");
    mute(&mut v[first], &|id| id.starts_with(&start));
    mark(&mut v[second], &of(other), "(2)");
    let q = &part.ratings[other];
    let mine = notes(vec![(
        "(1)".into(),
        json!({"p": [{"t": format!("For the {own} the range is ")}, {"f": format!("rate:{i}:val"), "t": one_value(&s.h, &r)}, {"t": format!(" {}.", r.unit)}]}),
    )]);
    let theirs = notes(vec![(
        "(2)".into(),
        c(format!(
            "For the {sister} the upper limit is {} {}.",
            s.h.num(shifted(q, -1.0)),
            q.unit
        )),
    )]);
    // The later one first, so that the earlier index stays right.
    let mut put = [(first, mine), (second, theirs)];
    put.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, n) in put {
        v.insert(at + 1, n);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The names of the look-alike list by what they look like.
    fn folded() -> BTreeMap<String, BTreeSet<&'static str>> {
        let mut m: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
        for e in &ALIKE {
            let k =
                e.0.replace(['I', 'l'], "1")
                    .replace('O', "0")
                    .replace('8', "B")
                    .replace('5', "S");
            m.entry(k).or_default().insert(e.0);
        }
        m
    }

    #[test]
    fn the_tier_has_forty_and_its_names_are_look_alikes() {
        assert_eq!(HARD.iter().map(|h| h.1).sum::<usize>(), 40);
        assert!(folded().values().filter(|v| v.len() > 1).count() >= 14);
    }

    #[test]
    fn a_muted_section_has_no_ids_and_keeps_its_text() {
        let mut v = json!({"mark": "page:pin:0", "rows": [[{"p": [{"f": "pin:0:17:name|pin:1:4:name", "t": "PA3"}]}]]});
        let only = ["4".to_owned()];
        assert!(of_pins("pin:0:17:name|pin:1:4:name", 1, &only));
        assert!(!of_pins("pin:0:17:name|pin:1:4:name", 0, &only));
        assert!(mark(&mut v, &|id| of_pins(id, 1, &only), "(1)"));
        mute(&mut v, &|_| true);
        assert_eq!(v, json!({"rows": [[{"p": [{"t": "PA3"}, {"t": "^{(1)}"}]}]]}));
    }

    #[test]
    fn controllers_have_every_pin_and_unique_port_names() {
        let mut rng = Rng::new(4);
        let naming = Naming {
            low: Low::Bar,
            sub: true,
            zh: false,
        };
        for (n, alike) in [(100, false), (144, true), (196, false)] {
            let (v, groups) = controller(&mut rng, &naming, n, alike, 0);
            assert_eq!(v.len(), n);
            assert!(v.iter().all(|s| groups.contains_key(&s.name)));
            let ports: BTreeSet<&str> = v
                .iter()
                .filter(|s| s.kind != Kind::Power && s.kind != Kind::Ground)
                .map(|s| s.name.as_str())
                .collect();
            let others = v
                .iter()
                .filter(|s| s.kind != Kind::Power && s.kind != Kind::Ground)
                .count();
            assert_eq!(ports.len(), others);
        }
    }
}
