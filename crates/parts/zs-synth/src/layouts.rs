//! The layouts: which parts of a sheet stand where, and what makes each hard. Drawn from the variety of the `dev`
//! documents; no text, table or drawing of theirs is repeated.

use crate::doc::*;
use crate::names::{self, Maker};
use crate::package::{self, Letters, Package, Shape, Want};
use crate::part::*;
use crate::rng::Rng;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use zs_identity::Family;

pub mod hard;

/// Name and number of base documents in the main set, then in the labeller check.
pub const LAYOUTS: [(&str, usize, usize); 16] = [
    ("multi-package", 12, 2),
    ("symbol-strip", 8, 0),
    ("mux", 10, 2),
    ("continued", 8, 1),
    ("dual-drawing", 8, 1),
    ("quad-drawing", 8, 2),
    ("ball-map", 8, 2),
    ("discrete", 14, 1),
    ("diode", 5, 0),
    ("chinese", 9, 2),
    ("two-column", 9, 1),
    ("watermark", 7, 0),
    ("picture", 10, 2),
    ("contradictory", 8, 2),
    ("module", 8, 1),
    ("split-table", 8, 1),
];

/// What two places of a sheet say differently.
#[derive(Clone, Debug)]
pub enum Conflict {
    /// Number, the name in the table, the name in the drawing.
    Pins(Vec<(String, String, String)>),
    /// The pitch of the drawing and that of the running text.
    Pitch(f64, f64),
}

pub struct Case {
    pub doc: Doc,
    pub part: Part,
    /// Index into the variants of the part.
    pub target: usize,
    /// The number asked for, as printed.
    pub number: String,
    pub revision: String,
    pub maker: String,
    pub conflict: Option<Conflict>,
    /// Of an ordering row the sheet may leave out package, count and packing.
    pub loose: bool,
    /// The further sections of a training sheet; the evaluation sets have none and their labels stay as they are.
    pub more: Option<crate::facts::More>,
}

struct Sheet {
    rng: Rng,
    h: House,
    maker: &'static Maker,
    logo: usize,
    low: Low,
}

const SISTER: usize = 99;
const CODES: [&str; 12] = [
    "KX", "TV", "WJ", "QZ", "HB", "NU", "FY", "GD", "LV", "MR", "XE", "BK",
];

fn want(family: Family, min: u32, max: u32) -> Want {
    Want { family, min, max }
}

impl Sheet {
    fn new(seed: u64, name: &str, zh: bool) -> Sheet {
        let mut rng = Rng::stream(seed, name);
        let of: &'static [Maker] = if zh { &names::MAKERS_ZH } else { &names::MAKERS };
        let i = rng.below(of.len());
        let h = House::draw(&mut rng, zh);
        Sheet {
            low: *rng.pick(&[
                Low::Bar,
                Low::Bar,
                Low::Bar,
                Low::Hash,
                Low::Slash,
                Low::SmallN,
                Low::Suffix,
            ]),
            logo: i % 5,
            maker: &of[i],
            h,
            rng,
        }
    }

    fn naming(&self) -> Naming {
        Naming {
            low: self.low,
            sub: self.h.sub,
            zh: self.h.zh,
        }
    }

    fn numbered(&mut self, p: &Package, mut v: Vec<Signal>) -> Vec<Pin> {
        let n = v.len();
        let mut pins: Vec<Pin> = v
            .drain(..)
            .enumerate()
            .map(|(i, signal)| Pin {
                number: if p.shape == Shape::Ball {
                    let nx = p.grid.0 as usize;
                    format!("{}{}", ROWS[i / nx], i % nx + 1)
                } else {
                    (i + 1).to_string()
                },
                signal,
            })
            .collect();
        if p.ep.is_some() {
            let name = if self.h.zh {
                "散热焊盘"
            } else {
                self.rng.pick(&["Thermal pad", "EPAD", "PAD", "Exposed pad"])
            };
            pins.push(Pin {
                number: if self.rng.chance(0.4) {
                    (n + 1).to_string()
                } else {
                    "EP".into()
                },
                signal: Signal {
                    name: name.into(),
                    kind: Kind::Ground,
                    text: self.h.t(
                        "Solder to the ground plane for heat transfer.",
                        "底部散热焊盘，接地",
                    ),
                    alts: vec![String::new(); pins[0].signal.alts.len()],
                },
            });
        }
        pins
    }

    fn part(&mut self, packages: Vec<Package>, columns: usize) -> Part {
        let naming = self.naming();
        let leads = |p: &Package| p.terminals as usize;
        let largest = packages.iter().map(leads).max().unwrap_or(8);
        let base = if columns > 0 {
            ports(&mut self.rng, &naming, largest, columns)
        } else {
            signals(&mut self.rng, &naming, largest)
        };
        self.part_of(packages, base)
    }

    /// `base` for the largest package.
    fn part_of(&mut self, packages: Vec<Package>, base: Vec<Signal>) -> Part {
        let packages_are_modules = packages.iter().any(|p| p.shape == Shape::Module);
        let naming = self.naming();
        let leads = |p: &Package| p.terminals as usize;
        let largest = base.len();
        let mut codes = CODES.to_vec();
        self.rng.shuffle(&mut codes);
        let mut variants = Vec::new();
        for (i, mut p) in packages.into_iter().enumerate() {
            let own = if i == 0 && leads(&p) == largest {
                base.clone()
            } else {
                rearrange(&mut self.rng, &naming, &base, leads(&p))
            };
            p.code = codes[i].into();
            let pins = self.numbered(&p, own);
            variants.push(Variant { package: p, pins });
        }
        let number = names::part_number(&mut self.rng, self.maker);
        let class = if packages_are_modules { "module" } else { "ic" };
        let ratings = ic_ratings(&mut self.rng, self.h.zh, class);
        let orders = self.orders(&number, &variants);
        let title = (*self.rng.pick(if self.h.zh {
            &["低功耗接口控制芯片", "同步降压转换器", "多通道模拟前端"][..]
        } else {
            &[
                "Low-Power Interface Controller",
                "Compact Synchronous Converter",
                "Multi-Channel Front End",
                "Programmable System Companion",
                "Gate Control and Supervision IC",
                "Low-Noise Signal Path Device",
            ][..]
        }))
        .to_owned();
        Part {
            number,
            title,
            variants,
            ratings,
            orders,
            class,
        }
    }

    fn orders(&mut self, number: &str, variants: &[Variant]) -> Vec<Order> {
        let reels: &[(&str, &str)] = if self.h.zh {
            &[("R", "卷带 3000"), ("T", "管装 75")]
        } else {
            &[
                ("R", "Tape and reel, 3000"),
                ("T", "Tube, 75"),
                ("Y", "Tray, 160"),
            ]
        };
        let dash = *self.rng.pick(&["-", "", "/"]);
        let mut out = Vec::new();
        for (i, v) in variants.iter().enumerate() {
            let n = self.rng.range(1, 2) as usize;
            for (s, packing) in reels.iter().take(n) {
                out.push(Order {
                    number: format!("{number}{}{dash}{s}", v.package.code),
                    variant: i,
                    packing: (*packing).into(),
                    foreign: false,
                });
            }
        }
        out
    }

    fn finish(mut self, part: Part, target: usize, sections: Vec<Value>, conflict: Option<Conflict>) -> Case {
        let (y, m, d) = (
            self.rng.range(2009, 2026),
            self.rng.range(1, 12),
            self.rng.range(1, 28),
        );
        let revision = match self.rng.below(3) {
            0 => format!("Rev. {}.{}", self.rng.range(1, 4), self.rng.range(0, 9)),
            1 => format!("Rev. {}", ["A", "B", "C", "D"][self.rng.below(4)]),
            _ => format!("V{}.{}", self.rng.range(1, 3), self.rng.range(0, 5)),
        };
        let date = format!("{y}-{m:02}-{d:02}");
        let docno = format!("DS{}", self.rng.range(10_211, 98_760));
        let number = part
            .orders
            .iter()
            .find(|o| o.variant == target && !o.foreign)
            .map_or(part.number.clone(), |o| o.number.clone());
        let doc = Doc {
            maker: MakerOut {
                name: self.maker.name.into(),
                short: self.maker.short.into(),
                logo: self.logo,
            },
            title: part.number.clone(),
            subtitle: part.title.clone(),
            kind: self.h.t("Product data sheet", "产品规格书"),
            foot: format!("{docno} · {revision} · {}", self.maker.site),
            docno,
            date,
            lang: if self.h.zh { "zh" } else { "en" },
            watermark: String::new(),
            wmsize: 90.0,
            wmgrey: 150,
            images: BTreeMap::new(),
            train: false,
            extra: BTreeMap::new(),
            sections,
            house: self.h,
        };
        Case {
            doc,
            part,
            target,
            number,
            revision,
            maker: self.maker.name.into(),
            loose: false,
            more: None,
            conflict,
        }
    }

    // --- Common sections ---------------------------------------------------------------------------------------

    fn title(&self, part: &Part) -> Vec<Value> {
        vec![
            json!({"kind": "p", "c": {"p": [{"t": format!("{} — {}", part.number, part.title), "b": true}]}}),
        ]
    }

    /// First page: what it is, features, uses.
    fn front(&mut self, part: &Part) -> Vec<Value> {
        let zh = self.h.zh;
        let mut left = vec![
            h1(self.h.t("Features", "特点")),
            list(names::features(&mut self.rng, zh, 6)),
        ];
        left.push(h1(self.h.t("Applications", "应用")));
        left.push(list(names::uses(&mut self.rng, zh, 4)));
        let mut right = vec![h1(self.h.t("Description", "概述"))];
        if zh {
            right.push(p(format!(
                "{}是一款{}，外围电路简单，适用于空间受限的产品。芯片内置保护功能，故障解除后自动恢复工作。",
                part.number, part.title
            )));
        } else {
            let first = format!(
                "The {} is a {}. ",
                part.number,
                part.title.to_lowercase().replace(" ic", " IC")
            );
            right.push(p(first + &names::paragraph(&mut self.rng, 3)));
            right.push(p(names::paragraph(&mut self.rng, 3)));
        }
        let mut v = self.title(part);
        if self.h.numbered || self.rng.chance(0.4) {
            v.extend(left);
            v.extend(right);
        } else {
            v.push(json!({"kind": "side", "cols": ["1fr", "1fr"], "items": [left, right]}));
        }
        if self.rng.chance(0.6) {
            let mut b = blocks(&mut self.rng, &self.h);
            b["caption"] = self.h.t("Simplified block diagram", "功能框图").into();
            v.push(b);
        }
        v
    }

    fn filler(&mut self) -> Vec<Value> {
        if self.h.zh {
            return vec![
                h1("典型特性"),
                json!({"kind": "side", "cols": ["1fr", "1fr"], "items": [[graph(&mut self.rng, &self.h)], [graph(&mut self.rng, &self.h)]]}),
            ];
        }
        let mut v = vec![h1("Typical characteristics")];
        v.push(json!({"kind": "side", "cols": ["1fr", "1fr"], "items": [[graph(&mut self.rng, &self.h)], [graph(&mut self.rng, &self.h)]]}));
        v.push(h1("Application notes"));
        for _ in 0..self.rng.range(1, 3) {
            v.push(p(names::paragraph(&mut self.rng, 4)));
        }
        v
    }

    fn ratings(&mut self, part: &Part) -> Vec<Value> {
        let h = self.h.clone();
        let symbols = self.rng.chance(0.75);
        let form = *self.rng.pick(&[Values::One, Values::MinMax]);
        let zh = h.zh;
        let mut v = vec![h1(h.t("Absolute maximum ratings", "极限参数"))];
        if !zh {
            v.push(p(
                "Stress beyond these limits can destroy the part. They are no operating conditions.",
            ));
        }
        v.push(rating_table(&h, part, "abs_max", form, symbols, None));
        if part.ratings.iter().any(|r| r.basis == "recommended") {
            v.push(h1(h.t("Recommended operating conditions", "推荐工作条件")));
            v.push(rating_table(
                &h,
                part,
                "recommended",
                Values::MinMax,
                symbols,
                None,
            ));
        }
        v.push(h1(h.t("Electrical characteristics", "电气特性")));
        let t = if h.sub { "T_{A}" } else { "TA" };
        v.push(p(if zh {
            format!("除非另有说明，{t} = 25 °C。")
        } else {
            format!("At {t} = 25 °C unless noted.")
        }));
        v.push(rating_table(
            &h,
            part,
            "guaranteed",
            Values::MinTypMax,
            symbols,
            None,
        ));
        v
    }

    fn ordering(&mut self, part: &Part) -> Vec<Value> {
        let marking = self.rng.chance(0.4);
        vec![
            h1(self.h.t("Ordering information", "订货信息")),
            order_table(&self.h, part, marking, None),
        ]
    }

    fn outline_title(&self, v: usize, p: &Package) -> Value {
        // The code belongs to the name of the package when it stands beside it.
        let name = if p.code.is_empty() || self.h.zh {
            p.printed.clone()
        } else {
            format!("{} ({})", p.printed, p.code)
        };
        json!({"p": [{"f": format!("pkg:{v}:title"), "t": name}, {"t": self.h.t(" package outline", " 封装尺寸")}]})
    }

    /// Drawing, limits, notes and lands of one package. `at` other than letters needs no table.
    fn mechanical(&mut self, part: &Part, v: usize, at: At, strip: bool, fig: bool) -> Vec<Value> {
        let h = self.h.clone();
        let pk = &part.variants[v].package;
        let id = format!("o{v}");
        let look = Look {
            at,
            numbers: self.rng.chance(0.6) || pk.shape == Shape::Transistor,
            fig: fig.then_some(id.as_str()),
            frame: self.rng.chance(0.4),
        };
        let mut out = vec![
            json!({"kind": "h2", "t": self.outline_title(v, pk)}),
            outline(&h, v, pk, &look),
        ];
        let mut notes = Vec::new();
        if at == At::Letters {
            let (inches, nominal) = (self.rng.chance(0.4), self.rng.chance(0.6));
            out.push(if strip {
                dim_strip(&h, v, pk)
            } else {
                dim_table(&h, v, pk, false, inches, nominal)
            });
        } else {
            notes.push(c(h.t(
                if at == At::Inches {
                    "Dimensions in millimetres (inches)."
                } else {
                    "All dimensions in millimetres."
                },
                "尺寸单位：毫米。",
            )));
        }
        if let Some(s) = pk.standard.as_ref().filter(|_| self.rng.chance(0.6)) {
            notes.push(json!({"p": [{"t": h.t("Outline follows ", "外形符合 ")}, {"f": format!("std:{v}"), "t": s}]}));
        }
        notes.push(c(h.t(
            "Mould flash is not included in the body size.",
            "塑封体尺寸不含毛边。",
        )));
        let marks: Vec<String> = (1..=notes.len()).map(|i| format!("{i}.")).collect();
        out.push(json!({"kind": "notes", "items": notes, "marks": marks}));
        if !pk.lands.is_empty() && self.rng.chance(0.6) {
            let letters = self.rng.chance(0.5);
            let id = format!("l{v}");
            let solid = self.rng.chance(0.5);
            out.push(json!({"kind": "h2", "t": h.t("Recommended land pattern", "推荐焊盘")}));
            out.push(land_figure(
                &h,
                v,
                pk,
                if letters { At::Letters } else { At::Limits },
                solid,
                (fig && !letters).then_some(id.as_str()),
            ));
            if letters {
                let inches = self.rng.chance(0.3);
                out.push(dim_table(&h, v, pk, true, inches, false));
            }
        }
        out
    }

    fn figure(&mut self, part: &Part, v: usize, fig: Option<&str>) -> Value {
        let var = &part.variants[v];
        let frame = self.rng.chance(0.3);
        let view = self.h.t("top view", "顶视图");
        let caption = Some(format!("{}, {view}", var.package.printed));
        pin_figure(
            &mut self.rng,
            v,
            &var.package,
            &var.pins,
            &PinFigure {
                inside: part.number.clone(),
                title: String::new(),
                fig,
                frame,
                caption,
                numbers: true,
                swap: false,
                mirror: false,
            },
        )
    }

    /// Two rows drawn in the ways that mislead: names inside, a sister part beside it, the view from below.
    fn dual_variations(&mut self, part: &Part, index: usize) -> Vec<Value> {
        let var = &part.variants[0];
        let look = |caption: String, swap: bool, mirror: bool| PinFigure {
            inside: String::new(),
            title: String::new(),
            fig: None,
            frame: false,
            caption: Some(caption),
            numbers: true,
            swap,
            mirror,
        };
        let printed = &var.package.printed;
        match index % 4 {
            0 => {
                let o = look(format!("{printed}, top view"), true, false);
                vec![pin_figure(&mut self.rng, 0, &var.package, &var.pins, &o)]
            }
            1 | 2 => {
                let sister = loop {
                    let n = names::part_number(&mut self.rng, self.maker);
                    if n != part.number {
                        break n;
                    }
                };
                let naming = self.naming();
                let base: Vec<Signal> = var
                    .pins
                    .iter()
                    .filter(|x| x.number != "EP")
                    .map(|x| x.signal.clone())
                    .take(var.package.terminals as usize)
                    .collect();
                let mut other = var.pins.clone();
                for (x, signal) in other
                    .iter_mut()
                    .zip(rearrange(&mut self.rng, &naming, &base, base.len()))
                {
                    x.signal = signal;
                }
                let swap = self.rng.chance(0.3);
                let own = pin_figure(
                    &mut self.rng,
                    0,
                    &var.package,
                    &var.pins,
                    &look(format!("{}, top view", part.number), swap, false),
                );
                // No variant has this index, so nothing of the sister part gets into the label.
                let its = pin_figure(
                    &mut self.rng,
                    SISTER,
                    &var.package,
                    &other,
                    &look(format!("{sister}, top view"), swap, false),
                );
                let pair = if self.rng.chance(0.6) {
                    [[its], [own]]
                } else {
                    [[own], [its]]
                };
                vec![
                    p(format!(
                        "The {} and the {sister} share the {printed} package and differ in their pinout.",
                        part.number
                    )),
                    json!({"kind": "side", "cols": ["1fr", "1fr"], "align": "cc", "items": pair}),
                ]
            }
            _ => {
                let o = look(format!("{printed}, bottom view"), false, true);
                vec![pin_figure(&mut self.rng, 0, &var.package, &var.pins, &o)]
            }
        }
    }
    fn letters(&mut self) -> Letters {
        *self
            .rng
            .pick(&[Letters::Jedec, Letters::Jedec, Letters::Alphabet])
    }

    fn at(&mut self) -> At {
        *self
            .rng
            .pick(&[At::Letters, At::Limits, At::PlusMinus, At::Inches])
    }
}

fn any_ic(s: &mut Sheet, min: u32, max: u32) -> Package {
    let zh = s.h.zh;
    let scheme = s.letters();
    let family = *s.rng.pick(if max > 20 {
        &[Family::So, Family::Qfn, Family::Qfp, Family::Qfn][..]
    } else {
        &[Family::So, Family::So, Family::Son, Family::Qfn][..]
    });
    let min = if family == Family::Qfp { min.max(32) } else { min };
    let max = match family {
        Family::So => max.min(56),
        Family::Son => max.min(14),
        _ => max.max(32),
    };
    package::from_table(&mut s.rng, &want(family, min.min(max), max), scheme, zh)
}

pub fn make(seed: u64, layout: &'static str, index: usize, stream: &str) -> Case {
    let name = format!("{stream}/{layout}/{index}");
    let mut s = Sheet::new(seed, &name, layout == "chinese");
    match layout {
        l if l.starts_with("hard-") => hard::hard(s, layout, index),
        "multi-package" => multi_package(s),
        "symbol-strip" => symbol_strip(s),
        "mux" => mux(s),
        "continued" => continued(s),
        "dual-drawing" | "quad-drawing" => drawing_only(s, layout, index, false),
        "picture" => drawing_only(s, layout, index, true),
        "ball-map" => ball_map(s),
        "discrete" => discrete(s, index),
        "diode" => diode(s),
        "chinese" => chinese(s, index),
        "two-column" => two_column(s),
        "watermark" => {
            let mut c = if index.is_multiple_of(2) {
                multi_package(s)
            } else {
                split(s)
            };
            let mut r = Rng::stream(seed, &format!("{name}/mark"));
            c.doc.watermark = (*r.pick(&[
                "OBSOLETE",
                "PRELIMINARY",
                "CONFIDENTIAL",
                "NOT FOR NEW DESIGN",
                "SAMPLE COPY",
            ]))
            .into();
            c.doc.wmsize = if c.doc.watermark.len() > 12 { 50.0 } else { 78.0 };
            c.doc.wmgrey = *r.pick(&[60, 130, 170]);
            c
        }
        "contradictory" => contradictory(s, index),
        "module" => module(s),
        "split-table" => {
            s.h.table = "grid".into();
            split(s)
        }
        other => unreachable!("no layout {other}"),
    }
}

/// Two or three packages in one table, sorted by name; the package codes are explained elsewhere.
fn multi_package(mut s: Sheet) -> Case {
    let zh = s.h.zh;
    let scheme = s.letters();
    let n = *s.rng.pick(&[8, 14, 16, 20, 24]);
    let mut packages = vec![package::from_table(
        &mut s.rng,
        &want(Family::So, n, n),
        scheme,
        zh,
    )];
    let second = if n < 14 {
        want(Family::Son, 8, 10)
    } else {
        want(Family::Qfn, 16.max(n - 4), 28)
    };
    packages.push(package::from_table(&mut s.rng, &second, scheme, zh));
    if s.rng.chance(0.5) {
        let more = package::from_table(&mut s.rng, &want(Family::So, n, n + 4), scheme, zh);
        if packages.iter().all(|p| p.printed != more.printed) {
            packages.push(more);
        }
    }
    let part = s.part(packages, 0);
    let count = part.variants.len();
    let target = s.rng.below(count);
    let all: Vec<usize> = (0..count).collect();
    let mut v = s.front(&part);
    if s.rng.chance(0.5) {
        v.extend(s.ordering(&part));
    }
    let first = v.iter().any(|x| x["mark"] == "page:order");
    v.push(page());
    v.push(h1("Pin configuration and functions"));
    for i in 0..count {
        let f = s.figure(&part, i, None);
        v.push(f);
    }
    let caption = s.rng.chance(0.7).then(|| "Pin functions".to_owned());
    let (group, codes) = (s.rng.chance(0.75), s.rng.chance(0.55));
    let head = *s.rng.pick(&[Head::Span, Head::Span, Head::Flat, Head::Upright]);
    v.push(pin_table(
        &s.h,
        &part,
        PinTable {
            variants: &all,
            head,
            by_name: true,
            group,
            name_first: true,
            codes,
            ..PinTable::default()
        },
        caption,
    ));
    v.push(page());
    v.extend(s.ratings(&part));
    v.extend(s.filler());
    if !first {
        v.extend(s.ordering(&part));
    }
    v.push(page());
    v.push(h1("Mechanical data"));
    let at = s.at();
    for i in 0..count {
        v.extend(s.mechanical(&part, i, at, false, false));
    }
    s.finish(part, target, v, None)
}

/// Symbol, pin columns, description; limits in one strip under the drawing, with HE and bp.
fn symbol_strip(mut s: Sheet) -> Case {
    let n = *s.rng.pick(&[14, 16, 20, 24, 28]);
    let mut packages = Vec::new();
    for _ in 0..s.rng.range(1, 2) {
        let p = package::from_table(&mut s.rng, &want(Family::So, n, n), Letters::Span, false);
        if packages.iter().all(|q: &Package| q.printed != p.printed) {
            packages.push(p);
        }
    }
    let q = package::from_table(
        &mut s.rng,
        &want(Family::Qfn, 16.max(n - 4), 32),
        Letters::Span,
        false,
    );
    packages.push(q);
    s.h.header = "text".into();
    s.h.sub = true;
    let part = s.part(packages, 0);
    let count = part.variants.len();
    let target = s.rng.below(count);
    let all: Vec<usize> = (0..count).collect();
    let mut v = s.front(&part);
    v.extend(s.ordering(&part));
    v.push(h1("Pinning"));
    v.push(pin_table(
        &s.h,
        &part,
        PinTable {
            variants: &all,
            name_first: true,
            kind: false,
            ..PinTable::default()
        },
        None,
    ));
    for i in 0..count {
        let f = s.figure(&part, i, None);
        v.push(f);
    }
    v.extend(s.ratings(&part));
    v.push(h1("Package outline"));
    for i in 0..count {
        v.extend(s.mechanical(&part, i, At::Letters, true, false));
    }
    s.finish(part, target, v, None)
}

/// A controller's multiplexing table over several pages in small type.
fn mux(mut s: Sheet) -> Case {
    let scheme = s.letters();
    let mut packages = vec![package::from_table(
        &mut s.rng,
        &want(Family::Qfp, 64, 144),
        scheme,
        false,
    )];
    let n = packages[0].terminals;
    packages.push(package::from_table(
        &mut s.rng,
        &want(Family::Qfp, 48, n.min(80)),
        scheme,
        false,
    ));
    packages.push(package::from_table(
        &mut s.rng,
        &want(Family::Qfn, 32, 64),
        scheme,
        false,
    ));
    if packages[0].printed == packages[1].printed {
        packages.remove(1);
    }
    let columns = s.rng.range(5, 8) as usize;
    let part = s.part(packages, columns);
    let count = part.variants.len();
    let target = s.rng.below(count);
    let all: Vec<usize> = (0..count).collect();
    let mut v = s.front(&part);
    v.push(page());
    v.push(h1("Signal multiplexing and pin assignments"));
    v.push(p("The table lists the signals of every pin. The port control register selects the function; ALT0 is active after reset."));
    let (upright, size) = (s.rng.chance(0.6), if columns > 6 { 5.2 } else { 5.8 });
    v.push(mux_table(&s.h, &part, &all, upright, size));
    if s.rng.chance(0.5) {
        let f = s.figure(&part, target, None);
        v.push(f);
    }
    v.extend(s.ratings(&part));
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("Package information"));
    let at = s.at();
    v.extend(s.mechanical(&part, target, at, false, false));
    s.finish(part, target, v, None)
}

/// One long table whose head is not repeated on the following pages.
fn continued(mut s: Sheet) -> Case {
    let scheme = s.letters();
    let pk = package::from_table(&mut s.rng, &want(Family::Qfp, 64, 128), scheme, false);
    let part = s.part(vec![pk], 0);
    let mut v = s.front(&part);
    v.push(h1("Pin description"));
    let (name_first, by_name) = (s.rng.chance(0.4), s.rng.chance(0.3));
    s.h.words = *s.rng.pick(&[0, 2]);
    v.push(pin_table(
        &s.h,
        &part,
        PinTable {
            repeat: false,
            name_first,
            by_name,
            ..PinTable::default()
        },
        None,
    ));
    let words = if s.h.words == 0 {
        "I = input, O = output, P = supply, G = ground, A = analog."
    } else {
        "DI = digital input, DO = digital output, DIO = both, AIO = analog, PWR = supply."
    };
    v.push(json!({"kind": "notes", "items": [words], "marks": ["(1)"]}));
    v.extend(s.ratings(&part));
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("Package information"));
    let at = s.at();
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, None)
}

/// The pins stand only in the drawing; the text names signals without their numbers.
fn drawing_only(mut s: Sheet, layout: &'static str, index: usize, picture: bool) -> Case {
    let scheme = s.letters();
    let wanted = match (layout, s.rng.below(2)) {
        ("quad-drawing", _) => want(*s.rng.pick(&[Family::Qfn, Family::Qfp]), 32, 100),
        ("picture", 0) => want(Family::Qfn, 16, 48),
        _ => want(*s.rng.pick(&[Family::So, Family::So, Family::Son]), 8, 28),
    };
    let pk = package::from_table(&mut s.rng, &wanted, scheme, false);
    let part = s.part(vec![pk], 0);
    let mut v = s.front(&part);
    v.push(h1("Pin configuration"));
    if layout == "dual-drawing" {
        v.extend(s.dual_variations(&part, index));
    } else {
        let f = s.figure(&part, 0, picture.then_some("p0"));
        v.push(f);
    }
    v.push(h1("Signals"));
    let mut seen: Vec<&str> = Vec::new();
    let mut items = Vec::new();
    for x in &part.variants[0].pins {
        if !seen.contains(&x.signal.text.as_str()) && x.signal.kind != Kind::None && items.len() < 14 {
            seen.push(&x.signal.text);
            // The entry stands for every pin of this name, and for no other member of a group.
            let ids: Vec<String> = part.variants[0]
                .pins
                .iter()
                .filter(|y| y.signal.name == x.signal.name)
                .map(|y| format!("pin:0:{}:function", y.number))
                .collect();
            items.push(json!({"h": c(&x.signal.name), "d": {"p": [{"t": "— "}, {"f": ids.join("|"), "t": x.signal.text}]}}));
        }
    }
    s.rng.shuffle(&mut items);
    v.push(json!({"kind": "prose-pins", "rows": items}));
    v.extend(s.ratings(&part));
    if s.rng.chance(0.6) {
        v.extend(s.filler());
    }
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("Package drawing"));
    let at = if picture {
        *s.rng.pick(&[At::Limits, At::PlusMinus, At::Inches])
    } else {
        s.at()
    };
    v.extend(s.mechanical(&part, 0, at, false, picture));
    s.finish(part, 0, v, None)
}

/// A ball grid: names in a map, sometimes a second table by ball.
fn ball_map(mut s: Sheet) -> Case {
    let scheme = s.letters();
    let pk = package::ball_grid(&mut s.rng, scheme);
    let part = s.part(vec![pk], 0);
    let mut v = s.front(&part);
    v.push(page());
    v.push(h1("Ball assignment"));
    let f = s.figure(&part, 0, None);
    v.push(f);
    if s.rng.chance(0.5) {
        v.push(h1("Ball description"));
        v.push(pin_table(
            &s.h,
            &part,
            PinTable {
                by_name: true,
                group: true,
                name_first: true,
                text: s.rng.chance(0.7),
                ..PinTable::default()
            },
            None,
        ));
    }
    v.extend(s.ratings(&part));
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("Package information"));
    let at = s.at();
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, None)
}

fn terminal_names(d: Discrete, full: bool, zh: bool) -> [(&'static str, Kind); 3] {
    use Kind::{Analog as A, In as I};
    match (d, full, zh) {
        (Discrete::NFet | Discrete::PFet, _, true) => [("栅极 G", I), ("源极 S", A), ("漏极 D", A)],
        (Discrete::NFet | Discrete::PFet, true, _) => [("Gate", I), ("Source", A), ("Drain", A)],
        (Discrete::NFet | Discrete::PFet, false, _) => [("G", I), ("S", A), ("D", A)],
        (_, _, true) => [("基极 B", I), ("发射极 E", A), ("集电极 C", A)],
        (_, true, _) => [("Base", I), ("Emitter", A), ("Collector", A)],
        (_, false, _) => [("B", I), ("E", A), ("C", A)],
    }
}

/// A two-page transistor sheet. The pin drawing carries names only; the numbers stand at the leads of the outline.
fn discrete(mut s: Sheet, index: usize) -> Case {
    let zh = s.h.zh;
    let d = *s.rng.pick(&[
        Discrete::NFet,
        Discrete::NFet,
        Discrete::PFet,
        Discrete::Npn,
        Discrete::Pnp,
    ]);
    let family = *s.rng.pick(&[
        Family::Sot,
        Family::Sot,
        Family::SotFlat,
        Family::SotTab,
        Family::Sot89,
        Family::PowerTab,
    ]);
    let scheme = *s
        .rng
        .pick(&[Letters::Alphabet, Letters::Alphabet, Letters::Jedec]);
    let (min, max) = match family {
        Family::Sot | Family::SotFlat | Family::Sot89 => (3, 3),
        _ => (4, 4),
    };
    let mut pk = package::from_table(&mut s.rng, &want(family, min, max), scheme, zh);
    if zh {
        // A name such as SOT-23-3 carries its count already.
        pk.printed = pk.outline.as_ref().map_or(pk.printed.clone(), |o| {
            o.label().split('_').next().unwrap_or_default().to_owned()
        });
    }
    let numbered = index.is_multiple_of(2);
    let full = s.rng.chance(0.35);
    let mut names = terminal_names(d, full, zh);
    // Gate, drain, source in the order of the usual sheets is the one a memory would fill in.
    let usual = if matches!(family, Family::Sot | Family::SotFlat) {
        [0, 1, 2]
    } else {
        [0, 2, 1]
    };
    let order = *s.rng.pick(
        &[[1, 0, 2], [2, 1, 0], [1, 2, 0], [2, 0, 1], [0, 2, 1], [0, 1, 2]]
            .iter()
            .filter(|o| **o != usual)
            .copied()
            .collect::<Vec<_>>(),
    );
    names = [names[order[0]], names[order[1]], names[order[2]]];
    let mut pins: Vec<Pin> = names
        .iter()
        .enumerate()
        .map(|(i, (n, k))| Pin {
            number: (i + 1).to_string(),
            signal: Signal {
                name: (*n).into(),
                kind: *k,
                text: String::new(),
                alts: vec![],
            },
        })
        .collect();
    if pk.outline.as_ref().is_some_and(package::numbered_tab) {
        let tab = pins[1].signal.clone();
        pins.push(Pin {
            number: "4".into(),
            signal: tab,
        });
    }
    let number = names::part_number(&mut s.rng, s.maker);
    let title = match (d, zh) {
        (Discrete::NFet, true) => "N沟道增强型场效应管",
        (Discrete::PFet, true) => "P沟道增强型场效应管",
        (_, true) => "硅三极管",
        (Discrete::NFet, _) => "N-Channel Enhancement MOSFET",
        (Discrete::PFet, _) => "P-Channel Enhancement MOSFET",
        (Discrete::Npn, _) => "NPN Silicon Transistor",
        _ => "PNP Silicon Transistor",
    };
    let ratings = discrete_ratings(&mut s.rng, d, zh);
    let variants = vec![Variant { package: pk, pins }];
    let mut part = Part {
        number: number.clone(),
        title: title.into(),
        variants,
        ratings,
        orders: vec![],
        class: d.class(),
    };
    if s.rng.chance(0.4) {
        part.orders.push(Order {
            number: format!("{number}-R"),
            variant: 0,
            packing: s.h.t("Tape and reel, 3000", "卷带 3000"),
            foreign: false,
        });
    }
    let var = &part.variants[0];
    let picture = s.rng.chance(0.4);
    let mut fig = pin_figure(
        &mut s.rng,
        0,
        &var.package,
        &var.pins,
        &PinFigure {
            inside: String::new(),
            title: s.h.t("Top view", "顶视图"),
            fig: picture.then_some("p0"),
            frame: false,
            caption: None,
            numbers: numbered,
            swap: false,
            mirror: false,
        },
    );
    fig["caption"] = json!({"p": [{"f": "pkg:0:name", "t": var.package.printed}]});
    let mut v = s.title(&part);
    let feats = names::discrete_features(&mut s.rng, zh, 4);
    let symbol = if matches!(d, Discrete::NFet | Discrete::PFet) {
        json!({"kind": "fet", "l": "G", "t": "D", "b": "S"})
    } else {
        graph(&mut s.rng, &s.h)
    };
    let left = vec![h1(s.h.t("Features", "特点")), list(feats), symbol];
    v.push(json!({"kind": "side", "cols": ["1fr", "1fr"], "align": "lc", "items": [left, [fig]]}));
    v.extend(s.ratings(&part));
    if !part.orders.is_empty() {
        v.extend(s.ordering(&part));
    }
    let at = if picture { At::Limits } else { At::Letters };
    v.push(h1(s.h.t("Package dimensions", "封装外形")));
    let mut m = s.mechanical(&part, 0, at, false, picture);
    if !numbered {
        // Only the outline says which lead is which number, so this page belongs to the pins too.
        m[1]["mark"] = "page:dim:0|pin:0".into();
    }
    v.extend(m);
    s.finish(part, 0, v, None)
}

fn diode(mut s: Sheet) -> Case {
    let d = *s
        .rng
        .pick(&[Discrete::Rectifier, Discrete::Rectifier, Discrete::Zener]);
    let family = *s.rng.pick(&[Family::Sod, Family::MoldedDiode]);
    let pk = package::from_table(&mut s.rng, &want(family, 2, 2), Letters::Alphabet, false);
    let flipped = s.rng.chance(0.5);
    let (a, k) = if s.rng.chance(0.5) {
        ("Anode", "Cathode")
    } else {
        ("A", "K")
    };
    let names = if flipped { [a, k] } else { [k, a] };
    let pins = (0..2)
        .map(|i| Pin {
            number: (i + 1).to_string(),
            signal: Signal {
                name: names[i].into(),
                kind: Kind::Analog,
                text: String::new(),
                alts: vec![],
            },
        })
        .collect();
    let number = names::part_number(&mut s.rng, s.maker);
    let title = if d == Discrete::Zener {
        "Voltage Regulator Diode"
    } else {
        "Schottky Barrier Rectifier"
    };
    let ratings = discrete_ratings(&mut s.rng, d, false);
    let part = Part {
        number,
        title: title.into(),
        variants: vec![Variant { package: pk, pins }],
        ratings,
        orders: vec![],
        class: d.class(),
    };
    let var = &part.variants[0];
    let mut fig = pin_figure(
        &mut s.rng,
        0,
        &var.package,
        &var.pins,
        &PinFigure {
            inside: String::new(),
            title: String::new(),
            fig: None,
            frame: false,
            caption: None,
            numbers: true,
            swap: false,
            mirror: false,
        },
    );
    fig["caption"] = json!({"p": [{"f": "pkg:0:name", "t": var.package.printed}]});
    let mut v = s.title(&part);
    let feats = names::discrete_features(&mut s.rng, false, 4);
    v.push(json!({"kind": "side", "cols": ["1fr", "1fr"], "align": "lc", "items": [[h1("Features"), list(feats)], [fig]]}));
    v.extend(s.ratings(&part));
    let g = graph(&mut s.rng, &s.h);
    v.push(g);
    v.push(h1("Outline"));
    let at = *s.rng.pick(&[At::Letters, At::Letters, At::Inches]);
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, None)
}

fn chinese(mut s: Sheet, index: usize) -> Case {
    if index % 3 == 2 {
        return discrete(s, index);
    }
    let max = *s.rng.pick(&[16, 20, 48]);
    let pk = any_ic(&mut s, 8, max);
    let part = s.part(vec![pk], 0);
    let mut v = s.front(&part);
    v.push(h1("引脚排列"));
    let f = s.figure(&part, 0, None);
    v.push(f);
    if s.rng.chance(0.7) {
        v.push(h1("引脚说明"));
        let name_first = s.rng.chance(0.3);
        v.push(pin_table(
            &s.h,
            &part,
            PinTable {
                name_first,
                ..PinTable::default()
            },
            None,
        ));
    }
    v.extend(s.ratings(&part));
    v.extend(s.filler());
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("封装信息"));
    let at = s.at();
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, None)
}

/// Everything in two columns: pins as running text, ratings as lines of dots.
fn two_column(mut s: Sheet) -> Case {
    let pk = any_ic(&mut s, 8, 20);
    let part = s.part(vec![pk], 0);
    let h = s.h.clone();
    let mut a = s.title(&part);
    a.extend([
        h1("Description"),
        p(names::paragraph(&mut s.rng, 4)),
        h1("Features"),
    ]);
    a.push(list(names::features(&mut s.rng, false, 6)));
    a.push(h1("Absolute maximum ratings"));
    a.push(rating_leaders(&h, &part, "abs_max"));
    a.push(h1("Operating conditions"));
    a.push(rating_leaders(&h, &part, "recommended"));
    a.push(h1("Pin functions"));
    let mut rows: Vec<Value> = Vec::new();
    let style = s.rng.below(2);
    for x in &part.variants[0].pins {
        let id = |k: &str| format!("pin:0:{}:{k}", x.number);
        let number = match (x.number.as_str(), style) {
            ("EP", _) => "Exposed pad".to_owned(),
            (n, 0) => format!("Pin {n}"),
            (n, _) => n.to_owned(),
        };
        rows.push(json!({
            "h": {"p": [{"f": id("name"), "t": x.signal.name}, {"t": " "}, {"f": format!("num:0:{}", x.number), "t": format!("({number}):")}]},
            "d": f(id("function"), &x.signal.text)}));
    }
    if s.rng.chance(0.4) {
        rows.reverse();
    }
    a.push(json!({"kind": "prose-pins", "rows": rows}));
    a.push(h1("Theory of operation"));
    for _ in 0..3 {
        a.push(p(names::paragraph(&mut s.rng, 5)));
    }
    let g = graph(&mut s.rng, &h);
    a.push(g);
    let mut v = vec![json!({"kind": "cols", "n": 2, "items": a})];
    v.push(page());
    v.push(h1("Electrical characteristics"));
    v.push(rating_table(
        &h,
        &part,
        "guaranteed",
        Values::MinTypMax,
        true,
        None,
    ));
    v.extend(s.ordering(&part));
    v.push(h1("Package"));
    let at = s.at();
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, None)
}

/// The pin table in two halves side by side.
fn split(mut s: Sheet) -> Case {
    let pk = any_ic(&mut s, 14, 64);
    let part = s.part(vec![pk], 0);
    let mut v = s.front(&part);
    v.push(h1("Terminal assignment"));
    let with_type = s.rng.chance(0.5);
    v.push(split_table(&s.h, &part, 0, with_type));
    v.extend(s.ratings(&part));
    v.extend(s.filler());
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("Mechanical data"));
    let at = s.at();
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, None)
}

/// Table and drawing, or drawing and text, say different things.
fn contradictory(mut s: Sheet, index: usize) -> Case {
    let pk = any_ic(&mut s, 8, 32);
    let part = s.part(vec![pk], 0);
    let pins = part.variants[0].pins.clone();
    let pitch = index % 3 == 2;
    let mut drawn = part.clone();
    let mut conflict = None;
    if !pitch {
        let free: Vec<usize> = (0..pins.len())
            .filter(|&i| pins[i].number.parse::<usize>().is_ok_and(|n| n < pins.len()))
            .collect();
        let a = *s.rng.pick(&free);
        let b = *s.rng.pick(
            &free
                .iter()
                .copied()
                .filter(|&b| pins[b].signal.name != pins[a].signal.name)
                .collect::<Vec<_>>(),
        );
        let d = &mut drawn.variants[0].pins;
        (d[a].signal, d[b].signal) = (pins[b].signal.clone(), pins[a].signal.clone());
        conflict = Some(Conflict::Pins(
            [a, b]
                .iter()
                .map(|&i| {
                    (
                        pins[i].number.clone(),
                        pins[i].signal.name.clone(),
                        drawn.variants[0].pins[i].signal.name.clone(),
                    )
                })
                .collect(),
        ));
    }
    let mut v = s.front(&part);
    v.push(h1("Pin information"));
    let f = s.figure(&drawn, 0, None);
    v.push(f);
    v.push(pin_table(&s.h, &part, PinTable::default(), None));
    v.extend(s.ratings(&part));
    v.extend(s.ordering(&part));
    v.push(page());
    v.push(h1("Package information"));
    if pitch {
        let real = part.variants[0].package.pitch;
        let other = *s.rng.pick(
            &[0.4, 0.5, 0.65, 0.8, 1.0, 1.27]
                .iter()
                .copied()
                .filter(|x| (x - real).abs() > 0.05)
                .collect::<Vec<_>>(),
        );
        // Table against table: no rule of the guideline prefers one of the two.
        let rows = [
            ("Package", part.variants[0].package.printed.clone()),
            ("Lead pitch", format!("{} mm", number(other))),
            ("Weight", "0.1 g".to_owned()),
            ("Moisture sensitivity", "Level 3".to_owned()),
        ];
        let rows: Vec<Value> = rows.iter().map(|(a, b)| json!([c(*a), c(b)])).collect();
        v.push(json!({"kind": "table", "cols": ["auto", "auto"], "align": ["l", "l"], "head": [[c("Package data"), c("Value")]], "rows": rows}));
        conflict = Some(Conflict::Pitch(real, other));
    }
    let at = s.at();
    v.extend(s.mechanical(&part, 0, at, false, false));
    s.finish(part, 0, v, conflict)
}

/// A converter or radio module: bottom view with numbered pins, a function table with one column per model.
fn module(mut s: Sheet) -> Case {
    let n = *s.rng.pick(&[6, 8, 10, 14]);
    let pk = package::module(&mut s.rng, n);
    let mut part = s.part(vec![pk], 0);
    part.title = (*s.rng.pick(&[
        "Isolated Converter Module, 4 W",
        "Board-Mount Supply Module",
        "Sub-GHz Radio Module",
    ]))
    .into();
    let models = s.rng.chance(0.6);
    let number = part.number.clone();
    let mut asked = None;
    let (one, two) = (format!("{number}S"), format!("{number}D"));
    part.orders = vec![Order {
        number: if models { one.clone() } else { number.clone() },
        variant: 0,
        packing: "Tray, 40".into(),
        foreign: false,
    }];
    let mut v = s.front(&part);
    v.extend(s.ratings(&part));
    v.push(page());
    v.push(h1("Mechanical data"));
    let look = Look {
        at: *s.rng.pick(&[At::PlusMinus, At::Inches, At::Limits]),
        numbers: true,
        fig: None,
        frame: s.rng.chance(0.5),
    };
    let pk = part.variants[0].package.clone();
    v.push(outline(&s.h, 0, &pk, &look));
    let units = if look.at == At::Inches {
        "Dimensions in mm (inch)."
    } else {
        "All dimensions in mm."
    };
    v.push(json!({"kind": "p", "c": {"p": [{"t": format!("{units} Pin diameter ")}, {"f": "dim:0:b:nom", "t": "1.0"}, {"t": " mm."}]}}));
    v.push(h2("Pin connections"));
    if models {
        let naming = s.naming();
        let base: Vec<Signal> = part.variants[0].pins.iter().map(|x| x.signal.clone()).collect();
        let other = rearrange(&mut s.rng, &naming, &base, base.len());
        let second = s.rng.chance(0.5);
        let rows: Vec<Value> = part.variants[0]
            .pins
            .iter()
            .zip(&other)
            .map(|(x, o)| {
                let asked = f(
                    format!("pin:0:{}:name", x.number),
                    if second { &o.name } else { &x.signal.name },
                );
                let no = f(format!("num:0:{}", x.number), &x.number);
                if second {
                    json!([no, c(&x.signal.name), asked])
                } else {
                    json!([no, asked, c(&o.name)])
                }
            })
            .collect();
        v.push(json!({"kind": "table", "cols": ["auto", "110pt", "110pt"], "align": ["c", "l", "l"], "head": [[c("Pin"), c(&one), c(&two)]], "rows": rows}));
        part.orders.push(Order {
            number: two.clone(),
            variant: 0,
            packing: "Tray, 40".into(),
            foreign: !second,
        });
        if second {
            part.orders[0].foreign = true;
            for (x, o) in part.variants[0].pins.iter_mut().zip(other) {
                x.signal = o;
            }
            asked = Some(two);
        }
    } else {
        v.push(pin_table(
            &s.h,
            &part,
            PinTable {
                kind: false,
                ..PinTable::default()
            },
            None,
        ));
    }
    v.extend(s.ordering(&part));
    let mut case = s.finish(part, 0, v, None);
    if let Some(n) = asked {
        case.number = n;
    }
    case
}
