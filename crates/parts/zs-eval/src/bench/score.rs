//! Answers against label files. A value the document leaves open (`ambiguous`) is right in each of its
//! readings; names are equal by the guideline's rules (`data/truth/GUIDELINE.md`, "Not a difference") and,
//! counted apart, character by character.

use super::answer::{Answer, DimensionRow, Field, PinRow, Place, RatingRow};
use super::config::Section;
use super::newer;
use super::run::Outcome;
use crate::truth::format::{
    Condition, Dimension, Fact, LabelFile, LandPattern, Limits, Meaning, Order, Pin, Rating, Span, Stated,
};
use crate::truth::{Ask, ball_grid, canonical, in_box, norm, stands, vocab};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use zs_extract::PageText;

/// Of one metric: right, answered, and what there was to answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub right: usize,
    pub answered: usize,
    pub total: usize,
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, o: Count) {
        self.right += o.right;
        self.answered += o.answered;
        self.total += o.total;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Right,
    Wrong,
    Abstained,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Score {
    pub counts: BTreeMap<String, Count>,
    /// Per section: the verdict and the method's confidence.
    #[serde(skip)]
    pub sections: BTreeMap<Section, (Verdict, f64)>,
    /// Sections that the category of the part does not ask.
    #[serde(skip)]
    pub not_asked: BTreeSet<Section>,
    /// What was wrong or missing, for `dev` only.
    pub misses: Vec<String>,
}

impl Score {
    pub fn count(&mut self, metric: &str, right: usize, answered: usize, total: usize) {
        *self.counts.entry(metric.to_owned()).or_default() += Count {
            right,
            answered,
            total,
        };
    }

    /// A document is delivered when every section of the scope is, and as sure as the least sure one.
    /// A section that the category does not ask is left out. `None` when one it does ask is not labelled, or none is left:
    /// such a document says nothing about the scope.
    pub fn verdict(&self, scope: &[Section]) -> Option<(Verdict, f64)> {
        let all: Vec<(Verdict, f64)> = scope
            .iter()
            .filter(|s| !self.not_asked.contains(s))
            .map(|s| self.sections.get(s).copied())
            .collect::<Option<_>>()?;
        if all.is_empty() {
            return None;
        }
        let v = if all.iter().any(|x| x.0 == Verdict::Abstained) {
            Verdict::Abstained
        } else if all.iter().any(|x| x.0 == Verdict::Wrong) {
            Verdict::Wrong
        } else {
            Verdict::Right
        };
        Some((v, all.iter().map(|x| x.1).fold(1.0, f64::min)))
    }
}

fn json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or_default()
}

pub fn same_text(a: &str, b: &str) -> bool {
    norm::fold(a) == norm::fold(b)
}

/// The exposed pad under any of its names.
fn pad(number: &str, terminals: u32) -> bool {
    let n = number.trim().to_uppercase();
    matches!(n.as_str(), "EP" | "EPAD" | "PAD" | "TAB" | "0") || n == (terminals + 1).to_string()
}

/// Printed but hidden: no answer to it counts, neither for a method nor against it.
pub fn hidden<T>(f: &Fact<T>) -> bool {
    matches!(f, Fact::Unreadable { .. })
}

/// `hides`: a label of the section is unreadable. A method that then says `partial` has seen what is there,
/// so with everything else right it has delivered.
pub fn verdict<T>(f: &Field<T>, right: bool, hides: bool) -> (Verdict, f64) {
    let delivered = f.delivered() || hides && right && f.rows().is_some();
    let v = match (delivered, right) {
        (false, _) => Verdict::Abstained,
        (true, true) => Verdict::Right,
        (true, false) => Verdict::Wrong,
    };
    (v, f.confidence())
}

pub fn score(l: &LabelFile, o: &Outcome, text: &PageText) -> Score {
    let mut s = Score::default();
    let answer = &o.answer;
    let a = answer;
    // A changed copy labels one fact and calls that partial: only what is given there is compared, and
    // whatever else the method says about the page is neither right nor wrong.
    let partial = l.partial();
    let given = |section: &str| {
        partial
            .as_ref()
            .is_none_or(|p| p.iter().any(|x| x.trim_start_matches("package.") == section))
    };
    let whole = partial.is_none();
    let category = l.category.as_deref().and_then(vocab::category);
    let asked = |a: Ask| {
        let labelled = match category {
            Some(c) => c.asks.contains(&a),
            // Files from before guideline 3.
            None => matches!(a, Ask::Pins | Ask::Ratings),
        };
        // An older prompt has no such question, so its answer says nothing about it.
        let put = match a {
            Ask::Table => !answer.table.unasked(),
            Ask::Contacts => !answer.contacts.unasked(),
            Ask::Mechanical => !answer.mechanical.unasked(),
            _ => true,
        };
        labelled && put
    };
    for (section, ask) in [
        (Section::Pins, Ask::Pins),
        (Section::Ratings, Ask::Ratings),
        (Section::Table, Ask::Table),
        (Section::Codes, Ask::Table),
        (Section::Contacts, Ask::Contacts),
        (Section::Mechanical, Ask::Mechanical),
    ] {
        if !asked(ask) {
            s.not_asked.insert(section);
        }
    }
    if asked(Ask::Pins) && given("pins") {
        pins(l, a, &mut s);
    }
    if given("dimensions") {
        let list = &l.labels.package.dimensions;
        let grid = ball_grid(l.labels.pins.iter().map(|p| p.number.as_str()));
        let answer = turned(list, &a.dimensions, grid);
        let v = dimensions("dimensions", list, &answer, whole, &mut s);
        s.sections.insert(Section::Dimensions, v);
    }
    if given("land_pattern") {
        let none = Vec::new();
        let land = match &l.labels.land_pattern {
            LandPattern::Dimensions(d) => d,
            LandPattern::NotStated { .. } => &none,
        };
        let v = dimensions("land_pattern", land, &a.land_pattern, whole, &mut s);
        s.sections.insert(Section::LandPattern, v);
    }
    if asked(Ask::Ratings) && given("ratings") {
        ratings(l, a, whole, &mut s);
    }
    if given("ordering") {
        ordering(l, a, whole, &mut s);
    }
    if asked(Ask::Table) && given("table") && !newer::table(l, a, &mut s) {
        s.not_asked.insert(Section::Table);
    }
    if asked(Ask::Table) && given("codes") {
        let label = l.labels.codes.as_ref().and_then(Stated::given);
        newer::codes(label, a, &mut s);
    }
    if asked(Ask::Contacts) && given("contacts") {
        let label = l.labels.contacts.as_ref().and_then(Stated::given);
        newer::contacts(label, a, &mut s);
    }
    if asked(Ask::Mechanical) && given("mechanical") {
        let label = l.labels.mechanical.as_ref().and_then(Stated::given);
        let label = label.map(Vec::as_slice).unwrap_or_default();
        newer::mechanical(label, a, whole, &mut s);
    }
    newer::roles(l, a, &mut s);
    if whole {
        package(l, a, &mut s);
        pages(l, o, &mut s);
    }
    words(l, o, text, &mut s);
    s
}
fn name_right(label: &Fact<String>, name: Option<&str>, eq: impl Fn(&str, &str) -> bool) -> bool {
    match name {
        None => label.values().is_empty(),
        Some(n) => label.values().iter().any(|v| eq(v, n)),
    }
}

fn pins(l: &LabelFile, a: &Answer, s: &mut Score) {
    let n = l.target.terminals;
    let labels: &[Pin] = &l.labels.pins;
    let hides = labels.iter().any(|p| hidden(&p.name));
    let Some(rows) = a.pins.rows() else {
        let n = labels.iter().filter(|p| !hidden(&p.name)).count();
        s.count("pins", 0, 0, n);
        s.count("pins.strict", 0, 0, n);
        s.count("pins.without_overbars", 0, 0, n);
        s.count("pinouts", 0, 0, 1);
        s.sections.insert(Section::Pins, verdict(&a.pins, false, hides));
        return;
    };
    let find = |number: &str| -> Option<&PinRow> {
        rows.iter().find(|r| same_text(&r.number, number)).or_else(|| {
            pad(number, n)
                .then(|| rows.iter().find(|r| pad(&r.number, n)))
                .flatten()
        })
    };
    let mut wrong = 0;
    for p in labels.iter().filter(|p| !hidden(&p.name)) {
        let got = find(&p.number);
        let right = got.is_some_and(|r| name_right(&p.name, r.name.as_deref(), same_text));
        let strict = got.is_some_and(|r| name_right(&p.name, r.name.as_deref(), |x, y| x == y));
        let answered = usize::from(got.is_some());
        s.count("pins", usize::from(right), answered, 1);
        s.count("pins.strict", usize::from(strict), answered, 1);
        // A text layer does not know overbars: how much of what is wrong is only that?
        let bare = got.is_some_and(|r| {
            name_right(&p.name, r.name.as_deref(), |x, y| {
                norm::plain(x) == norm::plain(y)
            })
        });
        s.count("pins.without_overbars", usize::from(bare), answered, 1);
        if let Some(r) = got {
            anchor(&p.name, &r.at, right, s);
            newer::functions(p, r, s);
            if let Some(t) = p.r#type.as_ref().filter(|t| !t.values().is_empty()) {
                let ok = r
                    .r#type
                    .as_deref()
                    .is_some_and(|x| name_right(t, Some(x), same_text));
                s.count("pins.type", usize::from(ok), usize::from(r.r#type.is_some()), 1);
            }
        }
        if !right {
            wrong += 1;
            s.misses.push(format!(
                "pins/{}: {:?} instead of {:?}",
                p.number,
                got.map(|r| r.name.as_deref().unwrap_or("not stated")),
                p.name.values()
            ));
        }
    }
    // With a sample nobody knows whether another number is one too many.
    if l.labels.pins_complete {
        for r in rows {
            let known = labels
                .iter()
                .any(|p| same_text(&p.number, &r.number) || pad(&p.number, n) && pad(&r.number, n));
            if !known {
                wrong += 1;
                s.count("pins", 0, 1, 0);
                s.misses
                    .push(format!("pins/{}: is no pin of the label", r.number));
            }
        }
    }
    let v = verdict(&a.pins, wrong == 0, hides);
    s.count(
        "pinouts",
        usize::from(v.0 == Verdict::Right),
        usize::from(v.0 != Verdict::Abstained),
        1,
    );
    s.sections.insert(Section::Pins, v);
}

/// Whether the method points at the same place: its box and the label's touch.
pub fn anchor<T>(label: &Fact<T>, at: &Place, right: bool, s: &mut Score) {
    let (Fact::Read { page, bbox, .. }, true) = (label, right) else {
        return;
    };
    let hit = at.page == Some(*page)
        && at.bbox.is_some_and(|b| {
            b[0] <= bbox[2] + 4.0 && b[2] >= bbox[0] - 4.0 && b[1] <= bbox[3] + 4.0 && b[3] >= bbox[1] - 4.0
        });
    s.count(
        "anchor.page",
        usize::from(at.page == Some(*page)),
        usize::from(at.page.is_some()),
        1,
    );
    s.count("anchor.box", usize::from(hit), usize::from(at.bbox.is_some()), 1);
}

fn in_mm(s: &Span) -> Option<[Option<f64>; 3]> {
    let k = match s.unit.trim() {
        "m" => 1000.0,
        // Angles compare as they are.
        u if norm::fold(u).starts_with('°') || u.starts_with("deg") => 1.0,
        u => crate::truth::millimetres(u)?,
    };
    Some([s.min, s.nom, s.max].map(|x| x.map(|x| x * k)))
}

/// Within the printed tolerance: every number both give is the same, up to rounding between inch and
/// millimetre; a single number may also lie between the label's limits.
pub fn within(label: &Span, got: &Span) -> bool {
    let (Some(l), Some(g)) = (in_mm(label), in_mm(got)) else {
        return false;
    };
    let near = |a: f64, b: f64| (a - b).abs() <= 0.006;
    if g.iter().all(Option::is_none) {
        return false;
    }
    let low = l.iter().flatten().copied().fold(f64::MAX, f64::min) - 0.006;
    let high = l.iter().flatten().copied().fold(f64::MIN, f64::max) + 0.006;
    let one_sided = l.iter().flatten().count() == 1;
    let mut shared = 0;
    for (a, b) in l.iter().zip(&g) {
        match (a, b) {
            (Some(a), Some(b)) if near(*a, *b) => shared += 1,
            (Some(_), Some(_)) => return false,
            // A single number in the wrong column (BSC as a maximum) says the same length.
            (None, Some(b)) if !(low..=high).contains(b) => return false,
            _ => {}
        }
    }
    let given = g.iter().flatten().count();
    shared > 0 || given == 1 && (one_sided || g[1].is_some())
}

fn exact(label: &Span, got: &Span) -> bool {
    canonical("value", Some(&json(label))) == canonical("value", Some(&json(got)))
}

/// The answer with body length and width exchanged where the label carries no letters for them, the body is
/// square or a ball grid, and only the exchange makes both right: the guideline calls that no difference.
fn turned(labels: &[Dimension], f: &Field<Vec<DimensionRow>>, grid: bool) -> Field<Vec<DimensionRow>> {
    let mut out = f.clone();
    let label = |m: Meaning| {
        let mut hits = labels.iter().filter(|d| d.meaning == m);
        let d = hits.next()?;
        let bare = hits.next().is_none() && d.symbol.is_none();
        (bare && !hidden(&d.value)).then_some(d)
    };
    let (Some(l), Some(w)) = (label(Meaning::BodyLength), label(Meaning::BodyWidth)) else {
        return out;
    };
    let square = l.value.values().iter().any(|x| {
        w.value
            .values()
            .iter()
            .any(|y| exact(x, y) || x.nom.is_some() && x.nom == y.nom)
    });
    if !(grid || square) {
        return out;
    }
    let Some(rows) = out.rows_mut() else {
        return out;
    };
    let at = |rows: &[DimensionRow], m: Meaning| {
        let mut hits = (0..rows.len()).filter(|i| rows[*i].meaning == m);
        hits.next().filter(|_| hits.next().is_none())
    };
    if let (Some(i), Some(j)) = (at(rows, Meaning::BodyLength), at(rows, Meaning::BodyWidth)) {
        let fits = |d: &Dimension, r: &DimensionRow| d.value.values().iter().any(|v| within(v, &r.span));
        let straight = fits(l, &rows[i]) && fits(w, &rows[j]);
        if !straight && fits(l, &rows[j]) && fits(w, &rows[i]) {
            rows[i].meaning = Meaning::BodyWidth;
            rows[j].meaning = Meaning::BodyLength;
        }
    }
    out
}

fn dimensions(
    name: &str,
    labels: &[Dimension],
    f: &Field<Vec<DimensionRow>>,
    whole: bool,
    s: &mut Score,
) -> (Verdict, f64) {
    let of = |other: bool| -> Vec<&Dimension> {
        labels
            .iter()
            .filter(|d| !hidden(&d.value) && (d.meaning == Meaning::Other) == other)
            .collect()
    };
    let (mut main, other) = (of(false), of(true));
    let unseen: Vec<&Dimension> = labels.iter().filter(|d| hidden(&d.value)).collect();
    let empty = Vec::new();
    let rows = f.rows().unwrap_or(&empty);
    // Whoever has an answer takes it first: a missing row must not take its neighbour's and make two misses.
    main.sort_by_cached_key(|d| {
        let fits =
            |r: &&DimensionRow| r.meaning == d.meaning && d.value.values().iter().any(|v| within(v, &r.span));
        let named = rows.iter().filter(fits).any(|r| r.symbol == d.symbol);
        (!named, !rows.iter().any(|r| fits(&r)))
    });
    let mut wrong = 0;
    let mut used = vec![false; rows.len()];
    for d in &main {
        // Symbols tell two rows of one meaning apart; without them the value has to.
        let mut hits: Vec<usize> = (0..rows.len())
            .filter(|i| !used[*i] && rows[*i].meaning == d.meaning)
            .collect();
        let ok = |i: usize| d.value.values().iter().any(|v| within(v, &rows[i].span));
        hits.sort_by_key(|i| (!ok(*i), rows[*i].symbol != d.symbol));
        let right = hits.first().is_some_and(|i| ok(*i));
        let strict = hits
            .first()
            .is_some_and(|i| d.value.values().iter().any(|v| exact(v, &rows[*i].span)));
        let answered = usize::from(!hits.is_empty());
        s.count(name, usize::from(right), answered, 1);
        s.count(&format!("{name}.exact"), usize::from(strict), answered, 1);
        if let Some(i) = hits.first() {
            used[*i] = true;
            anchor(&d.value, &rows[*i].at, right, s);
        }
        if !right {
            wrong += 1;
            if f.rows().is_some() {
                s.misses.push(format!(
                    "{name}/{:?}: {:?} instead of {:?}",
                    d.meaning,
                    hits.first().map(|i| &rows[*i].span),
                    d.value.values()
                ));
            }
        }
    }
    // After the readable ones have taken theirs, so that a hidden one cannot cover a wrong answer.
    for d in &unseen {
        if let Some(i) = (0..rows.len())
            .filter(|i| !used[*i] && rows[*i].meaning == d.meaning)
            .min_by_key(|i| rows[*i].symbol != d.symbol)
        {
            used[i] = true;
        }
    }
    for (r, _) in rows
        .iter()
        .zip(&used)
        .filter(|(r, u)| whole && !**u && r.meaning != Meaning::Other)
    {
        wrong += 1;
        s.count(name, 0, 1, 0);
        s.misses.push(format!(
            "{name}/{:?}: {:?} is not in the label",
            r.meaning, r.span
        ));
    }
    // What `other` holds differs too much between two honest readers to decide about a document.
    if f.rows().is_some() {
        for d in other {
            let hit = rows
                .iter()
                .any(|r| r.symbol == d.symbol && d.value.values().iter().any(|v| within(v, &r.span)));
            s.count(&format!("{name}.other"), usize::from(hit), usize::from(hit), 1);
        }
    }
    verdict(f, wrong == 0, !unseen.is_empty())
}

fn limits_same(a: &Limits, b: &Limits) -> bool {
    canonical("value", Some(&json(a))) == canonical("value", Some(&json(b)))
}

/// Conditions that hold a number, or a pin, by what they set and not by what they are called: `TC`, `T_C`
/// and `case` all come with 25 °C. What is said in words stands apart: two honest readers copy the same
/// limit and disagree about how many of the words beside it belong to it.
pub fn conditions(c: &[Condition]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut numbers, mut words) = (BTreeSet::new(), BTreeSet::new());
    for c in c {
        let t = norm::fold(&format!("{}{}", c.value, c.unit.as_deref().unwrap_or_default()));
        let name = c.name.trim().to_lowercase();
        let first = zs_extract::units::numbers(&t).first().copied();
        match first {
            _ if name == "pin" => {
                numbers.insert(format!("pin {t}"));
            }
            Some(n) if name != "note" => {
                numbers.insert(match n.unit {
                    Some((k, u)) => format!("{:.6e} {u:?}", n.value * k),
                    None => format!("{:.6e}", n.value),
                });
            }
            _ => {
                words.insert(t.to_lowercase().trim_end_matches('.').to_owned());
            }
        }
    }
    (numbers, words)
}
fn ratings(l: &LabelFile, a: &Answer, whole: bool, s: &mut Score) {
    let empty = Vec::new();
    let rows = a.ratings.rows().unwrap_or(&empty);
    let mut used = vec![false; rows.len()];
    let mut wrong = 0;
    let (unseen, mut seen): (Vec<&Rating>, Vec<&Rating>) =
        l.labels.ratings.iter().partition(|x| hidden(&x.value));
    // As for the dimensions: the sure pairs first.
    seen.sort_by_cached_key(|x| {
        let fit = best(x, rows, &used).1;
        (!(fit.limits && fit.numbers), !fit.limits, !fit.numbers)
    });
    for x in seen {
        let (hit, fit) = best(x, rows, &used);
        let full = fit.limits && fit.numbers;
        let answered = usize::from(hit.is_some());
        s.count("ratings", usize::from(full), answered, 1);
        s.count("ratings.limits", usize::from(fit.limits), answered, 1);
        s.count("ratings.with_words", usize::from(full && fit.words), answered, 1);
        if fit.limits && fit.has_words {
            s.count("ratings.words", usize::from(fit.words), 1, 1);
        }
        if let Some(i) = hit {
            used[i] = true;
            anchor(&x.value, &rows[i].at, full, s);
            if full && (rows[i].on.is_some() || x.on.is_some()) {
                let on = rows[i].on.is_some() == x.on.is_some();
                s.count("ratings.on", usize::from(on), 1, 1);
            }
        }
        if !full {
            wrong += 1;
            if a.ratings.rows().is_some() {
                s.misses.push(format!(
                    "ratings/{} ({:?}) {:?}: {:?} instead of {:?}",
                    x.quantity,
                    x.basis,
                    x.conditions.iter().map(|c| &c.value).collect::<Vec<_>>(),
                    hit.map(|i| (&rows[i].limits, &rows[i].conditions)),
                    x.value.values()
                ));
            }
        }
    }
    for x in &unseen {
        if let (Some(i), ..) = best(x, rows, &used) {
            used[i] = true;
        }
    }
    for (r, _) in rows.iter().zip(&used).filter(|(_, u)| whole && !**u) {
        wrong += 1;
        s.count("ratings", 0, 1, 0);
        s.misses.push(format!(
            "ratings/{} ({:?}): {:?} is not in the label",
            r.quantity, r.basis, r.limits
        ));
    }
    let v = verdict(&a.ratings, wrong == 0, !unseen.is_empty());
    s.sections.insert(Section::Ratings, v);
}

#[derive(Clone, Copy, Default)]
struct Fit {
    limits: bool,
    numbers: bool,
    words: bool,
    /// Label or answer has a condition in words.
    has_words: bool,
}

/// The row that fits a label best, and in what.
fn best(x: &Rating, rows: &[RatingRow], used: &[bool]) -> (Option<usize>, Fit) {
    let want = conditions(&x.conditions);
    let judge = |r: &RatingRow| {
        let got = conditions(&r.conditions);
        Fit {
            limits: match &r.limits {
                None => x.value.values().is_empty(),
                Some(g) => x.value.values().iter().any(|v| limits_same(v, g)),
            },
            numbers: got.0 == want.0,
            words: got.1 == want.1,
            has_words: !got.1.is_empty() || !want.1.is_empty(),
        }
    };
    (0..rows.len())
        .filter(|i| !used[*i] && rows[*i].quantity == x.quantity && rows[*i].basis == x.basis)
        .map(|i| (i, judge(&rows[i])))
        .min_by_key(|(i, f)| {
            // Three rows of one quantity differ in their conditions: those tell which one was meant.
            (!(f.limits && f.numbers), !f.limits, !f.numbers, !f.words, *i)
        })
        .map_or((None, Fit::default()), |(i, f)| (Some(i), f))
}
fn ordering(l: &LabelFile, a: &Answer, whole: bool, s: &mut Score) {
    let (unseen, labels): (Vec<&Order>, Vec<&Order>) =
        l.labels.ordering.iter().partition(|o| hidden(&o.number));
    let empty = Vec::new();
    let rows = a.ordering.rows().unwrap_or(&empty);
    let mut found = BTreeSet::new();
    for o in &labels {
        let hit = rows
            .iter()
            .position(|r| name_right(&o.number, Some(&r.number), same_text));
        s.count(
            "ordering",
            usize::from(hit.is_some()),
            usize::from(hit.is_some()),
            1,
        );
        if let Some(i) = hit {
            found.insert(i);
            anchor(&o.number, &rows[i].at, true, s);
        } else if a.ordering.rows().is_some() {
            s.misses
                .push(format!("ordering: {:?} is missing", o.number.values()));
        }
    }
    // A number too many may be the one nobody can read.
    let extra = if whole {
        (rows.len() - found.len()).saturating_sub(unseen.len())
    } else {
        0
    };
    s.count("ordering", 0, extra, 0);
    let all = extra == 0 && found.len() == labels.len();
    let v = verdict(&a.ordering, all, !unseen.is_empty());
    s.sections.insert(Section::Ordering, v);
}

fn package(l: &LabelFile, a: &Answer, s: &mut Score) {
    if l.labels.package.family_as_printed.values().is_empty() {
        return;
    }
    let family = a
        .package
        .rows()
        .and_then(|r| r.first())
        .and_then(|r| r.family.as_deref());
    let right = |v: &String, g: &str| {
        same_text(v, g)
            || crate::label::parsed(v)
                .zip(crate::label::parsed(g))
                .is_some_and(|(v, g)| crate::label::same_package(&v, &g))
    };
    let ok = family.is_some_and(|g| {
        l.labels
            .package
            .family_as_printed
            .values()
            .iter()
            .any(|v| right(v, g))
    });
    s.count("package", usize::from(ok), usize::from(family.is_some()), 1);
}

/// Whether the extractor got every page that holds the facts, list by list, and how many it got.
fn pages(l: &LabelFile, o: &Outcome, s: &mut Score) {
    if o.pages_read.is_empty() {
        return;
    }
    let none = Vec::new();
    let lists = [
        ("pin_pages", &l.labels.pin_pages),
        ("drawing_pages", &l.labels.drawing_pages),
        ("rating_pages", &l.labels.rating_pages),
        ("ordering_pages", &l.labels.ordering_pages),
        ("table_pages", l.labels.table_pages.as_ref().unwrap_or(&none)),
        (
            "mechanical_pages",
            l.labels.mechanical_pages.as_ref().unwrap_or(&none),
        ),
    ];
    for (name, list) in lists {
        if name == "table_pages" && l.labels.table_pages.is_none()
            || name == "mechanical_pages" && l.labels.mechanical_pages.is_none()
        {
            continue;
        }
        let hit = list.iter().filter(|p| o.pages_read.contains(p)).count();
        s.count(&format!("found.{name}"), hit, list.len(), list.len());
        if let Some(got) = o.answer.pages.rows().and_then(|r| r.get(name)) {
            let right = got.iter().filter(|p| list.contains(p)).count();
            s.count(&format!("named.{name}"), right, got.len(), list.len());
        }
    }
    s.count(
        "pages read",
        o.pages_read.len(),
        l.document.pages as usize,
        l.document.pages as usize,
    );
}

/// Of the reader alone: do the words the labels quote stand in its text where the labels say? Only text
/// readers are asked, and only on the pages they read.
fn words(l: &LabelFile, o: &Outcome, text: &PageText, s: &mut Score) {
    let mut all = Vec::new();
    crate::truth::anchors("", &json(&l.labels), &mut all);
    for a in all {
        let Some(quote) = &a.text else { continue };
        let Some(page) = text.pages.iter().find(|p| p.number == a.page) else {
            continue;
        };
        let near = in_box(page, a.bbox);
        let joined = near.concat();
        let ok = norm::quoted(quote).iter().all(|q| stands(q, &near, &joined));
        if o.pages_read.contains(&a.page) {
            s.count(
                "words of the text layer",
                usize::from(ok),
                usize::from(!near.is_empty()),
                1,
            );
        }
    }
}

/// Whether two answers deliver a section and say the same in it.
pub fn same_section(name: &str, a: &Answer, b: &Answer) -> bool {
    fn both<'a, T>(a: &'a Field<T>, b: &'a Field<T>) -> Option<(&'a T, &'a T)> {
        (a.delivered() && b.delivered())
            .then(|| a.rows().zip(b.rows()))
            .flatten()
    }
    fn each<R>(a: &[R], b: &[R], same: impl Fn(&R, &R) -> bool) -> bool {
        a.len() == b.len()
            && a.iter().all(|x| b.iter().any(|y| same(x, y)))
            && b.iter().all(|y| a.iter().any(|x| same(x, y)))
    }
    let dims = |x: &DimensionRow, y: &DimensionRow| x.meaning == y.meaning && within(&x.span, &y.span);
    match name {
        "pins" => both(&a.pins, &b.pins).is_some_and(|(x, y)| {
            each(x, y, |p, q| {
                same_text(&p.number, &q.number)
                    && match (&p.name, &q.name) {
                        (Some(m), Some(n)) => same_text(m, n),
                        (m, n) => m == n,
                    }
            })
        }),
        "dimensions" => both(&a.dimensions, &b.dimensions).is_some_and(|(x, y)| each(x, y, dims)),
        "land_pattern" => both(&a.land_pattern, &b.land_pattern).is_some_and(|(x, y)| each(x, y, dims)),
        "ratings" => both(&a.ratings, &b.ratings).is_some_and(|(x, y)| {
            each(x, y, |p, q| {
                p.quantity == q.quantity
                    && p.basis == q.basis
                    && conditions(&p.conditions).0 == conditions(&q.conditions).0
                    && match (&p.limits, &q.limits) {
                        (Some(m), Some(n)) => limits_same(m, n),
                        (m, n) => m.is_none() && n.is_none(),
                    }
            })
        }),
        "ordering" => both(&a.ordering, &b.ordering)
            .is_some_and(|(x, y)| each(x, y, |p, q| same_text(&p.number, &q.number))),
        _ => false,
    }
}
