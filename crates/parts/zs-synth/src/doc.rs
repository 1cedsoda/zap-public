//! From a part to the sections the typesetter sets: tables and figures whose cells carry the ids of the facts
//! they show. Every id is `kind:variant:key:field`; a figure that repeats a fact of a table puts `d/` in front.

use crate::package::{Dim, Package, Shape, leads, numbered_tab, round};
use crate::part::{Part, Pin, ROWS, Rating};
use crate::rng::Rng;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The look of a maker's sheets.
#[derive(Clone, Debug, Serialize)]
pub struct House {
    pub font: String,
    pub headfont: String,
    pub figfont: String,
    pub size: f64,
    pub accent: String,
    pub table: String,
    pub pad: f64,
    pub header: String,
    pub heading: String,
    pub numbered: bool,
    pub h1: f64,
    pub paper: String,
    pub margin: f64,
    pub justify: bool,
    pub center: bool,
    pub pageno: String,
    pub wmangle: f64,
    #[serde(skip)]
    pub minus: &'static str,
    #[serde(skip)]
    pub range: &'static str,
    #[serde(skip)]
    pub sub: bool,
    #[serde(skip)]
    pub zh: bool,
    #[serde(skip)]
    pub words: usize,
    /// What only the training sheets set; empty for every other set.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

const FONTS: [(&str, &str); 7] = [
    ("Liberation Sans", "Liberation Sans"),
    ("Liberation Serif", "Liberation Sans"),
    ("Liberation Serif", "Liberation Serif"),
    ("Noto Sans", "Noto Sans"),
    ("Lato", "Lato"),
    ("Inter", "Inter"),
    ("Libertinus Serif", "Liberation Sans"),
];

/// Every family the typesetter asks for. All are free: OFL, but DejaVu's own permissive licence.
pub const FAMILIES: [&str; 8] = [
    "Liberation Sans",
    "Liberation Serif",
    "Noto Sans",
    "Lato",
    "Inter",
    "Libertinus Serif",
    "DejaVu Sans",
    "Noto Sans CJK SC",
];

impl House {
    pub fn draw(rng: &mut Rng, zh: bool) -> House {
        let (font, headfont) = *rng.pick(&FONTS);
        let accent = *rng.pick(&[
            "#0b4f8a", "#b3202a", "#1f6f54", "#33383d", "#c25a00", "#4b2e83", "#00707c",
        ]);
        let s = |rng: &mut Rng, v: &[&str]| (*rng.pick(v)).to_owned();
        House {
            font: if zh {
                "Liberation Serif".into()
            } else {
                font.into()
            },
            headfont: if zh {
                "Liberation Sans".into()
            } else {
                headfont.into()
            },
            figfont: s(rng, &["Liberation Sans", "Liberation Sans", "DejaVu Sans"]),
            size: *rng.pick(&[8.5, 9.0, 9.5, 10.0]),
            accent: accent.into(),
            table: s(rng, &["grid", "grid", "tint", "dark", "rules", "zebra", "heavy"]),
            pad: *rng.pick(&[2.4, 3.0, 3.8]),
            header: s(rng, &["logo", "logo", "text", "band", "right", "plain"]),
            heading: s(rng, &["plain", "rule", "band", "accent"]),
            numbered: rng.chance(0.55),
            h1: *rng.pick(&[1.25, 1.35, 1.5]),
            paper: s(rng, &["a4", "us-letter"]),
            margin: *rng.pick(&[42.0, 50.0, 58.0]),
            justify: rng.chance(0.4),
            center: rng.chance(0.5),
            pageno: if zh {
                "zh".into()
            } else {
                s(rng, &["of", "slash", "mid", "plain"])
            },
            wmangle: *rng.pick(&[45.0, 52.0, 38.0]),
            minus: rng.pick(&["−", "−", "-", "–"]),
            range: rng.pick(&[" to ", " to ", " ~ ", " … "]),
            sub: rng.chance(0.65),
            zh,
            words: if zh { 3 } else { rng.below(3) },
            extra: BTreeMap::new(),
        }
    }

    pub fn t(&self, en: &str, zh: &str) -> String {
        if self.zh { zh } else { en }.to_owned()
    }

    /// A symbol such as `V_{DD}`, with or without its subscript.
    pub fn sym(&self, s: &str) -> String {
        if self.sub { s.to_owned() } else { unsub(s) }
    }

    pub fn num(&self, v: f64) -> String {
        number(v).replace('-', self.minus)
    }

    pub fn fixed(&self, v: f64, digits: usize) -> String {
        format!("{v:.digits$}").replace('-', self.minus)
    }
}

/// The shortest decimal.
pub fn number(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn unsub(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("_{") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let end = tail.find('}').unwrap_or(tail.len());
        out.push_str(&tail[..end]);
        rest = tail.get(end + 1..).unwrap_or("");
    }
    out + rest
}

#[derive(Serialize)]
pub struct MakerOut {
    pub name: String,
    pub short: String,
    pub logo: usize,
}

/// What the typesetter reads.
#[derive(Serialize)]
pub struct Doc {
    pub house: House,
    pub maker: MakerOut,
    pub title: String,
    pub subtitle: String,
    pub kind: String,
    pub docno: String,
    pub foot: String,
    pub date: String,
    pub lang: &'static str,
    pub watermark: String,
    pub wmsize: f64,
    pub wmgrey: u32,
    pub images: BTreeMap<String, String>,
    pub sections: Vec<Value>,
    /// The training sheets' page builders instead of the evaluation sets' own.
    #[serde(skip)]
    pub train: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

pub fn c(t: impl Into<String>) -> Value {
    json!({"p": [{"t": t.into()}]})
}

pub fn f(id: impl Into<String>, t: impl Into<String>) -> Value {
    json!({"p": [{"f": id.into(), "t": t.into()}]})
}

pub fn with(mut v: Value, key: &str, x: impl Into<Value>) -> Value {
    v[key] = x.into();
    v
}

pub fn h1(t: impl Into<String>) -> Value {
    json!({"kind": "h1", "t": t.into()})
}
pub fn h2(t: impl Into<String>) -> Value {
    json!({"kind": "h2", "t": t.into()})
}
pub fn p(t: impl Into<String>) -> Value {
    json!({"kind": "p", "c": c(t)})
}
pub fn page() -> Value {
    json!({"kind": "pagebreak"})
}
pub fn list(items: Vec<String>) -> Value {
    json!({"kind": "list", "items": items})
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Head {
    /// `NAME` and `NO.` under a common `PIN`.
    Span,
    Flat,
    /// Package names set vertically.
    Upright,
}

#[derive(Clone, Copy)]
pub struct PinTable<'a> {
    pub variants: &'a [usize],
    pub head: Head,
    pub by_name: bool,
    /// One row for all pins of a name.
    pub group: bool,
    pub name_first: bool,
    pub kind: bool,
    pub text: bool,
    pub repeat: bool,
    /// The code of the package instead of its name.
    pub codes: bool,
}

impl Default for PinTable<'_> {
    fn default() -> Self {
        PinTable {
            variants: &[0],
            head: Head::Flat,
            by_name: false,
            group: false,
            name_first: false,
            kind: true,
            text: true,
            repeat: true,
            codes: false,
        }
    }
}

pub struct Row<'a> {
    pub pin: &'a Pin,
    /// Per column the numbers.
    pub numbers: Vec<Vec<String>>,
}

/// Rows of a pin table: the pins of the first package, with their namesakes on the others.
pub fn rows<'a>(part: &'a Part, o: &PinTable) -> Vec<Row<'a>> {
    let mut out: Vec<Row> = Vec::new();
    for (col, &v) in o.variants.iter().enumerate() {
        for pin in &part.variants[v].pins {
            let same = out
                .iter_mut()
                .find(|r| r.pin.signal.name == pin.signal.name && (o.group || r.numbers[col].is_empty()));
            if let Some(r) = same {
                r.numbers[col].push(pin.number.clone());
                continue;
            }
            let mut numbers = vec![Vec::new(); o.variants.len()];
            numbers[col].push(pin.number.clone());
            out.push(Row { pin, numbers });
        }
    }
    if o.by_name {
        out.sort_by_key(|r| {
            unsub(&r.pin.signal.name)
                .replace(['~', '{', '}', '/'], "")
                .to_uppercase()
        });
    }
    out
}

pub fn pin_ids(o: &PinTable, numbers: &[Vec<String>], field: &str) -> String {
    let ids: Vec<String> = o
        .variants
        .iter()
        .zip(numbers)
        .flat_map(|(v, ns)| ns.iter().map(move |n| format!("pin:{v}:{n}:{field}")))
        .collect();
    ids.join("|")
}

/// How the exposed pad is written in a number column.
fn shown(number: &str, h: &House) -> String {
    if number == "EP" {
        h.t("EP", "EP")
    } else {
        number.to_owned()
    }
}

pub fn pin_table(h: &House, part: &Part, o: PinTable, caption: Option<String>) -> Value {
    let all = rows(part, &o);
    let n = o.variants.len();
    let label = |v: usize| {
        let p = &part.variants[v].package;
        if o.codes {
            p.code.clone()
        } else {
            p.printed.clone()
        }
    };
    let (name, no) = (h.t("Name", "名称"), h.t("No.", "序号"));
    let mut cols: Vec<String> = Vec::new();
    let mut align: Vec<&str> = Vec::new();
    let num_cols = |cols: &mut Vec<String>, align: &mut Vec<&str>| {
        for _ in 0..n {
            cols.push(if o.group { "46pt" } else { "auto" }.into());
            align.push("c");
        }
    };
    if o.name_first {
        cols.push("auto".into());
        align.push("l");
        num_cols(&mut cols, &mut align);
    } else {
        num_cols(&mut cols, &mut align);
        cols.push("auto".into());
        align.push("l");
    }
    let mut tail: Vec<Value> = Vec::new();
    if o.kind {
        cols.push("auto".into());
        align.push("c");
        tail.push(c(h.t(if h.words == 0 { "I/O" } else { "Type" }, "类型")));
    }
    if o.text {
        cols.push("1fr".into());
        align.push("l");
        tail.push(c(h.t("Description", "功能说明")));
    }
    let names_of = |up: bool| -> Vec<Value> {
        o.variants
            .iter()
            .map(|&v| {
                if up {
                    with(c(label(v)), "up", true)
                } else {
                    c(label(v))
                }
            })
            .collect()
    };
    let head: Vec<Vec<Value>> = match o.head {
        Head::Flat | Head::Upright => {
            let nums = if n == 1 && o.head == Head::Flat {
                vec![c(h.t("Pin", "引脚号"))]
            } else {
                names_of(o.head == Head::Upright)
            };
            let nm = c(h.t("Symbol", "引脚名"));
            let mut r = if o.name_first {
                [vec![nm], nums].concat()
            } else {
                [nums, vec![nm]].concat()
            };
            r.extend(tail);
            vec![r]
        }
        Head::Span => {
            let span = with(with(c(h.t("PIN", "引脚")), "cs", n + 1), "al", "c");
            let nums = if n == 1 { vec![c(no)] } else { names_of(false) };
            let mut first = vec![span];
            first.extend(tail.into_iter().map(|t| with(t, "rs", 2)));
            let second = if o.name_first {
                [vec![c(name)], nums].concat()
            } else {
                [nums, vec![c(name)]].concat()
            };
            vec![first, second]
        }
    };
    let body: Vec<Vec<Value>> = all
        .iter()
        .map(|r| {
            let s = &r.pin.signal;
            let nums: Vec<Value> = o
                .variants
                .iter()
                .zip(&r.numbers)
                .map(|(v, ns)| {
                    if ns.is_empty() {
                        return c("—");
                    }
                    let ids: Vec<String> = ns.iter().map(|n| format!("num:{v}:{n}")).collect();
                    let shown: Vec<String> = ns.iter().map(|n| shown(n, h)).collect();
                    f(ids.join("|"), shown.join(", "))
                })
                .collect();
            let nm = f(pin_ids(&o, &r.numbers, "name"), &s.name);
            let mut row = if o.name_first {
                [vec![nm], nums].concat()
            } else {
                [nums, vec![nm]].concat()
            };
            if o.kind {
                row.push(f(pin_ids(&o, &r.numbers, "type"), s.kind.word(h.words)));
            }
            if o.text {
                row.push(f(pin_ids(&o, &r.numbers, "function"), &s.text));
            }
            row
        })
        .collect();
    let mut t = json!({"kind": "table", "cols": cols, "align": align, "head": head, "rows": body, "repeat": o.repeat});
    if let Some(x) = caption {
        t["caption"] = x.into();
    }
    t
}

/// The multiplexing table of a controller: one column per package, name, one column per alternate function.
pub fn mux_table(h: &House, part: &Part, variants: &[usize], upright: bool, size: f64) -> Value {
    let o = PinTable {
        variants,
        ..PinTable::default()
    };
    let columns = part.variants[variants[0]].pins[0].signal.alts.len();
    let head_cell = |t: String| {
        if upright { with(c(t), "up", true) } else { c(t) }
    };
    let mut head: Vec<Value> = variants
        .iter()
        .map(|&v| head_cell(part.variants[v].package.printed.clone()))
        .collect();
    head.push(c("Pin name"));
    head.extend((0..columns).map(|i| c(format!("ALT{i}"))));
    let body: Vec<Vec<Value>> = rows(part, &o)
        .iter()
        .map(|r| {
            let mut row: Vec<Value> = variants
                .iter()
                .zip(&r.numbers)
                .map(|(v, ns)| {
                    ns.first()
                        .map_or_else(|| c("—"), |n| f(format!("num:{v}:{n}"), n))
                })
                .collect();
            row.push(f(pin_ids(&o, &r.numbers, "name"), &r.pin.signal.name));
            for (i, a) in r.pin.signal.alts.iter().enumerate() {
                row.push(if a.is_empty() {
                    c("")
                } else {
                    f(pin_ids(&o, &r.numbers, &format!("function{i}")), a)
                });
            }
            row
        })
        .collect();
    let mut cols = vec!["auto".to_owned(); variants.len() + 1];
    cols.extend(vec!["1fr".to_owned(); columns]);
    let align: Vec<&str> = std::iter::repeat_n("c", variants.len())
        .chain(std::iter::repeat_n("l", columns + 1))
        .collect();
    json!({"kind": "table", "cols": cols, "align": align, "head": [head], "rows": body, "size": size, "pad": 1.8, "style": if h.table == "dark" { "dark" } else { "grid" }})
}

/// One package's pins in two halves side by side.
pub fn split_table(h: &House, part: &Part, v: usize, text: bool) -> Value {
    let o = PinTable::default();
    let pins = &part.variants[v].pins;
    let half = pins.len().div_ceil(2);
    let one = |i: usize| -> Vec<Value> {
        let Some(x) = pins.get(i) else {
            return vec![c(""); if text { 3 } else { 2 }];
        };
        let ids = |field: &str| {
            pin_ids(
                &PinTable { variants: &[v], ..o },
                &[vec![x.number.clone()]],
                field,
            )
        };
        let mut r = vec![
            f(format!("num:{v}:{}", x.number), shown(&x.number, h)),
            f(ids("name"), &x.signal.name),
        ];
        if text {
            r.push(f(ids("type"), x.signal.kind.word(h.words)));
        }
        r
    };
    let body: Vec<Vec<Value>> = (0..half).map(|i| [one(i), one(i + half)].concat()).collect();
    let head = {
        let mut r = vec![c(h.t("Pin", "脚位")), c(h.t("Name", "名称"))];
        if text {
            r.push(c(h.t("Type", "类型")));
        }
        [r.clone(), r].concat()
    };
    let k = head.len();
    json!({"kind": "table", "cols": vec!["auto"; k], "align": vec!["c"; k], "head": [head], "rows": body, "center": true})
}

// --- Dimensions ------------------------------------------------------------------------------------------------

pub fn inch(h: &House, v: f64) -> String {
    h.fixed(v / 25.4, 3)
}

/// Digits that show every limit of the drawing without rounding.
pub fn digits(v: f64) -> usize {
    if (v * 100.0 - (v * 100.0).round()).abs() > 1e-6 {
        3
    } else {
        2
    }
}

/// The letter beside a number in a table. A number that stands at its line has none.
pub fn symbol_id(kind: &str, v: usize, d: &Dim) -> String {
    format!("sym:{kind}:{v}:{}", d.key)
}
pub fn dim_table(h: &House, v: usize, p: &Package, land: bool, inches: bool, nominal: bool) -> Value {
    let kind = if land { "land" } else { "dim" };
    let dims = if land { &p.lands } else { &p.dims };
    let mm = h.t("Millimetres", "毫米（mm）");
    if land {
        let body: Vec<Vec<Value>> = dims
            .iter()
            .map(|d| {
                let x = d.nom.unwrap_or_default();
                let mut r = vec![
                    f(symbol_id(kind, v, d), &d.symbol),
                    f(format!("land:{v}:{}:nom", d.key), h.fixed(x, digits(x))),
                ];
                if inches {
                    r.push(c(inch(h, x)));
                }
                r
            })
            .collect();
        let mut head = vec![c(h.t("Dim.", "代号")), c("mm")];
        if inches {
            head.push(c("inch"));
        }
        return json!({"kind": "table", "cols": vec!["auto"; head.len()], "align": vec!["c"; head.len()], "head": [head], "rows": body, "center": true});
    }
    let per = if nominal { 3 } else { 2 };
    let sets = if inches { 2 } else { 1 };
    let mut names = vec![h.t("Min.", "最小")];
    if nominal {
        names.push(h.t("Nom.", "典型"));
    }
    names.push(h.t("Max.", "最大"));
    let mut top = vec![
        with(c(h.t("Symbol", "符号")), "rs", 2),
        with(with(c(mm), "cs", per), "al", "c"),
    ];
    if inches {
        top.push(with(with(c(h.t("Inches", "英寸（inch）")), "cs", per), "al", "c"));
    }
    let second: Vec<Value> = (0..sets).flat_map(|_| names.iter().map(c)).collect();
    let body: Vec<Vec<Value>> = dims
        .iter()
        .map(|d| {
            let id = |x: &str| format!("{kind}:{v}:{}:{x}", d.key);
            let mut r = vec![f(symbol_id(kind, v, d), &d.symbol)];
            if d.min.is_none() {
                let x = d.nom.unwrap_or_default();
                r.push(with(
                    with(
                        f(
                            id("nom"),
                            format!("{} {}", h.fixed(x, digits(x)), h.t("BSC", "BSC")),
                        ),
                        "cs",
                        per,
                    ),
                    "al",
                    "c",
                ));
                if inches {
                    r.push(with(with(c(format!("{} BSC", inch(h, x))), "cs", per), "al", "c"));
                }
                return r;
            }
            let of = |d: &Dim| {
                let mut x = vec![("min", d.min)];
                if nominal {
                    x.push(("nom", d.nom));
                }
                x.push(("max", d.max));
                x
            };
            r.extend(
                of(d)
                    .into_iter()
                    .map(|(n, x)| f(id(n), h.fixed(x.unwrap_or_default(), 2))),
            );
            if inches {
                r.extend(of(d).into_iter().map(|(_, x)| c(inch(h, x.unwrap_or_default()))));
            }
            r
        })
        .collect();
    let k = 1 + per * sets;
    json!({"kind": "table", "cols": vec!["auto"; k], "align": vec!["c"; k], "head": [top, second], "rows": body, "center": true, "size": h.size - 1.0, "pad": 2.2})
}

/// Letters across, the maximum above the minimum, the unit in the first column.
pub fn dim_strip(h: &House, v: usize, p: &Package) -> Value {
    let mut head = vec![c(h.t("Unit", "单位"))];
    let mut row = vec![c("mm")];
    for d in &p.dims {
        head.push(f(symbol_id("dim", v, d), &d.symbol));
        let id = |x: &str| format!("dim:{v}:{}:{x}", d.key);
        row.push(match (d.min, d.max) {
            (Some(a), Some(b)) => json!({"stack": true, "p": [
                {"f": id("max"), "t": h.fixed(b, 2)}, {"f": id("min"), "t": h.fixed(a, 2)}]}),
            _ => f(id("nom"), h.num(d.nom.unwrap_or_default())),
        });
    }
    let k = head.len();
    json!({"kind": "table", "cols": vec!["auto"; k], "align": vec!["c"; k], "head": [head], "rows": [row], "center": true, "size": h.size - 1.5, "pad": 2.4, "style": "grid"})
}

/// How the numbers stand at a drawing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum At {
    Letters,
    /// Maximum above minimum.
    Limits,
    PlusMinus,
    /// `4.90 (0.193)`.
    Inches,
}

pub fn dim_cell(h: &House, kind: &str, v: usize, d: &Dim, at: At, prefix: &str) -> Value {
    let id = |x: &str| format!("{prefix}{kind}:{v}:{}:{x}", d.key);
    let nom = d.nom.unwrap_or_default();
    match (at, d.min, d.max) {
        (At::Letters, _, _) => c(&d.symbol),
        (At::Inches, Some(a), Some(b)) => json!({"stack": true, "p": [
            {"f": id("max"), "t": format!("{} ({})", h.fixed(b, 2), inch(h, b))},
            {"f": id("min"), "t": format!("{} ({})", h.fixed(a, 2), inch(h, a))}]}),
        (At::Inches, _, _) => f(
            id("nom"),
            format!("{} ({})", h.fixed(nom, digits(nom)), inch(h, nom)),
        ),
        (At::PlusMinus, Some(a), Some(b)) if ((b - nom) - (nom - a)).abs() < 1e-6 => {
            f(id("val"), format!("{} ±{}", h.fixed(nom, 2), h.fixed(b - nom, 2)))
        }
        (_, Some(a), Some(b)) => json!({"stack": true, "p": [
            {"f": id("max"), "t": h.fixed(b, 2)}, {"f": id("min"), "t": h.fixed(a, 2)}]}),
        _ => f(id("nom"), h.num(nom)),
    }
}

pub struct Look<'a> {
    pub at: At,
    pub numbers: bool,
    pub fig: Option<&'a str>,
    pub frame: bool,
}

/// The package drawing. `tab` and `leads` come from the outline.
pub fn outline(h: &House, v: usize, p: &Package, look: &Look) -> Value {
    let cells: serde_json::Map<String, Value> = p
        .dims
        .iter()
        .map(|d| (d.key.to_owned(), dim_cell(h, "dim", v, d, look.at, "")))
        .collect();
    let (across, along) = p.body;
    let get = |k: &str| {
        p.dims
            .iter()
            .find(|d| d.key == k)
            .and_then(|d| d.nom)
            .unwrap_or(0.3)
    };
    let (kind, g) = match p.shape {
        Shape::Dual => {
            let k = (110.0 / p.span).min(150.0 / along);
            (
                "outline-dual",
                json!({"n": p.outline.as_ref().map_or(p.terminals, |o| o.terminals), "bw": across * k, "bl": along * k, "span": p.span * k, "e": p.pitch * k,
                "b": get("b") * k, "l": get("L") * k, "ep": p.ep.map(|(x, y)| [x * k, y * k])}),
            )
        }
        Shape::Quad => {
            let k = (150.0 / p.span).min(150.0 / (along + p.span - across));
            (
                "outline-quad",
                json!({"nx": p.grid.0, "ny": p.grid.1, "bw": across * k, "bl": along * k, "span": p.span * k, "e": p.pitch * k,
                "b": get("b") * k, "l": get("L") * k, "ep": p.ep.map(|(x, y)| [x * k, y * k])}),
            )
        }
        Shape::Ball => {
            let k = (130.0 / across).min(130.0 / along);
            (
                "outline-bga",
                json!({"nx": p.grid.0, "ny": p.grid.1, "bw": across * k, "bl": along * k, "e": p.pitch * k, "b": get("b") * k}),
            )
        }
        Shape::Transistor => {
            let k = (96.0 / along).min(70.0 / across);
            let ls: Vec<Value> = leads(p)
                .iter()
                .map(|l| json!({"n": l.number, "x": l.x, "y": u8::from(l.lower), "tab": l.tab}))
                .collect();
            let adjacent = ls.iter().filter(|l| l["y"] == 1).count() > 2;
            (
                "outline-sot",
                json!({"bw": across * k, "bl": along * k, "span": p.span * k, "b": get("b") * k, "tab": along * k * 0.55, "leads": ls, "adjacent": adjacent}),
            )
        }
        Shape::Diode => {
            let k = (90.0 / across).min(60.0 / along);
            (
                "outline-diode",
                json!({"bw": across * k, "bl": along * k, "span": p.span * k, "b": get("b") * k}),
            )
        }
        Shape::Free => unreachable!("the training sheets draw it themselves"),

        Shape::Module => {
            let k = (200.0 / across).min(190.0 / along);
            let half = p.grid.1.div_ceil(2);
            let edge = (across - p.span) / 2.0;
            let first = (along - f64::from(half - 1) * p.pitch) / 2.0;
            let pins: Vec<Value> = (0..p.grid.1)
                .map(|i| {
                    let (x, row) = if i < half { (edge, i) } else { (edge + p.span, p.grid.1 - 1 - i) };
                    json!({"n": if look.numbers { (i + 1).to_string() } else { String::new() }, "x": x, "y": first + f64::from(row) * p.pitch, "first": i == 0})
                })
                .collect();
            (
                "outline-module",
                json!({"w": across, "h": along, "k": k, "pins": pins}),
            )
        }
    };
    let mut s = json!({"kind": kind, "dims": cells, "g": g, "numbers": look.numbers, "turn": look.at != At::Letters, "frame": look.frame, "mark": format!("page:dim:{v}")});
    if let Some(x) = look.fig {
        s["fig"] = x.into();
    }
    s
}

pub fn land_figure(h: &House, v: usize, p: &Package, at: At, solid: bool, fig: Option<&str>) -> Value {
    let get = |k: &str| {
        p.lands
            .iter()
            .find(|d| d.key == k)
            .and_then(|d| d.nom)
            .unwrap_or_default()
    };
    let (x, y, centres) = (get("X"), get("Y"), get("C"));
    // Lands along the lead direction are X long, Y wide.
    let mut pads: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut vert = false;
    let mut reference = 0;
    match p.shape {
        Shape::Transistor => {
            vert = true;
            for l in leads(p) {
                let w = if l.tab { p.body.1 * 0.55 } else { y };
                pads.push((
                    (l.x - 0.5) * p.body.1,
                    if l.lower { centres / 2.0 } else { -centres / 2.0 },
                    w,
                    x,
                ));
            }
        }
        Shape::Quad => {
            let (nx, ny) = (p.grid.0 as i32, p.grid.1 as i32);
            let off = |i: i32, n: i32| (f64::from(i) - f64::from(n - 1) / 2.0) * p.pitch;
            let other = centres + p.body.1 - p.body.0;
            pads.extend((0..ny).map(|i| (-centres / 2.0, off(i, ny), x, y)));
            reference = pads.len();
            pads.extend((0..ny).map(|i| (centres / 2.0, off(i, ny), x, y)));
            pads.extend(
                (0..nx).flat_map(|i| [(off(i, nx), -other / 2.0, y, x), (off(i, nx), other / 2.0, y, x)]),
            );
        }
        Shape::Dual => {
            let half = p.outline.as_ref().map_or(p.terminals, |o| o.terminals) as i32 / 2;
            let off = |i: i32| (f64::from(i) - f64::from(half - 1) / 2.0) * p.pitch;
            pads.extend((0..half).map(|i| (-centres / 2.0, off(i), x, y)));
            reference = pads.len();
            pads.extend((0..half).map(|i| (centres / 2.0, off(i), x, y)));
        }
        _ => {
            pads.push((-centres / 2.0, 0.0, x, y));
            pads.push((centres / 2.0, 0.0, x, y));
            reference = 1;
        }
    }
    let w = 2.0 * pads.iter().map(|q| q.0.abs() + q.2 / 2.0).fold(0.0, f64::max);
    let ht = 2.0 * pads.iter().map(|q| q.1.abs() + q.3 / 2.0).fold(0.0, f64::max);
    let k = (150.0 / w).min(130.0 / ht);
    if let Some((ex, ey)) = p.ep {
        pads.push((0.0, 0.0, ex, ey));
    }
    // On a transistor the drawing's X runs along the body: there the land's width.
    let keys = |d: &Dim| match (vert, d.key) {
        (true, "X") => "Y",
        (true, "Y") => "X",
        (_, k) => k,
    };
    let cells: serde_json::Map<String, Value> = p
        .lands
        .iter()
        .map(|d| (keys(d).to_owned(), dim_cell(h, "land", v, d, at, "")))
        .collect();
    let pads: Vec<Value> = pads
        .iter()
        .map(|q| json!({"x": q.0 * k, "y": q.1 * k, "w": q.2 * k, "h": q.3 * k}))
        .collect();
    let mut s = json!({"kind": "lands", "dims": cells, "solid": solid, "g": {"w": w * k, "h": ht * k, "pads": pads, "ref": reference, "vert": vert,
        "c1": -centres / 2.0 * k, "c2": centres / 2.0 * k}, "mark": format!("page:land:{v}")});
    if let Some(x) = fig {
        s["fig"] = x.into();
    }
    s
}

// --- Pin drawings ----------------------------------------------------------------------------------------------

/// How wide a name gets at a font size, roughly; margins only need an upper bound.
fn width(name: &str, size: f64) -> f64 {
    unsub(name).replace(['~', '{', '}'], "").chars().count() as f64 * size * 0.64
}

pub struct PinFigure<'a> {
    pub inside: String,
    pub title: String,
    pub fig: Option<&'a str>,
    pub frame: bool,
    pub caption: Option<String>,
    /// Whether the leads carry their numbers.
    pub numbers: bool,
    /// Names inside the body, numbers outside.
    pub swap: bool,
    /// Seen from below.
    pub mirror: bool,
}

pub fn pin_figure(rng: &mut Rng, v: usize, package: &Package, pins: &[Pin], o: &PinFigure) -> Value {
    let id = |n: &str| format!("d/pin:{v}:{n}:name");
    let ep = pins
        .iter()
        .find(|x| x.number == "EP" || (package.ep.is_some() && x.number == (pins.len()).to_string()));
    let ep_number = ep.map(|x| x.number.clone());
    let pad = ep.map(|x| f(id(&x.number), &x.signal.name));
    let cells: Vec<Value> = pins
        .iter()
        .filter(|x| Some(&x.number) != ep_number.as_ref())
        .map(|x| json!({"n": x.number, "c": f(id(&x.number), &x.signal.name)}))
        .collect();
    let longest = pins
        .iter()
        .filter(|x| Some(&x.number) != ep_number.as_ref())
        .map(|x| width(&x.signal.name, 1.0))
        .fold(0.0, f64::max);
    // The pad would cover names that stand inside.
    let swap = o.swap && ep.is_none();
    let mark1 = *rng.pick(&["dot", "circle", "notch"]);
    let lead = *rng.pick(&["box", "line"]);
    let mut s = match package.shape {
        Shape::Dual => {
            let size = if cells.len() > 40 { 6.0 } else { 7.0 };
            json!({"kind": "pins-dual", "pins": cells, "step": if cells.len() > 40 { 9.0 } else { 13.0 }, "bw": if swap { (longest * size * 2.0 + 24.0).max(90.0) } else { rng.range(64, 104) as f64 }, "margin": if swap { 28.0 } else { longest * size + 16.0 }, "size": size, "mirror": o.mirror,
                "nums": if swap { "swap" } else { rng.pick(&["in", "out"]) }, "mark1": mark1, "lead": lead, "ep": pad, "inside": if pad.is_some() || swap { "" } else { &o.inside }, "title": o.title})
        }
        Shape::Quad => {
            let n = cells.len();
            let size = if n > 100 {
                5.0
            } else if n > 48 {
                5.6
            } else {
                6.6
            };
            json!({"kind": "pins-quad", "pins": cells, "nx": package.grid.0, "ny": package.grid.1, "step": if n > 100 { 7.4 } else if n > 48 { 8.6 } else { 12.0 }, "margin": longest * size + 15.0,
                "size": size, "numsize": size - 0.6, "mark1": mark1, "lead": lead, "cut": rng.below(2), "ep": pad, "inside": o.inside})
        }
        Shape::Ball => {
            let (nx, ny) = package.grid;
            let size = if nx > 9 { 4.8 } else { 6.0 };
            let sw = (longest * size + 4.0).max(24.0);
            let balls: Vec<Value> = cells
                .iter()
                .enumerate()
                .map(|(i, x)| json!({"x": i as u32 % nx, "y": i as u32 / nx, "c": x["c"]}))
                .collect();
            json!({"kind": "ballmap", "nx": nx, "ny": ny, "sw": sw, "sh": 23.0, "size": size, "letters": &ROWS[..ny as usize], "balls": balls, "frame": *rng.pick(&["grid", "balls"])})
        }
        Shape::Transistor => {
            let ls = leads(package);
            let cells: Vec<Value> = ls
                .iter()
                .map(|l| {
                    let x = pins.iter().find(|x| x.number == l.number).expect("a pin per lead");
                    json!({"n": if o.numbers { &l.number } else { "" }, "x": l.x, "y": u8::from(l.lower), "tab": l.tab, "c": f(id(&x.number), &x.signal.name)})
                })
                .collect();
            json!({"kind": "pins-sot", "pins": cells, "tab": if ls.iter().any(|l| l.tab) { 46 } else { 0 }, "title": o.title})
        }
        Shape::Diode => {
            let band = usize::from(!pins[0].signal.name.starts_with(['K', 'C']));
            let cells: Vec<Value> = pins.iter().map(|x| json!({"n": if o.numbers { &x.number } else { "" }, "c": f(id(&x.number), &x.signal.name)})).collect();
            json!({"kind": "pins-diode", "pins": cells, "band": band})
        }
        Shape::Module | Shape::Free => json!({"kind": "gap", "pt": 1}),
    };
    s["mark"] = format!("page:pin:{v}").into();
    s["frame"] = o.frame.into();
    if let Some(x) = o.fig {
        s["fig"] = x.into();
    }
    if let Some(x) = &o.caption {
        s["caption"] = x.clone().into();
    }
    s
}

// --- Ratings and ordering ----------------------------------------------------------------------------------------

/// The columns of a rating table.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Values {
    /// One column, `−0.3 to 6.5`.
    One,
    MinMax,
    MinTypMax,
}

pub fn conditions(h: &House, r: &Rating) -> String {
    r.conditions
        .iter()
        .map(|x| format!("{} = {} {}", h.sym(x.symbol), h.num(x.value), x.unit))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn one_value(h: &House, r: &Rating) -> String {
    match (r.min, r.max) {
        (_, Some(b)) if r.both => format!("±{}", h.num(b)),
        (Some(a), Some(b)) if b > 0.0 && h.range != " to " => {
            format!("{}{}+{}", h.num(a), h.range, h.num(b))
        }
        (Some(a), Some(b)) => format!("{}{}{}", h.num(a), h.range, h.num(b)),
        (a, b) => h.num(a.or(b).or(r.typ).unwrap_or_default()),
    }
}

/// `limit` rows are not asked, but their table still belongs to the rating pages.
pub fn rating_id(r: &Rating, i: usize, field: &str) -> String {
    let kind = match (r.quantity, r.basis) {
        (Some(_), _) => "rate",
        (None, "guaranteed") => "other",
        _ => "limit",
    };
    format!("{kind}:{i}:{field}")
}
/// Rows of the basis; `index` counts over all ratings of the part, so ids stay the same in every table.
pub fn rating_table(
    h: &House,
    part: &Part,
    basis: &str,
    form: Values,
    symbols: bool,
    caption: Option<String>,
) -> Value {
    let all: Vec<(usize, &Rating)> = part
        .ratings
        .iter()
        .enumerate()
        .filter(|(_, r)| r.basis == basis)
        .collect();
    let with_conditions = all.iter().any(|(_, r)| !r.conditions.is_empty());
    let mut cols = vec!["1.6fr"];
    let mut align = vec!["l"];
    let mut head = vec![c(h.t("Parameter", "参数"))];
    if symbols {
        cols.push("auto");
        align.push("c");
        head.push(c(h.t("Symbol", "符号")));
    }
    if with_conditions {
        cols.push("1.5fr");
        align.push("l");
        head.push(c(h.t("Conditions", "测试条件")));
    }
    let values: Vec<String> = match form {
        Values::One => vec![h.t(if basis == "abs_max" { "Rating" } else { "Value" }, "数值")],
        Values::MinMax => vec![h.t("Min", "最小值"), h.t("Max", "最大值")],
        Values::MinTypMax => vec![h.t("Min", "最小值"), h.t("Typ", "典型值"), h.t("Max", "最大值")],
    };
    for x in values {
        cols.push(if form == Values::One { "auto" } else { "42pt" });
        align.push("c");
        head.push(c(x));
    }
    cols.push("auto");
    align.push("c");
    head.push(c(h.t("Unit", "单位")));
    let mut body: Vec<Vec<Value>> = Vec::new();
    for (k, (i, r)) in all.iter().enumerate() {
        let mut row = Vec::new();
        // Rows of one quantity under several conditions share the first cells.
        let same = |a: &Rating, b: &Rating| a.label == b.label && a.symbol == b.symbol;
        let first = k == 0 || !same(all[k - 1].1, r);
        let span = all[k..].iter().take_while(|(_, x)| same(x, r)).count();
        if first {
            row.push(with(c(&r.label), "rs", span));
            if symbols {
                row.push(with(c(h.sym(r.symbol)), "rs", span));
            }
        }
        if with_conditions {
            row.push(c(conditions(h, r)));
        }
        let id = |x: &str| rating_id(r, *i, x);
        let cell = |x: &str, v: Option<f64>| {
            v.map_or_else(
                || c("—"),
                |v| {
                    f(
                        id(x),
                        if r.both {
                            format!("±{}", h.num(v))
                        } else {
                            h.num(v)
                        },
                    )
                },
            )
        };
        match form {
            Values::One => row.push(f(id("val"), one_value(h, r))),
            Values::MinMax => row.extend([cell("min", r.min), cell("max", r.max)]),
            Values::MinTypMax => row.extend([cell("min", r.min), cell("typ", r.typ), cell("max", r.max)]),
        }
        // Neighbouring rows of one unit share its cell, across the quantities.
        let unit_first = k == 0 || all[k - 1].1.unit != r.unit;
        if unit_first {
            let n = all[k..].iter().take_while(|(_, x)| x.unit == r.unit).count();
            row.push(with(c(r.unit), "rs", n));
        }
        body.push(row);
    }
    let mut t = json!({"kind": "table", "cols": cols, "align": align, "head": [head], "rows": body});
    if let Some(x) = caption {
        t["caption"] = x.into();
    }
    t
}

/// Ratings as lines of dots, value and unit at the right end.
pub fn rating_leaders(h: &House, part: &Part, basis: &str) -> Value {
    let rows: Vec<Value> = part
        .ratings
        .iter()
        .enumerate()
        .filter(|(_, r)| r.basis == basis)
        .map(|(i, r)| {
            let cond = conditions(h, r);
            let label = if cond.is_empty() {
                r.label.clone()
            } else {
                format!("{} ({cond})", r.label)
            };
            let id = rating_id(r, i, "val");
            json!({"l": c(label), "r": f(id, format!("{} {}", one_value(h, r), r.unit))})
        })
        .collect();
    json!({"kind": "leaders", "rows": rows})
}

pub fn order_table(h: &House, part: &Part, marking: bool, caption: Option<String>) -> Value {
    let mut head = vec![
        c(h.t("Orderable part", "订货型号")),
        c(h.t("Package", "封装")),
        c(h.t("Pins", "引脚数")),
        c(h.t("Packing", "包装")),
    ];
    if marking {
        head.push(c(h.t("Marking", "丝印")));
    }
    let k = head.len();
    let rows: Vec<Vec<Value>> = part
        .orders
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let pk = &part.variants[o.variant].package;
            let i = if o.foreign { format!("x{i}") } else { i.to_string() };
            let mut r = vec![
                f(format!("order:{i}:number"), &o.number),
                f(format!("order:{i}:package|pkg:{}:name", o.variant), &pk.printed),
                f(
                    format!("order:{i}:terminals"),
                    (pk.terminals + u32::from(pk.outline.as_ref().is_some_and(numbered_tab))).to_string(),
                ),
                f(format!("order:{i}:packing"), &o.packing),
            ];
            if marking {
                r.push(c(o
                    .number
                    .chars()
                    .filter(char::is_ascii_alphanumeric)
                    .skip(2)
                    .take(5)
                    .collect::<String>()));
            }
            r
        })
        .collect();
    let mut t = json!({"kind": "table", "cols": vec!["auto"; k], "align": vec!["l"; k], "head": [head], "rows": rows, "mark": "page:order"});
    if let Some(x) = caption {
        t["caption"] = x.into();
    }
    t
}

/// Filler: a table of characteristics nobody asks for, a graph, a diagram.
pub fn graph(rng: &mut Rng, h: &House) -> Value {
    let curves: Vec<Vec<f64>> = (0..rng.range(1, 3))
        .map(|_| {
            let a = rng.between(8.0, 60.0);
            (0..4)
                .map(|i| (a + f64::from(i) * rng.between(4.0, 14.0)).min(98.0))
                .map(|v| round(v, 1))
                .collect()
        })
        .collect();
    json!({"kind": "graph", "curves": curves, "xt": ["0", "25", "50", "75", "100"], "yt": ["0", "20", "40", "60"], "size": 6.5,
        "xl": h.sym(rng.pick(&["T_{A} (°C)", "I_{O} (mA)", "V_{DD} (V)"])), "yl": h.sym(rng.pick(&["I_{Q} (µA)", "Efficiency (%)", "ΔV_{O} (mV)"]))})
}

pub fn blocks(rng: &mut Rng, h: &House) -> Value {
    let mut b: Vec<&str> = if h.zh {
        vec!["基准源", "振荡器", "逻辑控制", "驱动级", "保护电路", "电平转换"]
    } else {
        vec![
            "Reference",
            "Oscillator",
            "Control logic",
            "Driver",
            "Protection",
            "Level shift",
            "Filter",
            "Registers",
        ]
    };
    rng.shuffle(&mut b);
    b.truncate(6);
    json!({"kind": "blocks", "blocks": b, "ports": ["A", "B", "C", "D"], "size": 6.5})
}
