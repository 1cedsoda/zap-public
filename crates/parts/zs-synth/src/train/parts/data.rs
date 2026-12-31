//! Printed tables read into facts: what the label says of a cell is taken from the cell itself.

use super::*;
use crate::facts::{Piece, Table};
use crate::label::numbers;

/// How the text of a cell is to be taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// A number: `min` or `max` where the head says so.
    Number,
    /// `1.60 ±0.10`: limits around a nominal value.
    Around,
    /// `±100`, `±0.5 %, ±1 %`, `4.7 µH`: as written, with the unit of the column where the cell has none.
    Read,
    /// `1 Ω to 10 MΩ`: both ends in the unit of the larger one.
    Range,
    /// `10:1` or `1:2.5`, first winding to second: the label states the second over the first.
    Turns,
    Words,
}

pub struct Col {
    pub quantity: Option<&'static str>,
    pub basis: Option<&'static str>,
    pub unit: Option<&'static str>,
    pub form: Form,
    pub conditions: Vec<(String, String, Option<&'static str>)>,
}

pub fn col(quantity: &'static str, basis: Option<&'static str>, unit: &'static str, form: Form) -> Col {
    Col {
        quantity: (!quantity.is_empty()).then_some(quantity),
        basis,
        unit: (!unit.is_empty()).then_some(unit),
        form,
        conditions: Vec::new(),
    }
}

/// `4.7 kΩ` in ohms.
fn in_base(text: &str) -> Option<f64> {
    let (n, unit) = text.trim().rsplit_once(' ')?;
    let k = match unit.chars().next()? {
        'p' => 1e-12,
        'n' => 1e-9,
        'µ' => 1e-6,
        'm' => 1e-3,
        'k' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => 1.0,
    };
    Some(n.parse::<f64>().ok()? * k)
}

/// The value and whether its digits differ from the printed ones.
pub fn amount(text: &str, head: &str, form: Form, unit: &str, range: &str) -> (Amount, bool) {
    if matches!(text.trim(), "" | "–" | "—" | "-") {
        return (Amount::Missing, false);
    }
    let first = || {
        *numbers(text)
            .first()
            .unwrap_or_else(|| panic!("no number in {text}"))
    };
    match form {
        Form::Number => {
            let says = |words: &[&str]| words.iter().any(|w| head.contains(w));
            let v = first();
            let a = if says(&["max", "Max", "最大", "最高", "Höchste"]) {
                Amount::max(v, unit)
            } else if says(&["min", "Min", "最小"]) {
                Amount::min(v, unit)
            } else {
                Amount::nom(v, unit)
            };
            (a, false)
        }
        Form::Words => (Amount::words(text), false),
        Form::Turns => match numbers(text)[..] {
            [a, b] => (Amount::nom(round(b / a, 4), unit), true),
            _ => panic!("no turns ratio in {text}"),
        },
        Form::Around => match numbers(text)[..] {
            [v, t] => (
                Amount::Range {
                    min: Some(round(v - t, 3)),
                    nom: Some(v),
                    max: Some(round(v + t, 3)),
                    unit: unit.to_owned(),
                },
                true,
            ),
            _ => (Amount::nom(first(), unit), false),
        },
        Form::Read => match Amount::read(text) {
            Amount::Words(_) => (Amount::read(&format!("{text} {unit}")), false),
            v => (v, false),
        },
        Form::Range => {
            let (a, b) = text
                .split_once(range)
                .unwrap_or_else(|| panic!("no range in {text}"));
            let ends = in_base(a).zip(in_base(b));
            let (low, high) = ends.unwrap_or_else(|| panic!("no units in {text}"));
            let (top, unit) = b.trim().rsplit_once(' ').expect("a unit was just read");
            let top: f64 = top.parse().expect("a number was just read");
            (Amount::span(low * top / high, top, unit), true)
        }
    }
}

fn plain(cell: &Value) -> String {
    let parts = cell["p"].as_array().into_iter().flatten();
    let s: String = parts.filter_map(|p| p["t"].as_str()).collect();
    crate::doc::unsub(&s).replace("~{", "").replace('}', "")
}

/// Without its unit, which has a field of its own.
fn heading(cell: &Value) -> String {
    let s = plain(cell);
    match s.rsplit_once(" (") {
        Some((a, unit)) if unit.ends_with(')') => a.to_owned(),
        _ => s,
    }
}

/// Adds what a cell says of the target to the ratings and returns the id under which the cell proves it.
pub fn rated(r: &mut Rows, quantity: &'static str, basis: &'static str, value: &Amount) -> String {
    let Amount::Range { min, nom, max, unit } = value else {
        panic!("{quantity}: {value:?} is no number")
    };
    // The unit of a rating is one of the few the generator prints; the table keeps its own copy.
    let unit: &'static str = UNITS
        .iter()
        .find(|u| **u == unit)
        .unwrap_or_else(|| panic!("{quantity}: unit {unit}"));
    // What a part is sold as stands in the middle; of a limit the bare number is the upper one.
    let v = match basis {
        "nominal" | "typical" => [*min, *nom, *max],
        _ => [*min, None, max.or(*nom)],
    };
    r.add(Tab::Cell, quantity, basis, words::VALUE, "", v, unit);
    format!("rate:{}:val", r.list.len() - 1)
}

const UNITS: [&str; 35] = [
    "", "%", "Ω", "mΩ", "kΩ", "MΩ", "pF", "nF", "µF", "F", "µH", "mH", "nH", "A", "mA", "kA", "µA", "V",
    "kV", "W", "mW", "kHz", "MHz", "GHz", "K/W", "K", "ppm/K", "A²s", "dB", "dBi", "mm", "°C", "N", "mcd",
    "nm",
];
/// Reads table number `nth` of the sheet, whose first column is the key, and marks its cells as facts.
pub fn measured(ctx: &mut Ctx, t: &mut Value, nth: usize, key: &'static str, cols: Vec<Col>) -> Table {
    let columns = cols
        .iter()
        .enumerate()
        .map(|(i, c)| Column {
            heading: heading(&t["head"][0][i + 1]),
            quantity: c.quantity,
            basis: c.basis,
            unit: c.unit,
            conditions: c.conditions.clone(),
        })
        .collect();
    let heads: Vec<String> = (0..cols.len()).map(|i| heading(&t["head"][0][i + 1])).collect();
    let mut rows = Vec::new();
    for (r, row) in t["rows"]
        .as_array_mut()
        .expect("a table has rows")
        .iter_mut()
        .enumerate()
    {
        let row = row.as_array_mut().expect("a row has cells");
        assert_eq!(row.len(), cols.len() + 1, "a column per cell");
        let name = plain(&row[0]);
        let cells = row[1..]
            .iter_mut()
            .zip(&cols)
            .enumerate()
            .map(|(k, (cell, c))| {
                let id = format!("tab:{nth}:{r}:{k}");
                let text = tagged(cell, &id);
                let (value, scaled) = amount(&text, &heads[k], c.form, c.unit.unwrap_or(""), ctx.h.range);
                Stated { id, value, scaled }
            })
            .collect();
        rows.push((name, cells));
    }
    arrange(ctx, t, key == "order_code");
    Table { key, columns, rows }
}

/// `Breakdown voltage min. (V)` without its unit, and the unit.
fn split_unit(cell: &Value) -> Option<(Value, String)> {
    let mut cell = cell.clone();
    let p = cell["p"].as_array_mut()?.last_mut()?;
    let (name, unit) = p["t"].as_str()?.strip_suffix(')')?.rsplit_once(" (")?;
    let (name, unit) = (name.to_owned(), unit.to_owned());
    p["t"] = name.into();
    Some((cell, unit))
}

/// Sets a table as one of the many houses would: a line of units, a common head over the lowest and the highest value, one cell for
/// neighbours of the same value, the order code behind the first or the last column. It is read before, since none of this changes what
/// the guideline takes from it.
fn arrange(ctx: &mut Ctx, t: &mut Value, code: bool) {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut top: Vec<Option<Value>> = list(&t["head"][0]).into_iter().map(Some).collect();
    let n = top.len();
    let mut rows: Vec<Vec<Option<Value>>> = list(&t["rows"])
        .iter()
        .map(|r| list(r).into_iter().map(Some).collect())
        .collect();
    // Without lines between the rows nobody could tell how far a cell reaches.
    let lined = ["grid", "tint", "heavy", "dark", "thin", "rules"].contains(&ctx.h.table.as_str());
    if lined && ctx.flip(0.45) {
        for k in 1..n {
            let same: Vec<String> = rows
                .iter()
                .map(|r| r[k].as_ref().map(plain).unwrap_or_default())
                .collect();
            let mut i = 0;
            while i < rows.len() {
                // A longer one would not fit on the rest of a page.
                let m = same[i..].iter().take(12).take_while(|s| **s == same[i]).count();
                if m > 1 && !matches!(same[i].as_str(), "" | "–" | "—" | "-") {
                    let ids: Vec<String> = rows[i..i + m]
                        .iter()
                        .filter_map(|r| r[k].as_ref())
                        .flat_map(|c| list(&c["p"]))
                        .filter_map(|p| p["f"].as_str().map(str::to_owned))
                        .collect();
                    let mut c = rows[i][k].take().expect("every cell is taken once");
                    for p in c["p"].as_array_mut().into_iter().flatten() {
                        if p.get("f").is_some() {
                            p["f"] = ids.join("|").into();
                        }
                    }
                    c["rs"] = m.into();
                    rows[i][k] = Some(c);
                    for r in &mut rows[i + 1..i + m] {
                        r[k] = None;
                    }
                }
                i += m;
            }
        }
    }

    let mut low: Vec<Option<Value>> = vec![None; n];
    let units: Vec<_> = top.iter().map(|c| c.as_ref().and_then(split_unit)).collect();
    match ctx.rng.below(10) {
        0..=2 => {
            for (k, u) in units.into_iter().enumerate() {
                if let Some((name, unit)) = u {
                    top[k] = Some(name);
                    low[k] = Some(c(unit));
                }
            }
        }
        3..=8 => {
            for k in 1..n.saturating_sub(1) {
                let (Some((a, u)), Some((b, v))) = (&units[k], &units[k + 1]) else {
                    continue;
                };
                let (a, b) = (plain(a), plain(b));
                if let (Some(x), Some(y)) = (a.strip_suffix(" min."), b.strip_suffix(" max."))
                    && x == y
                    && u == v
                {
                    let mut both = top[k].clone().expect("a head has all its cells");
                    let p = both["p"]
                        .as_array_mut()
                        .and_then(|p| p.last_mut())
                        .expect("a cell has pieces");
                    p["t"] = p["t"].as_str().unwrap_or_default().replace(" min.", "").into();
                    both["cs"] = 2.into();
                    both["al"] = "c".into();
                    (top[k], top[k + 1]) = (Some(both), None);
                    (low[k], low[k + 1]) = (Some(c("min.")), Some(c("max.")));
                }
            }
        }
        _ => {}
    }
    if low.iter().any(Option::is_some) {
        for (a, _) in top.iter_mut().zip(&low).filter(|(_, b)| b.is_none()) {
            if let Some(a) = a {
                a["rs"] = 2.into();
            }
        }
    }

    let (mut cols, mut align) = (list(&t["cols"]), list(&t["align"]));
    if code && n > 2 && ctx.flip(0.22) {
        let to = if top[2].is_some() && ctx.flip(0.6) {
            1
        } else {
            n - 1
        };
        cols[..=to].rotate_left(1);
        align[..=to].rotate_left(1);
        top[..=to].rotate_left(1);
        low[..=to].rotate_left(1);
        for r in &mut rows {
            r[..=to].rotate_left(1);
        }
    }
    let there = |r: Vec<Option<Value>>| r.into_iter().flatten().collect::<Vec<Value>>();
    let two = low.iter().any(Option::is_some);
    t["head"] = if two {
        json!([there(top), there(low)])
    } else {
        json!([there(top)])
    };
    t["rows"] = rows.into_iter().map(there).collect::<Vec<_>>().into();
    t["cols"] = cols.into();
    t["align"] = align.into();
}

/// How many rows a table of products has: mostly a handful, of a whole series up to `all`.
pub fn many(ctx: &mut Ctx, few: (i64, i64), all: usize) -> usize {
    if all > 16 && ctx.flip(0.35) {
        ctx.rng.range(16, all as i64) as usize
    } else {
        ctx.rng.range(few.0, few.1) as usize
    }
}
/// A line of mechanical data: its printed name, what it is, and the value as printed.
pub type Line = (T, &'static str, Value, Option<&'static str>);

/// `10000` is a number of mating cycles, `18650` the name of a battery.
fn said_of(quantity: &str, text: &str) -> Amount {
    const WORDS: [&str; 10] = [
        "fits",
        "material",
        "contact_material",
        "finish",
        "colour",
        "flammability",
        "drive",
        "thread",
        "ingress_protection",
        "wire_gauge",
    ];
    if WORDS.contains(&quantity) {
        return Amount::words(text);
    }
    match text.parse() {
        Ok(v) => Amount::nom(v, ""),
        Err(_) => Amount::read(text),
    }
}
const fn m(en: &'static str, zh: &'static str, ja: &'static str, de: &'static str) -> T {
    T {
        en,
        zh,
        ja,
        de,
        seen: "",
    }
}
/// Materials, surfaces and colours that a sheet in another language prints in its own words.
const NAMED: [T; 24] = [
    m("Steel", "钢", "鋼", "Stahl"),
    m("Stainless steel", "不锈钢", "ステンレス鋼", "Edelstahl"),
    m(
        "Stainless steel A2",
        "不锈钢 A2",
        "ステンレス鋼 A2",
        "Edelstahl A2",
    ),
    m("Brass", "黄铜", "黄銅", "Messing"),
    m("Copper", "铜", "銅", "Kupfer"),
    m("Copper alloy", "铜合金", "銅合金", "Kupferlegierung"),
    m("Phosphor bronze", "磷青铜", "りん青銅", "Phosphorbronze"),
    m(
        "Aluminium 6063-T5",
        "铝 6063-T5",
        "アルミニウム 6063-T5",
        "Aluminium 6063-T5",
    ),
    m(
        "Die-cast aluminium",
        "压铸铝",
        "アルミダイカスト",
        "Aluminium-Druckguss",
    ),
    m("Tinplate", "马口铁", "ぶりき", "Weißblech"),
    m("Nickel silver", "洋白铜", "洋白", "Neusilber"),
    m("Polycarbonate", "聚碳酸酯", "ポリカーボネート", "Polycarbonat"),
    m("Nickel plated", "镀镍", "ニッケルめっき", "Vernickelt"),
    m("Zinc plated", "镀锌", "亜鉛めっき", "Verzinkt"),
    m("Tin plated", "镀锡", "錫めっき", "Verzinnt"),
    m("Gold plated", "镀金", "金めっき", "Vergoldet"),
    m(
        "Gold over nickel",
        "镍底镀金",
        "ニッケル下地金めっき",
        "Gold über Nickel",
    ),
    m(
        "Black anodised",
        "黑色阳极氧化",
        "黒アルマイト",
        "Schwarz eloxiert",
    ),
    m("Plain", "本色", "無処理", "Blank"),
    m("Black", "黑色", "黒", "Schwarz"),
    m("White", "白色", "白", "Weiß"),
    m("Light grey", "浅灰色", "ライトグレー", "Lichtgrau"),
    m("Natural", "本色", "ナチュラル", "Natur"),
    m("Ceramic", "陶瓷", "セラミック", "Keramik"),
];
/// The piece of a part that a size or a thread belongs to; a spacer has a thread at either end.
pub fn piece(quantity: &str, drawing: &str) -> Option<Piece> {
    let (id, of, count) = match quantity {
        "hole_diameter" => ("hole", "bore", 1),
        "thread" => ("thread", "thread", if drawing == "spacer" { 2 } else { 1 }),
        "diameter" if drawing == "screw" => ("head", "head", 1),
        _ => return None,
    };
    Some(Piece { id, of, count })
}
/// The table of mechanical data. A row whose quantity is empty is printed and not asked.
pub fn mechanics(ctx: &mut Ctx, lines: Vec<Line>) -> (Group, Vec<Mechanical>) {
    let mut facts = Vec::new();
    let mut rows = Vec::new();
    // Some houses leave them in English.
    let own = ctx.flip(0.8);
    for (i, (term, quantity, mut cell, basis)) in lines.into_iter().enumerate() {
        if !quantity.is_empty() {
            if let Some(t) = NAMED.iter().find(|t| own && t.en == plain(&cell)) {
                cell = c(ctx.one(t));
            }
            let id = format!("mech:{i}");
            let text = tagged(&mut cell, &id);
            facts.push(Mechanical {
                on: piece(quantity, ""),
                quantity,
                basis,
                conditions: Vec::new(),
                stated: Stated {
                    id,
                    value: said_of(quantity, &text),
                    scaled: false,
                },
            });
        }
        rows.push(vec![ctx.c(&term), cell]);
    }
    let head = vec![ctx.c(&words::PARAMETER), ctx.c(&words::VALUE)];
    let t = table(vec!["1.2fr", "1fr"], "ll", head, rows);
    (Group::new(Slot::Limits, ctx.c(&words::MECHANICS), vec![t]), facts)
}

/// The rows of the limits that state something mechanical.
pub fn mechanical_rows(rows: &Rows) -> Vec<Mechanical> {
    let mut out = Vec::new();
    for (i, (r, t)) in rows.list.iter().zip(&rows.terms).enumerate() {
        let quantity = if t.en == words::FORCE.en {
            "operating_force"
        } else if t.en == words::LIFE.en {
            "mechanical_life"
        } else {
            continue;
        };
        let Some(v) = r.typ else { continue };
        // The factor beside a number of cycles belongs to the value.
        let millions = quantity == "mechanical_life";
        out.push(Mechanical {
            on: None,
            quantity,
            basis: None,
            conditions: Vec::new(),
            stated: Stated {
                id: format!("other:{i}:typ|other:{i}:val"),
                value: if millions {
                    Amount::nom(v * 1e6, "")
                } else {
                    Amount::nom(v, r.unit)
                },
                scaled: millions,
            },
        });
    }
    out
}

pub const DRAWN: &str = "region:contact";

fn sets(v: &[&[&str]]) -> Vec<Vec<String>> {
    v.iter()
        .map(|s| s.iter().map(|n| (*n).to_owned()).collect())
        .collect()
}

/// Name, whether it springs back from here, the groups of terminals it joins.
type At<'a> = (&'a str, Option<bool>, &'a [&'a [&'a str]]);

/// `None` for the way back tells that the sheet does not say it.
pub fn contacts(always: &[&[&str]], positions: &[At]) -> Contacts {
    Contacts {
        always: (!always.is_empty()).then(|| sets(always)),
        positions: positions
            .iter()
            .map(|(name, back, joined)| ((*name).to_owned(), *back, Some(sets(joined))))
            .collect(),
        id: DRAWN.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_read_by_the_form_of_their_column() {
        let one = |t, f, u| amount(t, "", f, u, " to ");
        assert_eq!(
            amount("75", "Max. working voltage", Form::Number, "V", ""),
            (Amount::max(75.0, "V"), false)
        );
        assert_eq!(one("0.125", Form::Number, "W"), (Amount::nom(0.125, "W"), false));
        assert_eq!(
            one("125 ±10 %", Form::Number, "Ω"),
            (Amount::nom(125.0, "Ω"), false)
        );
        assert_eq!(
            one("1 Ω to 10 MΩ", Form::Range, ""),
            (Amount::span(1e-6, 10.0, "MΩ"), true)
        );
        assert_eq!(
            one("±100", Form::Read, "ppm/K"),
            (Amount::both(100.0, "ppm/K"), false)
        );
        assert_eq!(one("–", Form::Number, "mm"), (Amount::Missing, false));
        let (a, scaled) = one("1.60 ±0.10", Form::Around, "mm");
        assert!(scaled);
        assert_eq!(
            a,
            Amount::Range {
                min: Some(1.5),
                nom: Some(1.6),
                max: Some(1.7),
                unit: "mm".into()
            }
        );
    }
}
