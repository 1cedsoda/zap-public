//! The tables of a training sheet: pins, limits, dimensions, order numbers, in the words of its language.

use super::style::Style;
use super::words::{self, Lang, T};
use crate::doc::{At, House, c, conditions, digits, dim_cell, f, inch, rating_id, symbol_id, unsub, with};
use crate::names::Maker;
use crate::package::{Dim, Package};
use crate::part::{Condition, Kind, Low, Naming, Part, Pin, Rating, Signal};
use crate::rng::Rng;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Where a row of ratings is printed; its basis is what the guideline makes of that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Abs,
    Rec,
    Char,
    Spec,
    /// Stated by a cell of a value table or by the key to the number, and by no table of limits.
    Cell,
}

/// How a part gets onto the board. Nobody prints a reflow profile for a screw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mount {
    Surface,
    Leaded,
    /// No terminals at all.
    Bare,
}
pub struct Ctx {
    pub rng: Rng,
    pub h: House,
    pub st: &'static Style,
    pub lang: Lang,
    /// A chip or a module, of which other things can be said than of a pin header.
    pub circuit: bool,
    pub mount: Mount,
    pub maker: &'static Maker,
    pub low: Low,
    /// Which of several English wordings the house uses.
    pub k: usize,
    /// The Chinese beside an English text of a bilingual sheet.
    pub zh: BTreeMap<String, String>,
}

impl Ctx {
    pub fn t(&self, t: &T) -> String {
        match self.lang {
            Lang::Bi if t.zh == t.english(self.k) => t.zh.into(),
            Lang::Bi => format!("{}{}{}", t.zh, self.st.between, t.english(self.k)),
            l => t.one(l, self.k).into(),
        }
    }

    /// The words of a fact: of two languages the label takes the English.
    pub fn one(&self, t: &T) -> String {
        if self.lang == Lang::Bi {
            t.english(self.k)
        } else {
            t.one(self.lang, self.k)
        }
        .into()
    }

    pub fn cell(&self, id: impl Into<String>, t: &T) -> Value {
        let own = json!({"f": id.into(), "t": self.one(t)});
        if self.lang == Lang::Bi {
            json!({"p": [{"t": format!("{} ", t.zh)}, own]})
        } else {
            json!({"p": [own]})
        }
    }

    pub fn c(&self, t: &T) -> Value {
        c(self.t(t))
    }

    pub fn naming(&self) -> Naming {
        Naming {
            low: self.low,
            sub: self.h.sub,
            zh: false,
        }
    }

    pub fn signal(&mut self, raw: &str, kind: Kind, text: &T) -> Signal {
        let own = self.one(text);
        if self.lang == Lang::Bi {
            self.zh.insert(own.clone(), text.zh.into());
        }
        self.naming().plain(raw, kind, &own)
    }

    fn text(&self, id: String, s: &str) -> Value {
        match self.zh.get(s) {
            Some(zh) => json!({"p": [{"t": format!("{zh} ")}, {"f": id, "t": s}]}),
            None => f(id, s),
        }
    }

    pub fn flip(&mut self, p: f64) -> bool {
        self.rng.chance(p)
    }
}

pub fn table(cols: Vec<&str>, align: &str, head: Vec<Value>, rows: Vec<Vec<Value>>) -> Value {
    let align: Vec<String> = align.chars().map(String::from).collect();
    json!({"kind": "table", "cols": cols, "align": align, "head": if head.is_empty() { vec![] } else { vec![head] }, "rows": rows})
}

pub fn cap(mut v: Value, t: String) -> Value {
    v["cap"] = t.into();
    v
}

// --- Pins ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pins {
    Flat,
    NameFirst,
    /// One row for all pins of a name.
    Grouped,
    ByName,
    /// Number and name only, several sets side by side.
    Sets(usize),
    /// Lines of text: number, name, what it does.
    Prose,
}

fn numbers(ns: &[(usize, String)]) -> Value {
    let ids: Vec<String> = ns.iter().map(|(v, n)| format!("num:{v}:{n}")).collect();
    let text: Vec<&str> = ns.iter().map(|(_, n)| n.as_str()).collect();
    if ns.is_empty() {
        c("—")
    } else {
        f(ids.join("|"), text.join(", "))
    }
}

fn ids(ns: &[Vec<(usize, String)>], field: &str) -> String {
    let v: Vec<String> = ns
        .iter()
        .flatten()
        .map(|(v, n)| format!("pin:{v}:{n}:{field}"))
        .collect();
    v.join("|")
}

/// A signal with its pin numbers per package, each with the place of the pin in the package's list.
type Sorted<'a> = (&'a Signal, Vec<Vec<(usize, String)>>);

pub fn pins(
    ctx: &Ctx,
    part: &Part,
    variants: &[usize],
    form: Pins,
    kinds: Option<usize>,
    text: bool,
) -> Vec<Value> {
    if let Pins::Sets(k) = form {
        let pins = &part.variants[variants[0]].pins;
        let v = variants[0];
        let rows = pins.len().div_ceil(k);
        let one = |x: Option<&Pin>| match x {
            Some(x) => [
                f(format!("num:{v}:{}", x.number), &x.number),
                f(format!("pin:{v}:{}:name", x.number), &x.signal.name),
            ],
            None => [c(""), c("")],
        };
        let body = (0..rows)
            .map(|i| (0..k).flat_map(|s| one(pins.get(s * rows + i))).collect())
            .collect();
        let head = (0..k)
            .flat_map(|_| [ctx.c(&words::PIN), ctx.c(&words::NAME)])
            .collect();
        return vec![with(
            table(["auto", "1fr"].repeat(k), &"cl".repeat(k), head, body),
            "mark",
            format!("page:pin:{v}"),
        )];
    }
    if form == Pins::Prose {
        let rows: Vec<Value> = part.variants[variants[0]]
            .pins
            .iter()
            .map(|x| {
                let base = format!("pin:{}:{}", variants[0], x.number);
                let mut p = vec![
                    json!({"f": format!("num:{}:{}", variants[0], x.number), "t": x.number}),
                    json!({"t": "  "}),
                    json!({"f": format!("{base}:name"), "t": x.signal.name, "b": true}),
                ];
                if text && !x.signal.text.is_empty() {
                    p.push(json!({"t": "  "}));
                    p.extend(
                        ctx.text(format!("{base}:function"), &x.signal.text)["p"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
                json!({"p": p})
            })
            .collect();
        return vec![json!({"kind": "lines", "rows": rows})];
    }
    // Rows by name, a column per package.
    let mut rows: Vec<Sorted> = Vec::new();
    for (col, &v) in variants.iter().enumerate() {
        for x in &part.variants[v].pins {
            let own = (v, x.number.clone());
            let same = rows
                .iter_mut()
                .find(|(s, ns)| s.name == x.signal.name && (form == Pins::Grouped || ns[col].is_empty()));
            match same {
                Some((_, ns)) => ns[col].push(own),
                None => {
                    let mut ns = vec![Vec::new(); variants.len()];
                    ns[col].push(own);
                    rows.push((&x.signal, ns));
                }
            }
        }
    }
    if form == Pins::ByName {
        rows.sort_by_key(|(s, _)| unsub(&s.name).replace(['~', '{', '}', '/'], "").to_uppercase());
    }
    let first = matches!(form, Pins::NameFirst | Pins::Grouped);
    let many = variants.len();
    let nums: Vec<Value> = if many == 1 {
        vec![ctx.c(&words::PIN)]
    } else {
        variants
            .iter()
            .map(|v| c(&part.variants[*v].package.printed))
            .collect()
    };
    let name = ctx.c(&words::NAME);
    let mut head = if first {
        [vec![name], nums].concat()
    } else {
        [nums, vec![name]].concat()
    };
    let number_col = if form == Pins::Grouped { "62pt" } else { "auto" };
    let mut cols: Vec<&str> = if first {
        [vec!["auto"], vec![number_col; many]].concat()
    } else {
        [vec!["auto"; many], vec!["auto"]].concat()
    };
    let mut align = if first {
        format!("l{}", "c".repeat(many))
    } else {
        format!("{}l", "c".repeat(many))
    };
    if kinds.is_some() {
        head.push(ctx.c(&words::TYPE));
        cols.push("auto");
        align.push('c');
    }
    if text {
        head.push(ctx.c(&words::FUNCTION));
        cols.push("1fr");
        align.push('l');
    }
    let body = rows
        .iter()
        .map(|(s, ns)| {
            let nm = f(ids(ns, "name"), &s.name);
            let no: Vec<Value> = ns.iter().map(|n| numbers(n)).collect();
            let mut r = if first {
                [vec![nm], no].concat()
            } else {
                [no, vec![nm]].concat()
            };
            if let Some(k) = kinds {
                r.push(f(ids(ns, "type"), s.kind.word(k)));
            }
            if text {
                r.push(if s.text.is_empty() {
                    c("")
                } else {
                    ctx.text(ids(ns, "function"), &s.text)
                });
            }
            r
        })
        .collect();
    let marks: Vec<String> = variants.iter().map(|v| format!("pin:{v}")).collect();
    vec![with(
        table(cols, &align, head, body),
        "mark",
        format!("page:{}", marks.join("|")),
    )]
}

/// A column beside number and name: its heading and, for a signal, the field of the label and the text.
pub struct Beside<'a> {
    pub head: Value,
    pub of: &'a dyn Fn(&Signal) -> Option<(&'static str, String)>,
}

/// One row per pin with the bank it lies in, what it may be used for or what else it does; `k` sets side by side.
pub fn banked(ctx: &Ctx, part: &Part, k: usize, beside: &[Beside]) -> Value {
    let pins = &part.variants[0].pins;
    let width = 2 + beside.len();
    let one = |x: Option<&Pin>| {
        let Some(x) = x else {
            return vec![c(""); width];
        };
        let base = format!("pin:0:{}", x.number);
        let mut r = vec![
            f(format!("num:0:{}", x.number), &x.number),
            f(format!("{base}:name"), &x.signal.name),
        ];
        r.extend(beside.iter().map(|b| match (b.of)(&x.signal) {
            Some((field, text)) => f(format!("{base}:{field}"), text),
            None => c("–"),
        }));
        r
    };
    let rows = pins.len().div_ceil(k);
    let body = (0..rows)
        .map(|i| (0..k).flat_map(|s| one(pins.get(s * rows + i))).collect())
        .collect();
    let mut set = vec![ctx.c(&words::PIN), ctx.c(&words::NAME)];
    set.extend(beside.iter().map(|b| b.head.clone()));
    let mut cols = vec!["auto", "1.2fr"];
    cols.extend(vec!["1fr"; beside.len()]);
    let mut align = "cl".to_owned();
    align.push_str(&"c".repeat(beside.len()));
    with(
        table(cols.repeat(k), &align.repeat(k), vec![set; k].concat(), body),
        "mark",
        "page:pin:0",
    )
}
/// One column per alternate function.
pub fn alternate(ctx: &Ctx, part: &Part, variants: &[usize], size: f64) -> Value {
    let columns = part.variants[0].pins[0].signal.alts.len();
    let mut rows: Vec<Sorted> = Vec::new();
    for (col, &v) in variants.iter().enumerate() {
        for x in &part.variants[v].pins {
            let own = (v, x.number.clone());
            match rows
                .iter_mut()
                .find(|(s, ns)| s.name == x.signal.name && ns[col].is_empty())
            {
                Some((_, ns)) => ns[col].push(own),
                None => {
                    let mut ns = vec![Vec::new(); variants.len()];
                    ns[col].push(own);
                    rows.push((&x.signal, ns));
                }
            }
        }
    }
    let word = ["ALT", "AF", "MUX "][ctx.k % 3];
    let mut head: Vec<Value> = variants
        .iter()
        .map(|v| with(c(&part.variants[*v].package.printed), "up", variants.len() > 1))
        .collect();
    head.push(ctx.c(&words::NAME));
    head.extend((0..columns).map(|i| f(format!("head:alt{i}"), format!("{word}{i}"))));
    let body = rows
        .iter()
        .map(|(s, ns)| {
            let mut r: Vec<Value> = ns.iter().map(|n| numbers(n)).collect();
            r.push(f(ids(ns, "name"), &s.name));
            r.extend(s.alts.iter().enumerate().map(|(i, a)| {
                if a.is_empty() {
                    c("–")
                } else {
                    f(ids(ns, &format!("alt{i}")), a)
                }
            }));
            r.resize(ns.len() + 1 + columns, c("–"));
            r
        })
        .collect();
    let mut cols = vec!["auto"; variants.len() + 1];
    cols.extend(vec!["1fr"; columns]);
    let mut t = table(
        cols,
        &format!("{}{}", "c".repeat(variants.len()), "l".repeat(columns + 1)),
        head,
        body,
    );
    t["size"] = size.into();
    t["pad"] = 1.6.into();
    t
}

// --- Limits ----------------------------------------------------------------------------------------------------

/// As in the other sets, but the plus of `-40 ~ +85` only where it stands against a minus.
pub fn one_value(h: &House, r: &Rating) -> String {
    match (r.min, r.max) {
        (Some(a), Some(b)) if a >= 0.0 => format!("{}{}{}", h.num(a), h.range, h.num(b)),
        _ => crate::doc::one_value(h, r),
    }
}
/// The rows of a sheet and the words and places they have beside their values.
#[derive(Default)]
pub struct Rows {
    pub list: Vec<Rating>,
    pub terms: Vec<T>,
    pub tabs: Vec<Tab>,
}

pub fn at(symbol: &'static str, value: f64, unit: &'static str) -> Condition {
    Condition { symbol, value, unit }
}

impl Rows {
    /// `quantity` is empty for a row nobody asks for.
    // The arguments are the cells of a printed row, in its order.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        tab: Tab,
        quantity: &'static str,
        basis: &'static str,
        term: T,
        symbol: &'static str,
        v: [Option<f64>; 3],
        unit: &'static str,
    ) -> &mut Rating {
        self.terms.push(term);
        self.tabs.push(tab);
        self.list.push(Rating {
            quantity: (!quantity.is_empty()).then_some(quantity),
            basis,
            label: String::new(),
            symbol,
            min: v[0],
            typ: v[1],
            max: v[2],
            both: false,
            unit,
            conditions: Vec::new(),
        });
        self.list.last_mut().expect("just pushed")
    }

    pub fn has(&self, tab: Tab) -> bool {
        self.tabs.contains(&tab)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limits {
    One,
    MinMax,
    MinTypMax,
    Leaders,
}

pub fn limits(ctx: &Ctx, rows: &Rows, tab: Tab, form: Limits, symbols: bool) -> Value {
    let h = &ctx.h;
    let of: Vec<usize> = (0..rows.list.len()).filter(|i| rows.tabs[*i] == tab).collect();
    let label = |i: usize| ctx.t(&rows.terms[i]);
    if form == Limits::Leaders {
        let lines: Vec<Value> = of
            .iter()
            .map(|&i| {
                let r = &rows.list[i];
                let cond = conditions(h, r);
                let l = if cond.is_empty() {
                    label(i)
                } else {
                    format!("{} ({cond})", label(i))
                };
                json!({"l": c(l), "r": f(rating_id(r, i, "val"), format!("{} {}", one_value(h, r), r.unit))})
            })
            .collect();
        return json!({"kind": "leaders", "rows": lines});
    }
    let conds = of.iter().any(|&i| !rows.list[i].conditions.is_empty());
    let one = form == Limits::One;
    let mut cols = vec!["1.6fr"];
    let mut align = "l".to_owned();
    let mut head = vec![ctx.c(&words::PARAMETER)];
    if symbols {
        cols.push("auto");
        align.push('c');
        head.push(ctx.c(&words::SYMBOL));
    }
    if conds {
        cols.push("1.2fr");
        align.push('l');
        head.push(ctx.c(&words::CONDITIONS));
    }
    let values: &[T] = match form {
        Limits::MinMax => &[words::MIN, words::MAX],
        Limits::MinTypMax => &[words::MIN, words::TYP, words::MAX],
        _ => &[words::VALUE],
    };
    for t in values {
        cols.push(if one { "auto" } else { "44pt" });
        align.push('c');
        head.push(ctx.c(t));
    }
    // A table of single values may write the unit beside each.
    let inline = one && tab == Tab::Spec;
    if !inline {
        cols.push("auto");
        align.push('c');
        head.push(ctx.c(&words::UNIT));
    }
    let body = of
        .iter()
        .map(|&i| {
            let r = &rows.list[i];
            let mut row = vec![c(label(i))];
            if symbols {
                row.push(c(h.sym(r.symbol)));
            }
            if conds {
                row.push(c(conditions(h, r)));
            }
            let id = |x: &str| rating_id(r, i, x);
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
                Limits::MinMax => row.extend([cell("min", r.min), cell("max", r.max)]),
                Limits::MinTypMax => row.extend([cell("min", r.min), cell("typ", r.typ), cell("max", r.max)]),
                _ if inline => row.push(f(id("val"), format!("{} {}", one_value(h, r), r.unit))),
                _ => row.push(f(id("val"), one_value(h, r))),
            }
            if !inline {
                row.push(c(r.unit));
            }
            row
        })
        .collect();
    table(cols, &align, head, body)
}

// --- Dimensions --------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dims {
    MinNomMax,
    MinMax,
    /// Millimetres and inches.
    Inches,
    /// Letters across, one row.
    Strip,
    /// `4.90 ±0.10`.
    Tolerance,
}

pub fn dims(ctx: &Ctx, v: usize, p: &Package, form: Dims) -> Value {
    let h = &ctx.h;
    let letter = |d: &Dim| f(symbol_id("dim", v, d), &d.symbol);
    let id = |d: &Dim, x: &str| format!("dim:{v}:{}:{x}", d.key);
    if form == Dims::Strip {
        let head = p.dims.iter().map(letter).collect();
        let row = p
            .dims
            .iter()
            .map(|d| dim_cell(h, "dim", v, d, At::Limits, ""))
            .collect();
        let k = p.dims.len();
        let mut t = table(vec!["auto"; k], &"c".repeat(k), head, vec![row]);
        t["size"] = (h.size - 1.0).into();
        return with(t, "center", true);
    }
    if form == Dims::Tolerance {
        let rows = p
            .dims
            .iter()
            .map(|d| vec![letter(d), dim_cell(h, "dim", v, d, At::PlusMinus, "")])
            .collect();
        return with(
            table(
                vec!["auto", "80pt"],
                "cc",
                vec![ctx.c(&words::SYMBOL), c("mm")],
                rows,
            ),
            "center",
            true,
        );
    }
    let nominal = form == Dims::MinNomMax;
    let sets = if form == Dims::Inches { 2 } else { 1 };
    let per = if nominal { 3 } else { 2 };
    let names: Vec<&T> = if nominal {
        vec![&words::MIN, &words::TYP, &words::MAX]
    } else {
        vec![&words::MIN, &words::MAX]
    };
    let mut head = vec![ctx.c(&words::SYMBOL)];
    for unit in ["mm", "inch"].iter().take(sets) {
        head.extend(names.iter().map(|n| {
            c(if sets == 2 {
                format!("{} ({unit})", ctx.one(n))
            } else {
                ctx.t(n)
            })
        }));
    }
    let wide = |x: Value| with(with(x, "cs", per), "al", "c");
    let rows = p
        .dims
        .iter()
        .map(|d| {
            let mut r = vec![letter(d)];
            match (d.min, d.max) {
                (Some(a), Some(b)) => {
                    let mut x = vec![("min", a)];
                    if nominal {
                        x.push(("nom", d.nom.unwrap_or_default()));
                    }
                    x.push(("max", b));
                    r.extend(x.iter().map(|(n, x)| f(id(d, n), h.fixed(*x, 2))));
                    if sets == 2 {
                        r.extend(x.iter().map(|(_, x)| c(inch(h, *x))));
                    }
                }
                _ => {
                    let x = d.nom.unwrap_or_default();
                    r.push(wide(f(id(d, "nom"), format!("{} BSC", h.fixed(x, digits(x))))));
                    if sets == 2 {
                        r.push(wide(c(format!("{} BSC", inch(h, x)))));
                    }
                }
            }
            r
        })
        .collect();
    let k = 1 + per * sets;
    let mut t = table(vec!["auto"; k], &"c".repeat(k), head, rows);
    t["size"] = (h.size - 0.5).into();
    with(t, "center", true)
}

// --- Order numbers -------------------------------------------------------------------------------------------------

pub fn orders(ctx: &Ctx, part: &Part, packing: &[T]) -> Value {
    let head = [
        words::ORDER_CODE,
        words::PACKAGE,
        words::PIN_COUNT,
        words::PACKING,
    ]
    .iter()
    .map(|t| ctx.c(t))
    .collect();
    let rows = part
        .orders
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let p = &part.variants[o.variant].package;
            vec![
                f(format!("order:{i}:number"), &o.number),
                f(format!("order:{i}:package|pkg:{}:name", o.variant), &p.printed),
                f(format!("order:{i}:terminals"), p.terminals.to_string()),
                ctx.cell(format!("order:{i}:packing"), &packing[i]),
            ]
        })
        .collect();
    with(
        table(vec!["auto", "auto", "auto", "1fr"], "llcl", head, rows),
        "mark",
        "page:order",
    )
}
