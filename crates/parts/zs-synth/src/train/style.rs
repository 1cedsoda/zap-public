//! The house styles. A style is what a maker's documents have in common: page, fonts, rules, headings and their order,
//! numbering, colour, the way of drawing. `typst/train.typ` holds the page builder of the same name.
//!
//! They were modelled on the variety of the `dev` documents, none on one document; no text, logo or artwork is taken
//! over. What a sheet is about never decides its style.

use super::words::Lang;
use crate::doc::House;
use crate::names::Maker;
use crate::rng::Rng;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A part of a sheet, by which the styles order them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Pins,
    Limits,
    Data,
    Curves,
    Circuit,
    Text,
    Sizes,
    Scheme,
    Outline,
    Order,
    Packing,
    Rest,
}
use Slot::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Number {
    None,
    /// `1`, `1.1`.
    Arabic,
    /// `1.`, `1-1`.
    Point,
    Letter,
    Roman,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caption {
    None,
    /// `Table 1.` and `Figure 1.`.
    Numbered,
    /// `Fig. 1`, without table numbers.
    Figures,
}

pub struct Style {
    pub name: &'static str,
    /// Drawn for the evaluation sets only.
    pub reserved: bool,
    pub font: &'static str,
    pub headfont: &'static str,
    pub figfont: &'static str,
    /// Chinese and Japanese type beside it.
    pub han: [&'static str; 2],
    pub size: f64,
    pub accents: [&'static str; 2],
    pub paper: &'static str,
    pub margin: f64,
    pub table: &'static str,
    pub pad: f64,
    pub number: Number,
    pub caps: bool,
    pub caption: Caption,
    pub bullet: &'static str,
    pub order: [Slot; 12],
    /// Fine and coarse line of the drawings and the ends of their dimension lines.
    pub lines: (f64, f64, &'static str),
    pub frame: bool,
    pub minus: &'static str,
    pub range: &'static str,
    /// Between the two languages of a bilingual sheet.
    pub between: &'static str,
    pub subscripts: bool,
    pub makers: [Maker; 2],
}

const fn maker(name: &'static str, short: &'static str, prefix: &'static str) -> Maker {
    Maker {
        name,
        short,
        prefix,
        site: "",
    }
}

const SANS: [&str; 2] = ["Noto Sans CJK SC", "Noto Sans CJK JP"];
const SERIF: [&str; 2] = ["Noto Serif CJK SC", "Noto Serif CJK JP"];
const OLD: [&str; 2] = ["WenQuanYi Zen Hei", "IPAPGothic"];

pub const STYLES: [Style; 14] = [
    Style {
        name: "band",
        reserved: false,
        font: "Noto Sans",
        headfont: "Noto Sans",
        figfont: "Noto Sans",
        han: SANS,
        size: 8.5,
        accents: ["#00558c", "#b5121b"],
        paper: "a4",
        margin: 42.0,
        table: "colour-rules",
        pad: 3.0,
        number: Number::None,
        caps: false,
        caption: Caption::Figures,
        bullet: "•",
        order: [
            Order, Pins, Limits, Data, Curves, Text, Circuit, Sizes, Scheme, Outline, Packing, Rest,
        ],
        lines: (0.4, 0.8, "fill"),
        frame: false,
        minus: "−",
        range: " to ",
        between: " / ",
        subscripts: true,
        makers: [
            maker("Tolvaric", "tolvaric", "TVQ"),
            maker("Lumarque", "Lumarque", "LQM"),
        ],
    },
    Style {
        name: "classic",
        reserved: false,
        font: "Liberation Serif",
        headfont: "Liberation Serif",
        figfont: "Liberation Serif",
        han: SERIF,
        size: 9.5,
        accents: ["#000000", "#000000"],
        paper: "us-letter",
        margin: 52.0,
        table: "grid",
        pad: 2.4,
        number: Number::None,
        caps: true,
        caption: Caption::Numbered,
        bullet: "■",
        order: [
            Pins, Limits, Data, Text, Circuit, Curves, Scheme, Sizes, Order, Packing, Outline, Rest,
        ],
        lines: (0.3, 0.6, "open"),
        frame: false,
        minus: "–",
        range: " to ",
        between: " ",
        subscripts: true,
        makers: [
            maker("Quillmont", "QUILLMONT", "QMT"),
            maker("Bastrande", "Bastrande", "BQD"),
        ],
    },
    Style {
        name: "boxed",
        reserved: false,
        font: "Liberation Sans Narrow",
        headfont: "Liberation Sans",
        figfont: "Liberation Sans Narrow",
        han: OLD,
        size: 9.0,
        accents: ["#1b3f94", "#d3401c"],
        paper: "a4",
        margin: 40.0,
        table: "grid",
        pad: 2.2,
        number: Number::None,
        caps: false,
        caption: Caption::None,
        bullet: "◆",
        order: [
            Outline, Pins, Limits, Data, Sizes, Scheme, Order, Curves, Circuit, Text, Packing, Rest,
        ],
        lines: (0.45, 1.0, "fill"),
        frame: false,
        minus: "-",
        range: "~",
        between: " ",
        subscripts: false,
        makers: [
            maker("Kandrovar", "KANDROVAR", "KDV"),
            maker("Zerrimont", "Zerrimont", "ZMQ"),
        ],
    },
    Style {
        name: "margin",
        reserved: false,
        font: "Nimbus Sans",
        headfont: "Nimbus Sans",
        figfont: "Nimbus Sans",
        han: SANS,
        size: 9.0,
        accents: ["#000000", "#5b6670"],
        paper: "us-letter",
        margin: 46.0,
        table: "rules",
        pad: 2.8,
        number: Number::None,
        caps: false,
        caption: Caption::None,
        bullet: "–",
        order: [
            Limits, Data, Pins, Order, Text, Circuit, Curves, Scheme, Sizes, Outline, Packing, Rest,
        ],
        lines: (0.35, 0.7, "tick"),
        frame: false,
        minus: "−",
        range: " … ",
        between: " · ",
        subscripts: true,
        makers: [
            maker("Oskerfeld", "Oskerfeld", "OKF"),
            maker("Vestrigan", "vestrigan", "VGQ"),
        ],
    },
    Style {
        name: "manual",
        reserved: false,
        font: "Liberation Sans",
        headfont: "Liberation Sans",
        figfont: "Liberation Sans",
        han: SANS,
        size: 9.0,
        accents: ["#17365d", "#0a5c55"],
        paper: "a4",
        margin: 54.0,
        table: "dark",
        pad: 3.0,
        number: Number::Arabic,
        caps: false,
        caption: Caption::Numbered,
        bullet: "●",
        order: [
            Text, Pins, Limits, Data, Curves, Circuit, Sizes, Outline, Scheme, Order, Packing, Rest,
        ],
        lines: (0.45, 0.9, "fill"),
        frame: true,
        minus: "-",
        range: " to ",
        between: " / ",
        subscripts: true,
        makers: [
            maker("Nerivane", "NERIVANE", "NVX"),
            maker("Isenvale", "Isenvale", "IVQ"),
        ],
    },
    Style {
        name: "modern",
        reserved: false,
        font: "Lato",
        headfont: "Inter",
        figfont: "Inter",
        han: SANS,
        size: 9.0,
        accents: ["#008080", "#e4572e"],
        paper: "us-letter",
        margin: 60.0,
        table: "zebra",
        pad: 4.0,
        number: Number::None,
        caps: false,
        caption: Caption::None,
        bullet: "•",
        order: [
            Data, Limits, Pins, Circuit, Curves, Text, Outline, Sizes, Packing, Order, Scheme, Rest,
        ],
        lines: (0.4, 1.1, "dot"),
        frame: false,
        minus: "−",
        range: " – ",
        between: " ",
        subscripts: true,
        makers: [
            maker("Palunore", "palunore", "PNR"),
            maker("Fennoryx", "fennoryx", "FXQ"),
        ],
    },
    Style {
        name: "centre",
        reserved: false,
        font: "Nimbus Roman",
        headfont: "Nimbus Sans",
        figfont: "Nimbus Sans",
        han: SERIF,
        size: 9.0,
        accents: ["#000000", "#1a1a1a"],
        paper: "a4",
        margin: 56.0,
        table: "thin",
        pad: 2.6,
        number: Number::None,
        caps: false,
        caption: Caption::Figures,
        bullet: "·",
        order: [
            Sizes, Scheme, Limits, Data, Pins, Outline, Circuit, Curves, Text, Packing, Order, Rest,
        ],
        lines: (0.3, 0.7, "fill"),
        frame: true,
        minus: "−",
        range: " to ",
        between: " ",
        subscripts: true,
        makers: [
            maker("Murakeva", "MURAKEVA", "MKQ"),
            maker("Ombrasyn", "OMBRASYN", "OBQ"),
        ],
    },
    Style {
        name: "catalogue",
        reserved: false,
        font: "Nimbus Sans Narrow",
        headfont: "Nimbus Sans",
        figfont: "Nimbus Sans Narrow",
        han: SANS,
        size: 8.5,
        accents: ["#c8102e", "#006b3f"],
        paper: "a4-landscape",
        margin: 44.0,
        table: "tint",
        pad: 2.0,
        number: Number::None,
        caps: false,
        caption: Caption::None,
        bullet: "■",
        order: [
            Scheme, Sizes, Outline, Data, Limits, Order, Pins, Curves, Circuit, Packing, Text, Rest,
        ],
        lines: (0.35, 0.8, "fill"),
        frame: false,
        minus: "–",
        range: " to ",
        between: " / ",
        subscripts: false,
        makers: [
            maker("Drelvik", "DRELVIK", "DVK"),
            maker("Corrigane", "Corrigane", "CGQ"),
        ],
    },
    Style {
        name: "approval",
        reserved: false,
        font: "Liberation Sans",
        headfont: "Liberation Sans",
        figfont: "Liberation Sans",
        han: OLD,
        size: 9.0,
        accents: ["#000000", "#000000"],
        paper: "a4",
        margin: 48.0,
        table: "thin",
        pad: 3.2,
        number: Number::Point,
        caps: false,
        caption: Caption::None,
        bullet: "◎",
        order: [
            Text, Scheme, Outline, Sizes, Pins, Limits, Data, Circuit, Curves, Packing, Order, Rest,
        ],
        lines: (0.4, 0.6, "fill"),
        frame: false,
        minus: "-",
        range: " ~ ",
        between: " ",
        subscripts: false,
        makers: [
            maker("Halvenko", "HALVENKO", "HKV"),
            maker("Yarrowick", "YARROWICK", "YWQ"),
        ],
    },
    Style {
        name: "typewriter",
        reserved: false,
        font: "Liberation Mono",
        headfont: "Liberation Mono",
        figfont: "Liberation Mono",
        han: OLD,
        size: 8.0,
        accents: ["#000000", "#000000"],
        paper: "us-letter",
        margin: 50.0,
        table: "dashed",
        pad: 2.4,
        number: Number::Roman,
        caps: true,
        caption: Caption::Figures,
        bullet: "o",
        order: [
            Limits, Pins, Data, Circuit, Outline, Curves, Order, Scheme, Sizes, Text, Packing, Rest,
        ],
        lines: (0.3, 0.5, "open"),
        frame: false,
        minus: "-",
        range: " to ",
        between: " ",
        subscripts: false,
        makers: [
            maker("Skarnell", "SKARNELL", "SKQ"),
            maker("Wexholdt", "WEXHOLDT", "WXH"),
        ],
    },
    Style {
        name: "edge",
        reserved: false,
        font: "Ubuntu",
        headfont: "Ubuntu",
        figfont: "Ubuntu",
        han: SANS,
        size: 8.5,
        accents: ["#5a2d82", "#8a5a00"],
        paper: "a4",
        margin: 58.0,
        table: "heavy",
        pad: 2.6,
        number: Number::Letter,
        caps: false,
        caption: Caption::Numbered,
        bullet: "▪",
        order: [
            Circuit, Pins, Data, Limits, Outline, Order, Sizes, Scheme, Text, Curves, Packing, Rest,
        ],
        lines: (0.5, 1.2, "fill"),
        frame: false,
        minus: "−",
        range: " to ",
        between: " | ",
        subscripts: true,
        makers: [
            maker("Eldrivar", "eldrivar", "EVQ"),
            maker("Jostavel", "Jostavel", "JVL"),
        ],
    },
    Style {
        name: "plain",
        reserved: false,
        font: "Noto Sans",
        headfont: "Noto Serif",
        figfont: "Liberation Sans",
        han: SERIF,
        size: 8.0,
        accents: ["#333333", "#7a1f1f"],
        paper: "a4",
        margin: 50.0,
        table: "dotted",
        pad: 2.6,
        number: Number::None,
        caps: false,
        caption: Caption::None,
        bullet: "*",
        order: [
            Outline, Limits, Data, Curves, Pins, Order, Sizes, Scheme, Circuit, Packing, Text, Rest,
        ],
        lines: (0.4, 0.8, "tick"),
        frame: false,
        minus: "-",
        range: "...",
        between: " – ",
        subscripts: true,
        makers: [
            maker("Ravolind", "Ravolind", "RVQ"),
            maker("Tessalune", "tessalune", "TSQ"),
        ],
    },
    Style {
        name: "cards",
        reserved: true,
        font: "Inter",
        headfont: "URW Gothic",
        figfont: "Inter",
        han: SANS,
        size: 8.5,
        accents: ["#26323f", "#d97706"],
        paper: "a4",
        margin: 46.0,
        table: "pill",
        pad: 3.6,
        number: Number::None,
        caps: false,
        caption: Caption::None,
        bullet: "›",
        order: [
            Pins, Data, Limits, Outline, Curves, Circuit, Order, Scheme, Sizes, Packing, Text, Rest,
        ],
        lines: (0.6, 1.3, "dot"),
        frame: false,
        minus: "−",
        range: " to ",
        between: " ",
        subscripts: true,
        makers: [
            maker("Gantrillo", "gantrillo", "GTQ"),
            maker("Pirouvane", "Pirouvane", "PVQ"),
        ],
    },
    Style {
        name: "ledger",
        reserved: true,
        font: "Libertinus Serif",
        headfont: "Libertinus Serif",
        figfont: "Libertinus Serif",
        han: SERIF,
        size: 10.0,
        accents: ["#2f5d3a", "#6b3e1d"],
        paper: "us-letter",
        margin: 50.0,
        table: "columns",
        pad: 2.6,
        number: Number::Arabic,
        caps: false,
        caption: Caption::Numbered,
        bullet: "—",
        order: [
            Data, Limits, Outline, Pins, Scheme, Order, Sizes, Circuit, Text, Curves, Packing, Rest,
        ],
        lines: (0.35, 0.65, "tick"),
        frame: false,
        minus: "–",
        range: " to ",
        between: ", ",
        subscripts: true,
        makers: [
            maker("Umbrecot", "UMBRECOT", "UBQ"),
            maker("Brisomar", "Brisomar", "BMQ"),
        ],
    },
];

impl Style {
    /// Typst knows a narrow face as a stretch of its family, not as a family.
    fn stretch(&self) -> u32 {
        if self.font.ends_with(NARROW) { 75 } else { 100 }
    }

    pub fn house(&self, rng: &mut Rng, lang: Lang, accent: usize) -> House {
        let extra: BTreeMap<String, Value> = [
            ("style", json!(self.name)),
            ("cjk", json!(self.han[usize::from(lang == Lang::Ja)])),
            ("thin", json!(self.lines.0)),
            ("thick", json!(self.lines.1)),
            ("arrow", json!(self.lines.2)),
            ("bullet", json!(self.bullet)),
            ("frame", json!(self.frame)),
            ("stretch", json!(self.stretch())),
            ("flipped", json!(self.paper.ends_with(LANDSCAPE))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        House {
            font: family(self.font).into(),
            headfont: self.headfont.into(),
            figfont: family(self.figfont).into(),
            // A maker keeps its type size; now and then a sheet is set smaller to save a page.
            size: self.size - if rng.chance(0.2) { 0.5 } else { 0.0 },
            accent: self.accents[accent].into(),
            table: self.table.into(),
            pad: self.pad,
            header: String::new(),
            heading: String::new(),
            numbered: self.number != Number::None,
            h1: 1.35,
            paper: self.paper.trim_end_matches(LANDSCAPE).into(),
            margin: self.margin,
            justify: matches!(self.name, "classic" | "ledger" | "centre"),
            center: false,
            pageno: String::new(),
            wmangle: 45.0,
            minus: self.minus,
            range: self.range,
            sub: self.subscripts,
            zh: false,
            words: 0,
            extra,
        }
    }

    /// The number of a heading, or of the `sub`-th one below it; 0 is the heading itself.
    pub fn numbered(&self, main: usize, sub: usize) -> String {
        let roman = |mut n: usize| {
            let mut s = String::new();
            for (v, r) in [
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= v {
                    s.push_str(r);
                    n -= v;
                }
            }
            s
        };
        let first = match self.number {
            Number::None => return String::new(),
            Number::Arabic | Number::Point => main.to_string(),
            // After Z the letters go on as AA, AB.
            Number::Letter if main > 26 => {
                format!("A{}", char::from(b'A' + ((main - 27) % 26) as u8))
            }
            Number::Letter => char::from(b'A' + (main - 1) as u8).to_string(),
            Number::Roman => roman(main),
        };
        match (self.number, sub) {
            (Number::Arabic | Number::Letter, 0) => first,
            (_, 0) => first + ".",
            (Number::Point, _) => format!("{first}-{sub}"),
            _ => format!("{first}.{sub}"),
        }
    }
}

const NARROW: &str = " Narrow";
const LANDSCAPE: &str = "-landscape";

fn family(font: &'static str) -> &'static str {
    font.strip_suffix(NARROW).unwrap_or(font)
}

pub fn families() -> Vec<&'static str> {
    let mut v: Vec<&str> = STYLES
        .iter()
        .flat_map(|s| [family(s.font), s.headfont, family(s.figfont), s.han[0], s.han[1]])
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn twelve_styles_to_train_on_and_two_kept_apart() {
        let of = |r: bool| STYLES.iter().filter(|s| s.reserved == r).count();
        assert_eq!((of(false), of(true)), (12, 2));
        for s in &STYLES {
            let slots: BTreeSet<String> = s.order.iter().map(|x| format!("{x:?}")).collect();
            assert_eq!(slots.len(), 12, "{}", s.name);
        }
    }

    /// A reserved style that shares its maker or its order with a training style would not be new.
    #[test]
    fn no_two_styles_share_maker_order_or_table() {
        let count = |v: Vec<String>| v.into_iter().collect::<BTreeSet<_>>().len();
        assert_eq!(
            count(
                STYLES
                    .iter()
                    .flat_map(|s| s.makers.iter().map(|m| m.prefix.to_owned()))
                    .collect()
            ),
            28
        );
        assert_eq!(
            count(STYLES.iter().map(|s| format!("{:?}", s.order)).collect()),
            14
        );
        for s in STYLES.iter().filter(|s| s.reserved) {
            assert!(
                !STYLES
                    .iter()
                    .any(|t| !t.reserved && (t.table == s.table || t.headfont == s.headfont))
            );
        }
    }

    #[test]
    fn heading_numbers() {
        let of = |n: &str, a, b| STYLES.iter().find(|s| s.name == n).unwrap().numbered(a, b);
        assert_eq!(of("manual", 2, 3), "2.3");
        assert_eq!(of("approval", 2, 3), "2-3");
        assert_eq!(of("edge", 28, 0), "AB");
        assert_eq!(of("typewriter", 14, 0), "XIV.");
        assert_eq!(of("band", 4, 0), "");
    }
}
