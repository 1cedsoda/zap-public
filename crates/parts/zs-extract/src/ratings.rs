//! Absolute maximum ratings, recommended operating conditions and (for fixed regulators) the output
//! voltage from the electrical characteristics.

use crate::layout::{self, Row, Table};
use crate::units::{Num, numbers, unit_text};
use crate::{Extracted, Extraction, Extractor, Hint, PageText, Word};
use regex::Regex;
use std::sync::OnceLock;
use zs_model::{Unit, Value};

pub struct Ratings;

impl Extractor for Ratings {
    fn name(&self) -> &str {
        "ratings"
    }
    fn version(&self) -> u32 {
        9
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        Ok(Extraction {
            values: ratings(doc, hint),
            ..Extraction::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Sym,
    Param,
    Cond,
    Min,
    Typ,
    Max,
    Rating,
    Unit,
    Other,
}

fn tokens(label: &str) -> Vec<String> {
    label
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn role(label: &str) -> Role {
    let t = tokens(label);
    let has = |ws: &[&str]| t.iter().any(|x| ws.contains(&x.as_str()));
    if has(&["min", "minimum", "最小", "最小值"]) {
        Role::Min
    } else if has(&["typ", "typical", "nom", "nominal", "典型", "典型值"]) {
        Role::Typ
    } else if has(&["max", "maximum", "最大", "最大值"]) {
        Role::Max
    } else if has(&["unit", "units", "单位"]) {
        Role::Unit
    } else if has(&[
        "rating",
        "ratings",
        "value",
        "values",
        "limit",
        "limits",
        "spec",
        "数值",
        "额定值",
        "极限值",
        "参数值",
        "值",
        "范围",
    ]) {
        Role::Rating
    } else if has(&["condition", "conditions", "test", "测试条件", "条件"]) {
        Role::Cond
    } else if has(&["symbol", "symbols", "sym", "符号"]) {
        Role::Sym
    } else if has(&[
        "parameter",
        "parameters",
        "characteristic",
        "characteristics",
        "item",
        "items",
        "description",
        "参数",
        "参数名称",
        "项目",
        "名称",
    ]) {
        Role::Param
    } else {
        Role::Other
    }
}

/// A column of one part of a family (`SS34`, `M7`, `MDD`): its values are that part's.
fn part_label(label: &str) -> bool {
    let toks: Vec<&str> = label.split_whitespace().collect();
    !toks.is_empty()
        && toks.len() <= 2
        && toks.iter().all(|t| {
            t.len() <= 12
                && t.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
                && t.chars().any(|c| c.is_ascii_uppercase())
        })
}

fn kw(label: &str) -> bool {
    role(label) != Role::Other || part_label(label)
}

pub(crate) fn debug(doc: &PageText) -> String {
    layout::describe(&layout::tables(doc, &kw, &header))
}

fn header(cells: &[String]) -> bool {
    let roles: Vec<Role> = cells.iter().map(|c| role(c)).collect();
    let value = roles
        .iter()
        .any(|r| matches!(r, Role::Min | Role::Typ | Role::Max | Role::Rating));
    // TI writes only `MIN MAX UNIT` over the rows.
    let bare = roles
        .iter()
        .filter(|r| matches!(r, Role::Min | Role::Max | Role::Unit))
        .count()
        >= 2;
    let named = roles.iter().any(|r| matches!(r, Role::Sym | Role::Param));
    // Diode tables: `SYMBOLS | SS32 SS33 … | UNITS`, one column per part.
    let parts = roles.contains(&Role::Sym) && roles.contains(&Role::Unit);
    value && (bare || named) || parts
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    AbsMax,
    Operating,
    Electrical,
    /// Thermal tables and tables under an unknown title: only their temperature rows.
    Other,
}

fn kind(section: &str) -> Kind {
    let s = section.to_lowercase();
    if s.contains("maximum rating")
        || s.contains("absolute maximum")
        || s.contains("limiting values")
        || s.contains("极限")
        || s.contains("绝对最大")
    {
        Kind::AbsMax
    } else if s.contains("recommended operating")
        || s.contains("operating conditions")
        || s.contains("operating ratings")
        || s.contains("operating range")
        || s.contains("工作条件")
    {
        Kind::Operating
    } else if s.contains("electrical characteristics")
        || s.contains("electrical parameters")
        || s.contains("电气特性")
        || s.contains("电特性")
        || s.contains("电气参数")
        || s.contains("电参数")
    {
        Kind::Electrical
    } else {
        Kind::Other
    }
}

/// The table's kind from a title its header band swallowed (`Table 2: Operating conditions
/// Parameter`, `9.Electrical Characteristics Characteristics`), else from the section above it.
fn table_kind(t: &Table) -> Kind {
    match kind(&t.labels().join(" ")) {
        Kind::Other => kind(&t.section),
        k => k,
    }
}

/// One table row read as a parameter with values in base units.
struct Vals {
    /// Symbol, parameter text and the context of its block, lower case.
    param: String,
    /// The row's own parameter text without symbol and context, lower case.
    own: String,
    /// The symbol without spaces (`V IN` → `VIN`), upper case.
    sym: String,
    unit: Unit,
    min: Option<f64>,
    typ: Option<f64>,
    max: Option<f64>,
    /// Every number of the max column: a `Maximum` column may hold a whole range.
    max_all: Vec<f64>,
    rating: Vec<f64>,
    /// The values are offsets from a supply rail (`V DD + 0.3`, `0.65 * IOVDD`), not absolute.
    relative: bool,
}

impl Vals {
    /// Lower and upper end: the min/max columns, else the rating column (`-65 to +150`, `+150`).
    fn ends(&self) -> (Option<f64>, Option<f64>) {
        if self.min.is_none() && self.max_all.len() >= 2 && self.typ.is_none() {
            return (self.max_all.first().copied(), self.max_all.last().copied());
        }
        if self.min.is_some() || self.max.is_some() {
            return (self.min, self.max);
        }
        match self.rating.as_slice() {
            [] => (None, self.typ),
            [one] => (None, Some(*one)),
            [first, .., last] => (Some(*first), Some(*last)),
        }
    }
    fn single(&self) -> Option<f64> {
        self.typ.or_else(|| self.rating.first().copied())
    }
}

fn is_value(r: Role) -> bool {
    matches!(r, Role::Min | Role::Typ | Role::Max | Role::Rating)
}

/// The column roles of a table, with the layouts whose labels say less than their columns hold, and
/// whether the first column is TI's narrow `MIN` over the parameter.
fn table_roles(t: &Table) -> (Vec<Role>, bool) {
    let mut roles: Vec<Role> = t.columns.iter().map(|c| role(&c.label)).collect();
    // `Rating | Symbol | Value | Unit`, `Symbol | Ratings | Value | Unit`: a rating column before
    // another value column names the parameter.
    if !roles.contains(&Role::Param)
        && let Some(i) = roles.iter().position(|r| *r == Role::Rating)
        && roles[i + 1..].iter().any(|r| is_value(*r))
        && (i == 0
            || tokens(&t.columns[i].label)
                .iter()
                .any(|w| w == "rating" || w == "ratings"))
    {
        roles[i] = Role::Param;
    }
    // TI's `MIN | MAX | UNIT` over rows that start with the parameter: the first column holds the
    // parameter, its minimum at the end.
    let narrow_min = roles.first() == Some(&Role::Min)
        && !roles
            .iter()
            .any(|r| matches!(r, Role::Sym | Role::Param | Role::Other | Role::Cond));
    if narrow_min {
        roles[0] = Role::Param;
    }
    // An unlabelled column right of a rating column holds the rest of its values (`±1.5 ~ ±15 or +3`
    // | `~ +30`).
    for i in 1..roles.len() {
        if roles[i] == Role::Other && t.columns[i].label.trim().is_empty() && roles[i - 1] == Role::Rating {
            roles[i] = Role::Rating;
        }
    }
    (roles, narrow_min)
}

fn col_join(t: &Table, row: &Row, roles: &[Role], want: &[Role]) -> String {
    roles
        .iter()
        .enumerate()
        .filter(|(_, r)| want.contains(r))
        .map(|(i, _)| t.text(row, i))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// In a table with one column per part the values sit centred over the parts they apply to
/// (`- 55 to + 125` over SS32…SS34, `- 55 to + 150` over SS35 and SS36): the value nearest to the
/// part's own column.
fn part_value(t: &Table, roles: &[Role], row: &Row, col: usize) -> String {
    let words: Vec<Word> = row
        .words
        .iter()
        .filter(|w| roles[t.column_of(w)] == Role::Other)
        .cloned()
        .collect();
    let mut groups: Vec<layout::Cell> = Vec::new();
    for c in layout::cells(&words) {
        let open = groups.last().is_some_and(|g| {
            let text = g.text();
            let text = text.trim();
            text.split_whitespace().last() == Some("to")
                || text.ends_with(['~', '～'])
                || matches!(text, "-" | "–" | "−" | "+")
        });
        match groups.last_mut() {
            Some(g) if open => {
                g.x1 = g.x1.max(c.x1);
                g.words.extend(c.words);
            }
            _ => groups.push(c),
        }
    }
    let cx = (t.columns[col].x0 + t.columns[col].x1) / 2.0;
    let dist = |g: &layout::Cell| ((g.x0 + g.x1) / 2.0 - cx).abs();
    groups
        .iter()
        .filter(|g| !numbers(&g.text()).is_empty())
        .min_by(|a, b| dist(a).total_cmp(&dist(b)))
        .map(layout::Cell::text)
        .unwrap_or_default()
}

fn relative_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:IO)?V\s?(?:CC|DD|IN)\w*\s*[+−–-]\s*\d|[*×]\s*(?:IO)?V\s?(?:CC|DD)")
            .expect("valid regex")
    })
}

/// `ctx` is the text of the rows of the row's block without values (see [`blocks`]).
fn row_vals(
    t: &Table,
    (roles, narrow_min): &(Vec<Role>, bool),
    row: &Row,
    mpn: &str,
    ctx: &str,
) -> Option<Vals> {
    let narrow_min = *narrow_min;
    // Column groups per part or grade (`SN54HC595 | SN74HC595` over `MIN NOM MAX` twice): only the
    // group the MPN belongs to, when one does.
    let up = mpn.to_uppercase();
    let parts_of = |label: &str| -> Vec<String> {
        label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| {
                w.len() >= 5
                    && w.chars().any(|c| c.is_ascii_digit())
                    && w.chars().any(|c| c.is_ascii_alphabetic())
            })
            .map(str::to_uppercase)
            .collect()
    };
    let mut grouped: Vec<Vec<String>> = t.columns.iter().map(|c| parts_of(&c.label)).collect();
    // The part name sits over the middle column of its group (`SN74HC595` over NOM): MIN and MAX
    // beside it belong to the nearest named column.
    let named: Vec<usize> = (0..grouped.len()).filter(|&i| !grouped[i].is_empty()).collect();
    if named.len() >= 2 {
        for i in 0..grouped.len() {
            if grouped[i].is_empty()
                && is_value(roles[i])
                && let Some(&j) = named.iter().min_by_key(|&&j| j.abs_diff(i))
            {
                grouped[i] = grouped[j].clone();
            }
        }
    }
    let ours = grouped
        .iter()
        .any(|g| g.iter().any(|p| up.starts_with(p.as_str())));
    let others = grouped
        .iter()
        .any(|g| !g.is_empty() && !g.iter().any(|p| up.starts_with(p.as_str())));
    let allowed = |i: usize| {
        !(ours && others) || grouped[i].is_empty() || grouped[i].iter().any(|p| up.starts_with(p.as_str()))
    };
    let col_text = |want: Role| {
        roles
            .iter()
            .enumerate()
            .filter(|(i, r)| **r == want && allowed(*i))
            .map(|(i, _)| t.text(row, i))
            .collect::<Vec<_>>()
            .join(" ")
    };
    // `±15 or +30`, `±1.5 ~ ±15 or +3 ~ +30`: the single-supply form, the last.
    let raw = |want: Role| {
        let text = col_text(want);
        let last = text.rsplit(" or ").next().unwrap_or(&text).to_owned();
        numbers(if numbers(&last).is_empty() { &text } else { &last })
    };
    let (mut min, mut typ, mut max, mut rating) =
        (raw(Role::Min), raw(Role::Typ), raw(Role::Max), raw(Role::Rating));
    let mut value_text = [Role::Min, Role::Typ, Role::Max, Role::Rating]
        .iter()
        .map(|r| col_text(*r))
        .collect::<Vec<_>>()
        .join(" ");
    // One header cell over three value columns (`74HC595 Min Typ Max` over `2.0 5.0 6.0`): the
    // numbers in the order of the words.
    for (i, c) in t.columns.iter().enumerate() {
        if !allowed(i) {
            continue;
        }
        let order: Vec<Role> = tokens(&c.label)
            .iter()
            .map(|w| role(w))
            .filter(|r| matches!(r, Role::Min | Role::Typ | Role::Max))
            .collect();
        if order.len() < 2 {
            continue;
        }
        let cell = t.text(row, i);
        let slots: Vec<&str> = cell.split_whitespace().collect();
        if slots.len() != order.len() {
            continue;
        }
        let (mut mn, mut ty, mut mx) = (Vec::new(), Vec::new(), Vec::new());
        for (r, s) in order.iter().zip(&slots) {
            let ns = numbers(s);
            match r {
                Role::Min => mn = ns,
                Role::Typ => ty = ns,
                _ => mx = ns,
            }
        }
        min = mn;
        typ = ty;
        max = mx;
    }
    let has_values = roles.iter().any(|r| is_value(*r));
    if !has_values {
        // One column per part: the value over this part's column (`SS34` of `SS32 … SS3200`), else
        // all of them.
        let own = t.columns.iter().enumerate().position(|(i, c)| {
            roles[i] == Role::Other
                && c.label
                    .split_whitespace()
                    .any(|w| w.len() >= 3 && up.starts_with(&w.to_uppercase()))
        });
        let all_other = roles
            .iter()
            .enumerate()
            .filter(|(_, r)| **r == Role::Other)
            .map(|(i, _)| t.text(row, i))
            .collect::<Vec<_>>()
            .join(" ");
        value_text = own
            .map(|i| part_value(t, roles, row, i))
            .filter(|s| !s.is_empty())
            .unwrap_or(all_other);
        rating = numbers(&value_text);
    } else if min.is_empty() && (narrow_min || roles.contains(&Role::Min)) {
        // TI's narrow MIN column: the minimum ends up at the end of the parameter text.
        let other = col_text(if narrow_min { Role::Param } else { Role::Other });
        if let Some(last) = numbers(&other).last()
            && other.trim_end().ends_with(|c: char| c.is_ascii_digit())
        {
            min = vec![*last];
        }
    }
    if [&min, &typ, &max, &rating].iter().all(|v| v.is_empty()) {
        return None;
    }
    let sym = col_text(Role::Sym);
    let has_param = roles.contains(&Role::Param);
    let own = if has_param {
        col_text(Role::Param)
    } else {
        format!("{} {}", col_text(Role::Other), col_text(Role::Cond))
    }
    .trim()
    .to_lowercase();
    let param = translate(
        format!("{} {own} {ctx}", sym.to_lowercase())
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .as_str(),
    );
    let unit_text_cell = col_text(Role::Unit);
    let unit_cell = unit_text(&unit_text_cell);
    // `INL -12 … 12 LSB` in a block that speaks of the temperature is no temperature.
    if ["lsb", "ppm", "bit", "bits"].contains(&unit_text_cell.trim().to_lowercase().as_str()) {
        return None;
    }
    let (scale, unit) = unit_cell
        .or_else(|| {
            [&min, &typ, &max, &rating]
                .iter()
                .flat_map(|v| v.iter())
                .find_map(|n| n.unit)
        })
        // The unit cell may sit on a line of its own, centred over a group of rows.
        .or_else(|| {
            if param.contains("temperature") {
                Some((1.0, Unit::Celsius))
            } else if param.contains("voltage") {
                Some((1.0, Unit::Volt))
            } else {
                None
            }
        })?;
    let conv = |ns: &[Num]| -> Vec<f64> {
        ns.iter()
            .filter_map(|n| match n.unit {
                Some((s, u)) if u == unit => Some(n.value * s),
                Some(_) => None,
                None => Some(n.value * scale),
            })
            .collect()
    };
    let compact: String = sym.split_whitespace().collect();
    Some(Vals {
        param,
        own,
        sym: compact.split([',', '/', '(']).next().unwrap_or("").to_uppercase(),
        unit,
        min: conv(&min).first().copied(),
        typ: conv(&typ).first().copied(),
        max: conv(&max).first().copied(),
        max_all: conv(&max),
        rating: conv(&rating),
        relative: relative_re().is_match(&value_text),
    })
}

/// A parameter cell may span several rows: its name sits on a row at the table's left edge that has
/// no values or no parameter text of its own (`T A Operating free-air temperature`, `Supply Voltage
/// (1) VCC`, CH340's `TA` between `Ambient` / `temperature` / `during operation`), its values on
/// indented rows above and below. Per row: the nearest such head (the one above on a tie) and the
/// text of the rows of that block without values, which names the values. Rows complete in
/// themselves (parameter and values on one line) stay alone.
fn blocks(t: &Table, roles: &[Role], narrow_min: bool, rows: &[Row]) -> Vec<(Option<usize>, String)> {
    let value_roles: Vec<Role> = if roles.iter().any(|r| is_value(*r)) {
        vec![Role::Min, Role::Typ, Role::Max, Role::Rating]
    } else {
        vec![Role::Other]
    };
    let name_roles: Vec<Role> = if value_roles[0] == Role::Other {
        vec![Role::Sym, Role::Param]
    } else {
        vec![Role::Sym, Role::Param, Role::Other]
    };
    let own_role = if roles.contains(&Role::Param) {
        Role::Param
    } else {
        Role::Other
    };
    struct Info {
        x0: f32,
        y: f32,
        values: bool,
        name: String,
        complete: bool,
    }
    // Names centred in a narrow first column start a few points apart; an indented sub-row further.
    const EDGE: f32 = 12.0;
    let left = rows
        .iter()
        .filter_map(|r| r.words.first())
        .map(|w| w.bbox[0])
        .fold(f32::MAX, f32::min);
    let infos: Vec<Info> = rows
        .iter()
        .map(|r| {
            let name = col_join(t, r, roles, &name_roles);
            let own = if own_role == Role::Other && value_roles[0] == Role::Other {
                String::new()
            } else {
                col_join(t, r, roles, &[own_role])
            };
            let values = !numbers(&col_join(t, r, roles, &value_roles)).is_empty()
                || narrow_min && name.trim_end().ends_with(|c: char| c.is_ascii_digit());
            let letters = own.chars().filter(|c| c.is_alphabetic()).count();
            Info {
                x0: r.words.first().map_or(f32::MAX, |w| w.bbox[0]),
                y: r.center(),
                values,
                // Only a row at the left edge: indented rows are a block's sub-rows (TI's conditions).
                complete: values && letters >= 3 && r.words.first().is_some_and(|w| w.bbox[0] <= left + EDGE),
                name,
            }
        })
        .collect();
    let heads: Vec<usize> = (0..infos.len())
        .filter(|&i| {
            infos[i].x0 <= left + EDGE && !infos[i].complete && infos[i].name.chars().any(char::is_alphabetic)
        })
        .collect();
    let head_of: Vec<Option<usize>> = (0..infos.len())
        .map(|i| {
            if heads.contains(&i) {
                return Some(i);
            }
            if infos[i].complete {
                return None;
            }
            let d = |h: usize| (infos[h].y - infos[i].y).abs();
            heads
                .iter()
                .copied()
                .filter(|&h| d(h) <= 45.0)
                .min_by(|&a, &b| d(a).total_cmp(&d(b)).then(a.cmp(&b)))
        })
        .collect();
    (0..infos.len())
        .map(|i| {
            let Some(h) = head_of[i] else {
                return (None, String::new());
            };
            let ctx = (0..infos.len())
                .filter(|&j| j != i && head_of[j] == Some(h) && !infos[j].values)
                .map(|j| infos[j].name.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            (Some(h), ctx.to_lowercase())
        })
        .collect()
}

fn is_vin(v: &Vals) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(input|supply|operating)( pin)? voltage|voltage (at|on|to)? ?(the )?(input|supply)|^v(in|cc|dd)\b").expect("valid regex")
    });
    let sym = v.sym.trim_matches(|c: char| !c.is_alphanumeric() && c != '+');
    let excluded = [
        "enable",
        "en pin",
        "output",
        "esd",
        "logic",
        "feedback",
        "switch",
        "reverse",
        "differential",
        "common mode",
        "common-mode",
        "sense",
        "dropout",
        "threshold",
        "lockout",
        "uvlo",
        "ripple",
        "reject",
        "control",
        "signal",
        "level",
        "voltage high",
        "voltage low",
        "hysteresis",
        // What a converter measures, not what feeds it.
        "full-scale",
        "full scale",
        "bus voltage input",
    ];
    let named = matches!(
        sym,
        "VIN" | "VCC" | "VDD" | "VS" | "VBAT" | "VCCA" | "VDDA" | "V+" | "VSUPPLY" | "PVIN" | "AVDD"
    ) || re.is_match(&v.param);
    // `CE 输入电压` is the input voltage of the enable pin.
    let enable = v
        .param
        .split_whitespace()
        .next()
        .is_some_and(|w| ["ce", "en", "shdn"].contains(&w));
    // The levels of a logic input, of which RP2350 says `Input Voltage` too.
    let level = ["VIL", "VIH"].contains(&sym);
    v.unit == Unit::Volt
        && named
        && !enable
        && !level
        && !v.relative
        && !excluded.iter().any(|x| v.param.contains(x))
}

/// Whether a row names the diode drop below ground (`(1) –0.3 4.0`, where the note's number passes for the minimum).
fn starts_below(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[-−–]\s?0\.\d").expect("valid regex"))
        .is_match(text)
}

/// Whether a rating holds for a moment only (`+40.0 (400ms)`), beside the one that holds for good.
fn is_brief(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\(\s*[<≤]?\s*\d+\s?(?:ms|[µμu]s|ns)\s*\)|transient").expect("valid regex")
    })
    .is_match(text)
}

/// Output voltage a fixed regulator's MPN encodes (`AP2112K-3.3TRG1`, `XY-1V8`).
fn mpn_vout(mpn: &str) -> Option<(f64, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?:^|[^0-9.])(\d{1,2})[.Vv](\d{1,3})(?:[^0-9]|$)").expect("valid regex")
    });
    let c = re.captures(mpn)?;
    let v: f64 = format!("{}.{}", &c[1], &c[2]).parse().ok()?;
    (0.5..=60.0)
        .contains(&v)
        .then(|| (v, format!("{}.{}", &c[1], &c[2])))
}

/// The output voltage of a fixed regulator whose MPN codes it in two digits (`RT9013-33`,
/// `ME6211C33`, `XC6206P332`), taken when the document has an output-voltage row and writes that
/// voltage out (`3.3V`) somewhere, or lists it in a chart of the variants (`3.3 | 3.234 | 3.366`:
/// the nominal value between its limits).
fn coded_vout(doc: &PageText, mpn: &str) -> Option<Extracted> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"[A-Z-](\d)(\d)\d?(?:[A-Z-]|$)").expect("valid regex"));
    let up = mpn.to_uppercase();
    let lines = || {
        doc.pages
            .iter()
            .flat_map(|p| p.lines.iter().map(move |l| (p.number, l)))
    };
    if !lines().any(|(_, l)| l.text.to_lowercase().contains("output voltage")) {
        return None;
    }
    let found = |v: f64, page: u32, bbox, text: String| Extracted {
        property: "output_voltage.nominal".into(),
        value: Value::qty(v, Unit::Volt),
        conditions: Vec::new(),
        page,
        bbox: Some(bbox),
        text,
        confidence: 0.6,
    };
    for c in re.captures_iter(&up) {
        let text = format!("{}.{}", &c[1], &c[2]);
        let v: f64 = text.parse().ok()?;
        if !(0.8..=5.5).contains(&v) {
            continue;
        }
        let said = Regex::new(&format!(r"(?:^|[^0-9.]){}\s?V\b", regex::escape(&text))).ok()?;
        if let Some((page, l)) = lines().find(|(_, l)| said.is_match(&l.text)) {
            return Some(found(v, page, l.bbox, l.text.clone()));
        }
        for p in &doc.pages {
            for row in layout::rows(p) {
                let cs = layout::cells(&row.words);
                if cs.first().is_none_or(|c| c.text() != text) {
                    continue;
                }
                let rest: Vec<f64> = cs[1..]
                    .iter()
                    .filter_map(|c| crate::units::number(&c.text()))
                    .take(2)
                    .collect();
                if let [lo, hi] = rest[..]
                    && lo < v
                    && v < hi
                    && lo >= v * 0.95
                    && hi <= v * 1.05
                    && let Some(b) = row.bbox()
                {
                    return Some(found(v, p.number, b, row.text()));
                }
            }
        }
    }
    None
}

/// The rated output current a title or feature line states (`600mA CMOS LDO`, `Output Current of
/// 1A`, `3A 同步降压稳压器`): below every table value.
fn stated_iout(doc: &PageText) -> Option<Extracted> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?:^|[^0-9.])(\d+(?:\.\d+)?)\s?(mA|A)\b").expect("valid regex"));
    const ABOUT: &[&str] = &[
        "ldo",
        "regulator",
        "output current",
        "load current",
        "converter",
        "step-down",
        "buck",
        "稳压器",
        "降压",
        "输出电流",
    ];
    const NOT: &[&str] = &[
        "limit",
        "quiescent",
        "supply current",
        "ground current",
        "standby",
        "shutdown",
        "leakage",
        "short",
        "ripple",
        "peak",
        "surge",
        "charge",
    ];
    for p in doc.pages.iter().take(2) {
        for l in &p.lines {
            let lower = l.text.to_lowercase();
            if !ABOUT.iter().any(|w| lower.contains(w)) || NOT.iter().any(|w| lower.contains(w)) {
                continue;
            }
            let Some(c) = re.captures(&l.text) else {
                continue;
            };
            let Ok(v) = c[1].parse::<f64>() else { continue };
            let amps = if &c[2] == "mA" { v / 1000.0 } else { v };
            if !(0.05..=30.0).contains(&amps) {
                continue;
            }
            return Some(Extracted {
                property: "output_current.recommended".into(),
                value: Value::qty(amps, Unit::Ampere),
                conditions: Vec::new(),
                page: p.number,
                bbox: Some(l.bbox),
                text: l.text.clone(),
                confidence: 0.5,
            });
        }
    }
    None
}

struct Candidate {
    prio: u8,
    out: Extracted,
    /// Table and block head of the row: rows of one parameter (a supply range per clock speed).
    group: Option<(usize, usize)>,
}

/// Per property chosen: its name, rank (priority, whether the row names the part) and row group.
type Best = (String, (u8, bool), Option<(usize, usize)>);

fn range(min: Option<f64>, max: Option<f64>, unit: Unit) -> Option<Value> {
    (min.is_some() || max.is_some()).then_some(Value::Range { min, max, unit })
}

/// Where a temperature is measured, by the words and the symbol of its row; the ambient when it does not
/// say.
fn reference(p: &str) -> &'static str {
    static JUNCTION: OnceLock<Regex> = OnceLock::new();
    let junction = JUNCTION.get_or_init(|| Regex::new(r"(?i)junction|\bt\s?j\b").expect("valid regex"));
    if junction.is_match(p) {
        "junction_temperature"
    } else if !p.contains("ambient") && p.split_whitespace().any(|w| w == "case") {
        "case_temperature"
    } else {
        "ambient_temperature"
    }
}

/// Whether a temperature is the condition of something else: the ambient up to which a load needs no
/// derating (`a power rating … at an ambient temperature from -55 ℃ to 70 ℃`), the climate of a test room.
/// `Operating temperature -55 … 155 ℃ (derated above 70 ℃)` is still the range.
fn is_condition(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)derat|power rating|rated (?:power|load|dissipation)|full[- ]load|humidity|air pressure|room condition|standard atmosph|降额|额定功率|湿度",
        )
        .expect("valid regex")
    })
    .is_match(text)
            && !text.to_lowercase().contains("operating temp")
}

/// A storage temperature stands only among maximum ratings, so it marks a list without a known title as
/// one.
fn names_storage(text: &str) -> bool {
    translate(&text.to_lowercase()).contains("storage")
}

/// A supply range: the operating one, unless it starts below ground. Only a maximum rating allows the
/// diode drop (`-0.3 … 5.8 V`), whatever the table's title says or fails to say; a lower start is a split
/// supply, which is no single range.
fn supply(
    push: &mut impl FnMut(&str, u8, Option<Value>, f32),
    (lo, hi): (Option<f64>, Option<f64>),
    prio: u8,
    confidence: f32,
) {
    let recommended = "supply_voltage.recommended";
    match lo {
        Some(x) if (-1.0..0.0).contains(&x) => {
            let top = hi.map(|x| Value::qty(x, Unit::Volt));
            push("supply_voltage.abs_max", 0, top, 0.6);
        }
        Some(x) if x < 0.0 => {}
        _ => push(recommended, prio, range(lo, hi, Unit::Volt), confidence),
    }
}

/// A storage, junction or operating temperature row of the maximum ratings (`prio` 1) or of another
/// table (0). `Operating and Storage Temperature Range` gives both ranges. `limits`: the row stands among
/// maximum ratings.
fn temperatures(
    push: &mut impl FnMut(&str, u8, Option<Value>, f32),
    p: &str,
    (lo, hi): (Option<f64>, Option<f64>),
    prio: u8,
    limits: bool,
) {
    let operating = p.contains("operat")
        || p.contains("ambient")
        || p.contains("junction")
        || p.split_whitespace().any(|w| w == "case");
    let both = range(lo, hi, Unit::Celsius);
    if p.contains("storage") {
        push("storage_temperature.abs_max", prio, both.clone(), 0.9);
        if operating && lo.is_some() {
            push(&format!("{}.abs_max", reference(p)), 0, both, 0.6);
        }
    } else if p.contains("junction") && lo.is_none() {
        push("junction_temperature.abs_max", prio, both, 0.85);
    } else if operating && lo.is_some() && !p.contains("lead") && !p.contains("solder") {
        let basis = if limits { "abs_max" } else { "recommended" };
        push(&format!("{}.{basis}", reference(p)), prio, both, 0.7);
    }
}
/// Rows with a value broken over two lines (`−55 to` / `+150`) as one; not `V DD - 0.3 to V CC + 0.3`,
/// whose upper end is on the row.
fn joined_rows(body: &[Row]) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let r = &body[i];
        // `−55 to` with the `+150` on the next line, the unit cell maybe still on this one.
        let open = r.words.iter().enumerate().any(|(k, w)| {
            let opener = w.text == "to" || w.text.ends_with('~');
            opener
                && r.words.get(k + 1).is_none_or(|n| {
                    !n.text
                        .starts_with(|c: char| c.is_ascii_digit() || "+-−–±".contains(c))
                })
                && !r.words[k + 1..]
                    .iter()
                    .any(|n| n.text.chars().any(|c| c.is_ascii_digit()))
                && k > 0
                && r.words[k - 1].text.ends_with(|c: char| c.is_ascii_digit())
        });
        if open && i + 1 < body.len() {
            out.push(r.merged(&body[i + 1]));
            i += 2;
        } else {
            out.push(r.clone());
            i += 1;
        }
    }
    out
}

/// Rating lists outside tables, one `Supply Input Voltage ------ 6V` or `Input Voltage   15V` pair after
/// another, under a maximum-ratings or operating-conditions title. A line with a label and no value
/// heads the lines below it (`Operating Junction Temperature Range` over `Control Section -40°C to
/// 125°C`); a label beside others (two lists side by side) only the lines indented under it.
fn listed(doc: &PageText, tables: &[Table]) -> Vec<Item> {
    static LEADER: OnceLock<Regex> = OnceLock::new();
    // The dash behind the dots is the sign of the value (`......-65°C`).
    let leader =
        LEADER.get_or_init(|| Regex::new(r"[.…·_][-.…·_]{2,}[.…·_]|-{4,}|:\s*").expect("valid regex"));
    let in_table = |r: &Row| {
        tables
            .iter()
            .any(|t| t.page == r.page && t.body.iter().any(|b| (b.center() - r.center()).abs() < 0.5))
    };
    let mut out = Vec::new();
    let mut section = String::new();
    for page in &doc.pages {
        // (x, label, alone on its line)
        let mut contexts: Vec<(f32, String, bool)> = Vec::new();
        for row in layout::rows(page) {
            if let Some(t) = layout::section_change(&section, &row) {
                section = t;
                contexts.clear();
                continue;
            }
            let k = kind(&section);
            if !matches!(k, Kind::AbsMax | Kind::Operating) || in_table(&row) {
                continue;
            }
            // `V CC ........ 6.5V`: before dots stands a name, in a sentence anything may.
            let dotted = row.text().contains("....");
            let compact = |l: &str| l.split_whitespace().collect::<String>();
            let segments: Vec<(f32, String)> = layout::cells(&row.words)
                .iter()
                .flat_map(|c| {
                    leader
                        .split(&c.text())
                        .map(|s| (c.x0, s.trim().to_owned()))
                        .filter(|(_, s)| !s.is_empty())
                        .collect::<Vec<_>>()
                })
                .collect();
            let context_for = |x: f32, contexts: &[(f32, String, bool)]| {
                contexts
                    .iter()
                    .filter(|(cx, _, alone)| *alone || *cx < x - 2.0)
                    .filter(|(cx, _, _)| *cx <= x + 2.0)
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, l, _)| l.clone())
                    .unwrap_or_default()
            };
            let mut labels: Vec<(f32, String)> = Vec::new();
            let mut label = String::new();
            let mut label_x = 0.0;
            let mut label_cell = f32::NAN;
            let mut any = false;
            for (x, s) in &segments {
                let ns = numbers(s);
                let unit = ns.iter().find_map(|n| n.unit);
                let wordy = s.chars().filter(|c| c.is_alphabetic()).count() > 2 * ns.len().max(1) + 2;
                match unit {
                    Some((scale, u)) if !wordy && !label.is_empty() => {
                        let rating: Vec<f64> = ns
                            .iter()
                            .filter_map(|n| match n.unit {
                                Some((s2, u2)) if u2 == u => Some(n.value * s2),
                                Some(_) => None,
                                None => Some(n.value * scale),
                            })
                            .collect();
                        let context = context_for(label_x, &contexts);
                        let param = format!("{context} {label}").trim().to_lowercase();
                        out.push(Item {
                            kind: k,
                            limits: k == Kind::AbsMax,
                            section_has_vout: false,
                            row: row.clone(),
                            vals: Vals {
                                param: translate(&param),
                                own: label.to_lowercase(),
                                sym: if dotted {
                                    compact(&label).to_uppercase()
                                } else {
                                    String::new()
                                },
                                unit: u,
                                min: None,
                                typ: None,
                                max: None,
                                max_all: Vec::new(),
                                rating,
                                relative: relative_re().is_match(s),
                            },
                            group: None,
                        });
                        label.clear();
                        any = true;
                    }
                    _ => {
                        // A label cell after a label cell: the first one stands alone.
                        if !label.is_empty() && *x != label_cell && numbers(&label).is_empty() {
                            labels.push((label_x, std::mem::take(&mut label)));
                        }
                        if label.is_empty() {
                            label_x = *x;
                        } else {
                            label.push(' ');
                        }
                        label_cell = *x;
                        label.push_str(s);
                    }
                }
            }
            if !label.is_empty() && numbers(&label).is_empty() {
                labels.push((label_x, label));
            }
            let alone = !any && segments.len() == 1;
            for (x, l) in labels {
                contexts.retain(|(cx, _, _)| (cx - x).abs() > 15.0);
                contexts.push((x, l, alone));
            }
        }
    }
    out
}

/// Ratings stated in running text, outside any table (`·Storage Temperature Range：-65℃~125℃`,
/// `Industrial Temperature Range −40°C to +125°C`, `Maximum Junction Temperature：145℃`, a label
/// broken from its value at `：-`), below every table value; and the operating range an
/// electrical-characteristics header names (`Applicable over recommended operating range from: TAI =
/// –40°C to +85°C`), which outranks the maximum ratings' `Operating Temperature` (a stress limit).
///
/// `read` are the rows already read: a line among them is not stated a second time.
fn stated_temperatures(doc: &PageText, read: &[Candidate]) -> Vec<Candidate> {
    static RES: OnceLock<[Regex; 4]> = OnceLock::new();
    let [storage, operating, junction, over] = RES.get_or_init(|| {
        let deg = r"\s*(?:°\s?C|℃|ºC|oC)";
        let range = format!(
            r"\s*(?:\([^)]*\))?\s*[:：]?\s*([-–−+]?\s?\d+(?:\.\d+)?)(?:{deg})?\s*(?:to|~|～|…)\s*(\+?\s?\d+(?:\.\d+)?){deg}"
        );
        [
            Regex::new(&format!(r"(?i)storage\s+temp(?:erature|\.)?(?:\s+range)?{range}"))
                .expect("valid regex"),
            Regex::new(&format!(
                r"(?i)(?:operating\s+(?:ambient\s+|free[- ]air\s+)?temp(?:erature|\.)?|ambient\s+temp(?:erature|\.)?|temperature\s+range)(?:\s+range)?{range}"
            ))
            .expect("valid regex"),
            Regex::new(&format!(
                r"(?i)junction\s+temp(?:erature|\.)?\s*[:：]\s*(\d+(?:\.\d+)?){deg}"
            ))
            .expect("valid regex"),
            Regex::new(&format!(
                r"(?i)operating\s+(?:temperature\s+)?range[^.]{{0,20}}?\bT\s?[AJ]\w*\s*=\s*([-–−]?\s?\d+)(?:{deg}|C)?\s*to\s*(\+?\s?\d+)(?:{deg}|C)"
            ))
            .expect("valid regex"),
        ]
    });
    let num = |s: &str| {
        s.replace(['–', '−'], "-")
            .replace([' ', '+'], "")
            .parse::<f64>()
            .ok()
    };
    let was_read = |page: u32, b: [f32; 4]| {
        read.iter().any(|c| {
            c.out.page == page
                && c.out.property.contains("temperature")
                && c.out
                    .bbox
                    .is_some_and(|r| ((r[1] + r[3]) / 2.0 - (b[1] + b[3]) / 2.0).abs() < 3.0)
        })
    };
    let mut out = Vec::new();
    let mut section = String::new();
    for p in &doc.pages {
        let before = kind(&section);
        let mut titles: Vec<(f32, Kind)> = Vec::new();
        for r in layout::rows(p) {
            if let Some(t) = layout::section_change(&section, &r) {
                section = t;
                titles.push((r.center(), kind(&section)));
            }
        }
        for (i, l) in p.lines.iter().enumerate() {
            let limits = match titles
                .iter()
                .rev()
                .find(|(y, _)| *y <= l.bbox[3])
                .map_or(before, |(_, k)| *k)
            {
                Kind::AbsMax => true,
                Kind::Other => p.lines[i.saturating_sub(4)..(i + 5).min(p.lines.len())]
                    .iter()
                    .any(|n| names_storage(&n.text)),
                Kind::Operating | Kind::Electrical => false,
            };
            let mut text = l.text.clone();
            if text.trim_end().ends_with(['：', ':', '-', '–', '−'])
                && let Some(next) = p.lines.get(i + 1)
            {
                text = format!("{} {}", text.trim_end(), next.text);
            }
            let mut push = |property: &str, prio: u8, value: Value| {
                out.push(Candidate {
                    prio,
                    out: Extracted {
                        property: property.into(),
                        value,
                        conditions: Vec::new(),
                        page: p.number,
                        bbox: Some(l.bbox),
                        text: text.clone(),
                        confidence: 0.5,
                    },
                    group: None,
                });
            };
            let ends = |c: regex::Captures| -> Option<Value> {
                range(Some(num(&c[1])?), Some(num(&c[2])?), Unit::Celsius)
            };
            if let Some(v) = over.captures(&text).and_then(ends) {
                push(&format!("{}.recommended", reference(&text)), 2, v);
                continue;
            }
            if was_read(p.number, l.bbox) {
                continue;
            }
            if let Some(v) = storage.captures(&text).and_then(ends) {
                push("storage_temperature.abs_max", 0, v);
            } else if let Some(v) = operating.captures(&text).and_then(ends)
                && !text.to_lowercase().contains("lead")
                && !text.to_lowercase().contains("solder")
                && !is_condition(&text)
            {
                let basis = if limits { "abs_max" } else { "recommended" };
                push(&format!("{}.{basis}", reference(&text)), 0, v);
            }
            if let Some(c) = junction.captures(&text)
                && let Some(v) = range(None, num(&c[1]), Unit::Celsius)
            {
                push("junction_temperature.abs_max", 0, v);
            }
        }
    }
    out
}

/// Chinese parameter names with the English words the rules look for appended.
fn translate(param: &str) -> String {
    const WORDS: &[(&str, &str)] = &[
        ("电源电压", "supply voltage"),
        ("工作电压", "supply voltage"),
        ("输入电压", "input voltage"),
        ("共模", "common mode"),
        ("工作环境温度", "operating ambient temperature"),
        ("工作温度", "operating temperature"),
        ("环境温度", "ambient temperature"),
        ("贮存温度", "storage temperature"),
        ("存储温度", "storage temperature"),
        ("储存温度", "storage temperature"),
        ("结温", "junction temperature"),
        // `节点温度` is a common miswriting of `结点温度`, the junction.
        ("结点温度", "junction temperature"),
        ("节点温度", "junction temperature"),
        ("输出电流", "output current"),
    ];
    let mut out = param.to_owned();
    for (zh, en) in WORDS {
        if param.contains(zh) {
            out.push(' ');
            out.push_str(en);
        }
    }
    out
}

/// A table row (or a listed rating) read for the rules.
struct Item {
    /// The row stands among maximum ratings, whatever the title says.
    limits: bool,
    kind: Kind,
    section_has_vout: bool,
    row: Row,
    vals: Vals,
    group: Option<(usize, usize)>,
}

/// The range that states both ends, where the other states only the same upper one (`TJ 150 °C` beside
/// `TJ, Tstg -55 … 150 °C`).
fn completed(a: &Value, b: &Value) -> Option<Value> {
    let ends = |v: &Value| match v {
        Value::Range { min, max, .. } => Some((*min, (*max)?)),
        _ => None,
    };
    let ((a0, a1), (b0, b1)) = (ends(a)?, ends(b)?);
    if a1 != b1 {
        return None;
    }
    match (a0, b0) {
        (None, Some(_)) => Some(b.clone()),
        (Some(_), None) => Some(a.clone()),
        _ => None,
    }
}

fn union_range(a: &Value, b: &Value) -> Option<Value> {
    let (
        Value::Range {
            min: a0,
            max: a1,
            unit: ua,
        },
        Value::Range {
            min: b0,
            max: b1,
            unit: ub,
        },
    ) = (a, b)
    else {
        return None;
    };
    (ua == ub).then(|| Value::Range {
        min: match (a0, b0) {
            (Some(x), Some(y)) => Some(x.min(*y)),
            (x, y) => x.or(*y),
        },
        max: match (a1, b1) {
            (Some(x), Some(y)) => Some(x.max(*y)),
            (x, y) => x.or(*y),
        },
        unit: *ua,
    })
}

pub(crate) fn ratings(doc: &PageText, hint: &Hint) -> Vec<Extracted> {
    let vout = mpn_vout(&hint.mpn);
    let mut cands: Vec<Candidate> = Vec::new();
    let tables = layout::tables(doc, &kw, &header);
    let mut items: Vec<Item> = Vec::new();
    for (ti, t) in tables.iter().enumerate() {
        let k = table_kind(t);
        let limits = k == Kind::AbsMax || k == Kind::Other && t.body.iter().any(|r| names_storage(&r.text()));
        let section_has_vout = vout.as_ref().is_some_and(|(_, s)| t.section.contains(s.as_str()));
        let roles = table_roles(t);
        let rows = joined_rows(&t.body);
        let blocks = blocks(t, &roles.0, roles.1, &rows);
        // A row without a parameter of its own continues the one above (`AMS1117-3.3` under
        // `Output Voltage`), unless it has a symbol of its own.
        let mut last = String::new();
        let mut last_sym = String::new();
        // `Power Supply Voltages` over the indented `Single Supply 32 Vdc`.
        let mut heading: Option<(f32, String)> = None;
        for (row, (head, ctx)) in rows.iter().zip(&blocks) {
            let x0 = row.words.first().map_or(0.0, |w| w.bbox[0]);
            let Some(mut v) = row_vals(t, &roles, row, &hint.mpn, ctx) else {
                let text = row.text();
                heading = (layout::cells(&row.words).len() == 1
                    && numbers(&text).is_empty()
                    && text.chars().any(char::is_alphabetic))
                .then(|| (x0, text.to_lowercase()));
                let name = col_join(t, row, &roles.0, &[Role::Param]);
                if numbers(&name).is_empty() && name.chars().any(char::is_alphabetic) {
                    last = name.to_lowercase();
                    last_sym = col_join(t, row, &roles.0, &[Role::Sym])
                        .split_whitespace()
                        .collect::<String>()
                        .to_uppercase();
                }
                continue;
            };
            match &heading {
                Some((hx, h)) if x0 > hx + 2.0 => v.param = format!("{h} {}", v.param),
                _ => heading = None,
            }
            if v.own.is_empty() || v.own.starts_with("(note") {
                if v.sym.is_empty() || v.sym == last_sym {
                    v.param = format!("{last} {}", v.param);
                }
            } else {
                last = v.own.clone();
                last_sym = v.sym.clone();
            }
            items.push(Item {
                limits,
                kind: k,
                section_has_vout,
                row: row.clone(),
                vals: v,
                group: head.map(|h| (ti, h)),
            });
        }
    }
    items.extend(listed(doc, &tables));
    for Item {
        limits,
        kind: k,
        section_has_vout,
        row,
        vals: v,
        group,
    } in items
    {
        let p = v.param.as_str();
        let (lo, hi) = v.ends();
        let mut push = |property: &str, prio: u8, value: Option<Value>, confidence: f32| {
            if let Some(value) = value {
                cands.push(Candidate {
                    prio,
                    out: Extracted {
                        property: property.into(),
                        value,
                        conditions: Vec::new(),
                        page: row.page,
                        bbox: row.bbox(),
                        text: row.text(),
                        confidence,
                    },
                    group,
                });
            }
        };
        let celsius = v.unit == Unit::Celsius;
        // The whole row: a sentence laid over the columns has its value apart from its words.
        if celsius && is_condition(&row.text()) {
            continue;
        }
        match k {
            Kind::AbsMax => {
                if is_vin(&v)
                    && v.min.is_some_and(|x| x > 0.0)
                    && v.max.is_some()
                    && !starts_below(&row.text())
                {
                    // A maximum rating starts at ground or below: `1.8 … 6.0 V` is what the part works at.
                    supply(&mut push, (v.min, v.max), 1, 0.8);
                } else if is_vin(&v) && !is_brief(&row.text()) {
                    let top = hi.or_else(|| v.rating.iter().copied().reduce(f64::max));
                    push(
                        "supply_voltage.abs_max",
                        1,
                        top.map(|x| Value::qty(x, Unit::Volt)),
                        0.9,
                    );
                } else if celsius {
                    temperatures(&mut push, p, (lo, hi), 1, limits);
                }
            }
            Kind::Other => {
                if celsius {
                    temperatures(&mut push, p, (lo, hi), 0, limits);
                } else if is_vin(&v) && v.min.is_some() && v.max.is_some() {
                    supply(&mut push, (v.min, v.max), 0, 0.6);
                }
            }
            Kind::Operating => {
                if is_vin(&v) && lo.is_some() && hi.is_some() {
                    supply(&mut push, (lo, hi), 1, 0.9);
                } else if celsius
                    && (p.contains("operat")
                        || p.contains("ambient")
                        || p.contains("junction")
                        || p.contains("free-air")
                        || p.contains("temperature range"))
                    && !p.contains("storage")
                    && !p.contains("lead")
                    && !p.contains("solder")
                {
                    push(
                        &format!("{}.recommended", reference(p)),
                        3,
                        range(lo, hi, Unit::Celsius),
                        0.9,
                    );
                } else if v.unit == Unit::Ampere
                    && (p.contains("output current") || p.contains("load current"))
                {
                    push(
                        "output_current.recommended",
                        3,
                        hi.map(|x| Value::qty(x, Unit::Ampere)),
                        0.85,
                    );
                }
            }
            Kind::Electrical => {
                if is_vin(&v) && v.min.is_some() && v.max.is_some() {
                    supply(&mut push, (v.min, v.max), 0, 0.7);
                }
                let excluded = [
                    "dropout",
                    "noise",
                    "temperature",
                    "discharge",
                    "coefficient",
                    "accuracy",
                    "line",
                    "load",
                    "high",
                    "low",
                    "enable",
                    "threshold",
                    "ripple",
                ];
                if v.unit == Unit::Volt
                    && p.contains("output voltage")
                    && !excluded.iter().any(|x| p.contains(x))
                    && let Some((want, _)) = vout
                    && let Some(x) = v.single()
                    && (x - want).abs() <= want * 0.02
                {
                    push(
                        "output_voltage.nominal",
                        if section_has_vout { 2 } else { 1 },
                        Some(Value::qty(x, Unit::Volt)),
                        0.85,
                    );
                } else if v.unit == Unit::Ampere
                    && p.contains("output current")
                    && !["short", "limit", "foldback", "quiescent", "leakage", "reverse"]
                        .iter()
                        .any(|x| p.contains(x))
                {
                    let x = v.max.or(v.typ).or(v.min).or_else(|| v.rating.first().copied());
                    let prio = if section_has_vout { 2 } else { 1 };
                    push(
                        "output_current.recommended",
                        prio,
                        x.map(|x| Value::qty(x, Unit::Ampere)),
                        0.8,
                    );
                }
            }
        }
    }
    let stated = stated_temperatures(doc, &cands);
    cands.extend(stated);
    if vout.is_none()
        && let Some(e) = coded_vout(doc, &hint.mpn)
    {
        cands.push(Candidate {
            prio: 0,
            out: e,
            group: None,
        });
    }
    if let Some(e) = stated_iout(doc) {
        cands.push(Candidate {
            prio: 0,
            out: e,
            group: None,
        });
    }
    // The current an electrical table or a title states for the output is the load the part is specified
    // for, an operating limit like the one of the operating conditions; so is an input voltage range.
    // Rows of one grade among others (`temperature CH340C/CH340N/…`): at equal priority the row that
    // names the part wins.
    let up = hint.mpn.to_uppercase();
    let named = |text: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 5 && w.chars().any(|c| c.is_ascii_digit()))
            .any(|w| up.starts_with(&w.to_uppercase()))
    };
    let mut out: Vec<Extracted> = Vec::new();
    let mut best: Vec<Best> = Vec::new();
    for c in cands {
        let rank = (c.prio, named(&c.out.text));
        match best.iter().position(|(p, _, _)| *p == c.out.property) {
            None => {
                best.push((c.out.property.clone(), rank, c.group));
                out.push(c.out);
            }
            Some(i)
                if c.out.property == "junction_temperature.abs_max"
                    && let Some(v) = completed(&out[i].value, &c.out.value) =>
            {
                if v == c.out.value {
                    out[i] = c.out;
                }
                best[i].1 = best[i].1.max(rank);
            }
            Some(i) if rank > best[i].1 => {
                best[i] = (c.out.property.clone(), rank, c.group);
                out[i] = c.out;
            }
            // Several rows of one parameter, none of which names the part: one per grade or clock speed
            // (`3.0 … 3.6 V` at 133 MHz, `2.7 … 3.0 V` at 104 MHz). A supply is then the range they
            // cover together.
            Some(i)
                if c.out.property.ends_with(".recommended")
                    && rank == best[i].1
                    && c.group.is_some()
                    && c.group == best[i].2
                    && c.out.value != out[i].value =>
            {
                if c.out.property == "supply_voltage.recommended"
                    && let Some(u) = union_range(&out[i].value, &c.out.value)
                {
                    out[i].value = u;
                }
                if !zs_schema::covers_grades(&out[i].conditions) {
                    out[i].conditions.push(zs_schema::several_grades());
                }
            }
            Some(_) => {}
        }
    }
    drop_impossible(&mut out);
    out
}

/// Takes out what cannot be: a supply whose maximum is not above ground, and an operating range that goes beyond the
/// maximum, which was read from a row about something else.
fn drop_impossible(out: &mut Vec<Extracted>) {
    let top = |e: &Extracted| match e.value {
        Value::Quantity { value, .. } => Some(value),
        Value::Range { max, .. } => max,
        _ => None,
    };
    let limit = "supply_voltage.abs_max";
    out.retain(|e| e.property != limit || top(e).is_some_and(|v| v > 0.0));
    // The upper end of the range stands on another line and was not found.
    out.retain(|e| e.property != "storage_temperature.abs_max" || top(e).is_none_or(|v| v > 0.0));
    let limit = out.iter().find(|e| e.property == limit).and_then(top);
    out.retain(|e| {
        let beyond = |l: f64| top(e).is_some_and(|v| v > l);
        e.property != "supply_voltage.recommended" || !limit.is_some_and(beyond)
    });
}
