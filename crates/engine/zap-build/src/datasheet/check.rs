//! Compares a draft with the pages it says it was read from. No check here trusts whoever wrote the draft, and none can
//! tell that a fact is right: what it finds is wrong or cannot be shown, and what it does not find still waits for a person.

use std::collections::BTreeMap;

use super::facts::{Bound, Claim, Draft, Fact, Kind, Pin, Role};
use super::page::{Column, Page, Rect, Section, Unit, same, squash};

/// How far a finding goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The page does not bear it, or something else contradicts it.
    Error,
    /// Nothing here can tell; a person has to look closely.
    Look,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Look => "look",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub level: Level,
    /// Which check it was: `reference`, `words`, `value`, `unit`, `column`, `section`, `variant`, `pins`, `symbol`, `limits`,
    /// `document`, `build`.
    pub check: &'static str,
    /// The fact in [`Draft::facts`]; `None` for one about the whole draft.
    pub fact: Option<usize>,
    pub message: String,
}

/// A place on a page that a fact was found at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub fact: usize,
    pub page: u32,
    pub at: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub marks: Vec<Mark>,
}

/// A document whose pages can be read.
pub trait Document {
    /// The SHA-256 of the file, in small letters.
    fn hash(&self) -> &str;
    fn count(&self) -> u32;
    /// `None` for a page it does not have.
    fn page(&self, number: u32) -> Option<Page>;
}

/// What a library has under the part's number: the names of the pins by pad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Symbol {
    /// `kicad Regulator_Linear:AP2112K-3.3`.
    pub from: String,
    pub pins: Vec<(String, String)>,
}

/// How far from the line with the words a number may stand, in line heights: a cell is sometimes set lower than its label.
const REACH: f32 = 1.8;

struct Check<'a> {
    draft: &'a Draft,
    pages: BTreeMap<u32, Page>,
    out: Report,
}

/// Compares `draft` with `document`, and its pins with `symbol` where a library has the part.
pub fn check(draft: &Draft, document: &dyn Document, symbol: Option<&Symbol>) -> Report {
    let named = draft.facts.iter().flat_map(|f| &f.references).map(|r| r.page);
    let mut pages = BTreeMap::new();
    for number in named {
        if !pages.contains_key(&number)
            && let Some(page) = document.page(number)
        {
            pages.insert(number, page);
        }
    }
    let mut check = Check {
        draft,
        pages,
        out: Report::default(),
    };
    if draft.hash != document.hash() {
        let message = format!(
            "`provenance` names another file (SHA-256 {}) than the one that was read ({})",
            if draft.hash.is_empty() {
                "missing"
            } else {
                &draft.hash
            },
            document.hash()
        );
        check.tell(Level::Error, "document", None, message);
    }
    for (index, fact) in draft.facts.iter().enumerate() {
        check.fact(index, fact, document.count());
    }
    check.limits();
    check.unrated(document);
    if let Some(symbol) = symbol {
        check.symbol(symbol);
    }
    check.out
}

/// What the page has for a number.
enum Match {
    Found {
        at: Rect,
        page: u32,
        column: Option<Column>,
        /// Cells above and below it have units that differ by a power of ten.
        is_unsure: bool,
    },
    /// The number is there with other units.
    Unit(String),
    /// The page has it with a minus: the rating of a part whose voltages and currents are negative.
    Amount(Rect, u32),
    /// The number is there, and nothing says in which unit.
    Bare(Rect, u32),
    /// Not at the words; there are other numbers with its unit.
    Missing,
}

/// The line with the words of a reference on its page.
#[derive(Clone, Copy)]
struct Anchor {
    page: u32,
    line: usize,
    at: Rect,
}

impl Check<'_> {
    fn tell(&mut self, level: Level, check: &'static str, fact: Option<usize>, message: String) {
        self.out.findings.push(Finding {
            level,
            check,
            fact,
            message,
        });
    }

    fn fact(&mut self, index: usize, fact: &Fact, count: u32) {
        if fact.references.is_empty() {
            if fact.needs_page {
                let message = format!("{} names no page: `ds page 3: words of the line`", shown(fact));
                self.tell(Level::Error, "reference", Some(index), message);
            }
            return;
        }
        let mut anchors: Vec<Anchor> = Vec::new();
        for reference in &fact.references {
            let number = reference.page;
            let Some(page) = self.pages.get(&number) else {
                let message = format!("{}: there is no page {number}, only {count}", shown(fact));
                self.tell(Level::Error, "reference", Some(index), message);
                continue;
            };
            if page.lines.is_empty() {
                let message = format!("{}: page {number} is a picture without text", shown(fact));
                self.tell(Level::Look, "words", Some(index), message);
                continue;
            }
            if reference.words.is_empty() {
                let message = format!(
                    "{}: `ds page {number}` names no words of the line it was read from",
                    shown(fact)
                );
                self.tell(Level::Error, "reference", Some(index), message);
                continue;
            }
            let found = page.find_any(&reference.words);
            // Beside `— 22` anything can stand.
            if !fact.claims.is_empty() && !reference.words.chars().any(char::is_alphabetic) {
                let message = format!(
                    "{}: `{}` on page {number} has numbers only and does not say what they are",
                    shown(fact),
                    reference.words
                );
                self.tell(Level::Look, "words", Some(index), message);
            }
            if found.is_empty() {
                let message = format!(
                    "{}: no line of page {number} has `{}`",
                    shown(fact),
                    reference.words
                );
                self.tell(Level::Error, "words", Some(index), message);
            }
            anchors.extend(found.into_iter().map(|(line, at)| Anchor {
                page: number,
                line,
                at,
            }));
        }
        if anchors.is_empty() {
            return;
        }
        match fact.kind {
            Kind::Pads => self.pads(index, &anchors),
            Kind::Part => self.number(index, fact, &anchors),
            _ => {}
        }
        if fact.claims.is_empty() {
            self.mark(index, anchors[0].page, anchors[0].at);
            return;
        }
        let anchors = self.best(fact, anchors);
        for claim in &fact.claims {
            self.claim(index, fact, claim, &anchors);
        }
        self.context(index, fact, &anchors);
        self.about(index, fact, &anchors);
    }

    fn mark(&mut self, fact: usize, page: u32, at: Rect) {
        let mark = Mark { fact, page, at };
        if !self.out.marks.contains(&mark) {
            self.out.marks.push(mark);
        }
    }

    /// Words can stand on several lines of a page. Of each page the line with the most of the numbers is meant.
    fn best(&self, fact: &Fact, anchors: Vec<Anchor>) -> Vec<Anchor> {
        let score = |anchor: &Anchor| {
            let found = fact.claims.iter().filter(|claim| {
                matches!(
                    self.look(claim, std::slice::from_ref(anchor), 0.0),
                    Match::Found { .. }
                )
            });
            found.count()
        };
        let mut best: BTreeMap<u32, (usize, Anchor)> = BTreeMap::new();
        let mut out = Vec::new();
        // A drawing has its numbers anywhere.
        if fact.references.len() > 1 {
            // Several references to one page are several lines.
            for reference in &fact.references {
                let page = self.pages.get(&reference.page);
                let lines = page.map(|p| p.find_any(&reference.words)).unwrap_or_default();
                let here = lines.into_iter().map(|(line, at)| Anchor {
                    page: reference.page,
                    line,
                    at,
                });
                let scored = here.map(|a| (score(&a), a));
                out.extend(scored.min_by_key(|(s, _)| std::cmp::Reverse(*s)).map(|(_, a)| a));
            }
            return out;
        }
        for anchor in anchors {
            let points = score(&anchor);
            let known = best.entry(anchor.page).or_insert((points, anchor));
            if points > known.0 {
                *known = (points, anchor);
            }
        }
        best.into_values().map(|(_, a)| a).collect()
    }

    fn look(&self, claim: &Claim, anchors: &[Anchor], reach: f32) -> Match {
        let Some(unit) = Unit::read(&claim.unit) else {
            return Match::Missing;
        };
        let is_length = unit.of == "m";
        let wanted = claim.value * unit.scale;
        let mut near_miss = Match::Missing;
        for anchor in anchors {
            let Some(page) = self.pages.get(&anchor.page) else {
                continue;
            };
            // A drawing has its numbers beside the lines they measure, not beside words.
            let numbers = page.near(anchor.line, if is_length { f32::INFINITY } else { reach });
            let mut found: Vec<(f32, Rect, Option<Column>, bool)> = Vec::new();
            for (far, number) in numbers {
                let plain = same(number.value.abs(), claim.value.abs())
                    && (claim.value >= 0.0 || number.value < 0.0 || number.is_either || is_length);
                let units = page.units(&number);

                // `±20` stands in one column and states both ends.
                let column = page.column(number.at).filter(|_| !number.is_either);
                let fits = |u: &&Unit| {
                    let value = number.value * u.scale;
                    // `±0.3` and `-0.3 to +0.3` say the same, but a minus that is missing here is a mistake.
                    let is_same = same(value, wanted) || (number.is_either && same(-value, wanted));
                    // `98.5 %` and `101.5 %` are a tolerance of 1.5 %.
                    let is_rest = claim.bound == Bound::Tolerance
                        && u.of == "%"
                        && [100.0 - wanted, 100.0 + wanted].iter().any(|v| same(value, *v));
                    u.of == unit.of && (is_same || is_rest)
                };
                if units.iter().any(|u| fits(&u)) {
                    let is_unsure = units.iter().any(|u| u.of == unit.of && !fits(&u));
                    found.push((far, number.at, column, is_unsure));
                } else if units.is_empty() && page.head_unit(number.at).is_some_and(|u| fits(&&u)) {
                    found.push((far, number.at, column, false));
                } else if plain && units.is_empty() {
                    // Drawings are in millimetres unless they say otherwise.
                    if is_length && same(unit.scale, 1e-3) {
                        found.push((far, number.at, None, false));
                    } else if matches!(near_miss, Match::Missing) {
                        near_miss = Match::Bare(number.at, anchor.page);
                    }
                } else if claim.bound == Bound::Max
                    && number.value < 0.0
                    && claim.value > 0.0
                    && units
                        .iter()
                        .any(|u| u.of == unit.of && same(-number.value * u.scale, wanted))
                {
                    near_miss = Match::Amount(number.at, anchor.page);
                } else if plain && units.iter().all(|u| u.of == unit.of) && !is_length {
                    let factor = units.first().map_or(1.0, |u| u.scale / unit.scale);
                    near_miss = Match::Unit(format!(
                        "the page has {} in a unit {factor} times as large",
                        number.value
                    ));
                }
            }
            // The one whose column fits, then the nearest.
            found.sort_by(|a, b| {
                let bad = |c: Option<Column>| wrong_column(claim, c).is_some();
                bad(a.2).cmp(&bad(b.2)).then(a.0.total_cmp(&b.0))
            });
            if let Some((_, at, column, is_unsure)) = found.first() {
                return Match::Found {
                    at: *at,
                    page: anchor.page,
                    column: *column,
                    is_unsure: *is_unsure,
                };
            }
        }
        near_miss
    }

    fn claim(&mut self, index: usize, fact: &Fact, claim: &Claim, anchors: &[Anchor]) {
        // No current flows backwards: `0A` as the lower end is no reading.
        if claim.value == 0.0 && claim.bound == Bound::Min {
            return;
        }
        let name = shown(fact);
        let text = &claim.text;
        let words: Vec<String> = fact
            .references
            .iter()
            .map(|r| format!("`{}` on page {}", r.words, r.page))
            .collect();
        let words = words.join(" and ");
        let mut is_near = false;
        let mut found = self.look(claim, anchors, 0.0);
        if !matches!(found, Match::Found { .. }) {
            let near = self.look(claim, anchors, REACH);
            if matches!(near, Match::Found { .. }) {
                is_near = true;
                found = near;
            }
        }
        match found {
            Match::Found {
                at,
                page,
                column,
                is_unsure,
            } => {
                self.mark(index, page, at);
                // Which column a value of the line above or below is in says as much.
                let is_reversed = fact.kind == Kind::Provide && claim.field == "current";
                let has_tolerance = fact.claims.iter().any(|c| c.bound == Bound::Tolerance);
                let is_centre = claim.bound == Bound::Exact && has_tolerance;
                if let Some(what) = wrong_column(claim, column)
                    && !(is_reversed && column == Some(Column::Min))
                    && !is_centre
                    && Unit::read(&claim.unit).is_none_or(|u| u.of != "m")
                {
                    let message = format!("{name}: `{text}` {what} on page {page}");
                    self.tell(Level::Error, "column", Some(index), message);
                } else if is_near {
                    let message = format!(
                        "{name}: `{text}` stands in the line above or below {words}: look whether it belongs to it"
                    );
                    self.tell(Level::Look, "value", Some(index), message);
                } else if is_unsure {
                    let message = format!(
                        "{name}: beside `{text}` on page {page} the units above and below differ: look which one is meant"
                    );
                    self.tell(Level::Look, "unit", Some(index), message);
                }
            }
            Match::Unit(why) => {
                let message = format!("{name}: `{text}` has the wrong unit at {words}: {why}");
                self.tell(Level::Error, "unit", Some(index), message);
            }
            Match::Amount(at, page) => {
                self.mark(index, page, at);
                let message =
                    format!("{name}: {words} has `{text}` with a minus: look whether the amount is meant");
                self.tell(Level::Look, "sign", Some(index), message);
            }
            Match::Bare(at, page) => {
                self.mark(index, page, at);
                let message = format!("{name}: {words} has the number of `{text}` without a unit");
                self.tell(Level::Look, "unit", Some(index), message);
            }
            Match::Missing => {
                let message = format!("{name}: `{text}` does not stand at {words}");
                self.tell(Level::Error, "value", Some(index), message);
            }
        }
    }

    /// Whether the table is the one for this kind of limit, and for this part.
    fn context(&mut self, index: usize, fact: &Fact, anchors: &[Anchor]) {
        let is_limit = matches!(fact.kind, Kind::Require { .. } | Kind::Provide | Kind::Out);
        let is_absolute = fact.kind == Kind::Require { is_absolute: true };
        for anchor in anchors {
            let Some(page) = self.pages.get(&anchor.page) else {
                continue;
            };
            let number = anchor.page;
            let message = match page.section(anchor.line) {
                Some(Section::AbsoluteMaximum) if is_limit && !is_absolute => Some((
                    // The rated power of a diode stands nowhere else.
                    if fact.kind == Kind::Out {
                        Level::Look
                    } else {
                        Level::Error
                    },
                    format!(
                        "{}: it is read from the absolute maximum ratings on page {number}, which nobody may work at",
                        shown(fact)
                    ),
                )),
                Some(Section::Operating) if is_absolute => Some((
                    Level::Error,
                    format!(
                        "{}: page {number} has it as an operating limit, not as an absolute maximum rating",
                        shown(fact)
                    ),
                )),
                None if is_absolute => Some((
                    Level::Look,
                    format!(
                        "{}: no heading on page {number} says that these are absolute maximum ratings",
                        shown(fact)
                    ),
                )),
                _ => None,
            };
            let other = is_limit
                .then(|| other_variant(page, anchor.line, self.draft))
                .flatten();
            if let Some((level, message)) = message {
                self.tell(level, "section", Some(index), message);
            }
            if let Some(other) = other {
                let message = format!(
                    "{}: the words above it on page {number} name `{other}`, not {}",
                    shown(fact),
                    self.draft.id
                );
                self.tell(Level::Error, "variant", Some(index), message);
            }
        }
    }

    /// Whether the lines are about the pin that a limit is stated for.
    fn about(&mut self, index: usize, fact: &Fact, anchors: &[Anchor]) {
        if !matches!(fact.kind, Kind::Require { .. } | Kind::Provide) {
            return;
        }
        let pins = &self.draft.pins;
        let Some(own) = pins.iter().find(|p| p.path == fact.subject) else {
            return;
        };
        let role = self.draft.role(own);
        if role == Role::Return && fact.claims.iter().any(|c| c.field == "voltage") {
            let message = format!("{}: every voltage is measured against this pin", shown(fact));
            self.tell(Level::Error, "pins", Some(index), message);
            return;
        }
        let mut other = None;
        for anchor in anchors {
            let Some(line) = self
                .pages
                .get(&anchor.page)
                .and_then(|p| p.lines.get(anchor.line))
            else {
                continue;
            };
            let names = line.names();
            let has = |pin: &Pin| names.iter().any(|w| means(&w.text, &pin.name));
            let says = |word: &str| names.iter().any(|w| squash(&w.text).starts_with(word));
            let is_of_role = match role {
                Role::Supply => ["supply", "input", "vcc", "vdd", "vin"].iter().any(|w| says(w)),
                Role::Output => says("output"),
                _ => false,
            };
            if has(own) || is_of_role {
                return;
            }
            let named = pins.iter().find(|p| p.path != own.path && has(p));
            other = other.or(named.map(|pin| (pin.name.clone(), anchor.page)));
        }
        let (level, message) = match other {
            Some((name, page)) => (
                Level::Error,
                format!(
                    "{}: the line it is read from on page {page} is about `{name}`",
                    shown(fact)
                ),
            ),
            None => (
                Level::Look,
                format!(
                    "{}: the line it is read from names no pin: look whether it is this one",
                    shown(fact)
                ),
            ),
        };
        self.tell(level, "pins", Some(index), message);
    }

    /// A limit that was left out is no fact, so nobody would be asked about it: the pins without an absolute maximum
    /// rating that have another limit or that the document rates.
    fn unrated(&mut self, document: &dyn Document) {
        let draft = self.draft;
        let of = |pin: &Pin, rated: bool| {
            let is_it = |f: &&Fact| {
                f.kind == Kind::Require { is_absolute: rated }
                    && f.subject == pin.path
                    && f.claims.iter().any(|c| c.field == "voltage")
            };
            draft.facts.iter().position(|f| is_it(&f))
        };
        let open = draft
            .pins
            .iter()
            .filter(|p| draft.role(p) != Role::Return && of(p, true).is_none());
        let open: Vec<&Pin> = open.collect();
        if open.is_empty() {
            return;
        }
        let mut rated: BTreeMap<&str, (u32, String)> = BTreeMap::new();
        for number in 1..=document.count() {
            let Some(page) = document.page(number) else {
                continue;
            };
            for (at, line) in page.lines.iter().enumerate() {
                let is_volts = |n: &super::page::Number| page.units(n).iter().any(|u| u.of == "V");
                if page.section(at) != Some(Section::AbsoluteMaximum) || !line.numbers().iter().any(is_volts)
                {
                    continue;
                }
                let names = line.names();
                for pin in &open {
                    if names.iter().any(|w| means(&w.text, &pin.name)) {
                        rated
                            .entry(pin.path.as_str())
                            .or_insert_with(|| (number, line.text()));
                    }
                }
            }
        }
        for pin in open {
            let other = of(pin, false);
            let message = match rated.get(pin.path.as_str()) {
                Some((page, line)) => format!(
                    "the draft has no `abs_max` voltage for `{}`, and page {page} has `{line}`",
                    pin.path
                ),
                None if other.is_some() || draft.role(pin) == Role::Supply => {
                    format!(
                        "the draft has no `abs_max` voltage for `{}`: look for one",
                        pin.path
                    )
                }
                None => continue,
            };
            self.tell(Level::Look, "limits", other, message);
        }
    }
    /// Whether the page has the part's number.
    fn number(&mut self, index: usize, fact: &Fact, anchors: &[Anchor]) {
        let mpn = squash(&self.draft.mpn);
        let has = |a: &&Anchor| self.pages.get(&a.page).is_some_and(|p| p.has(&mpn));
        if mpn.is_empty() || !anchors.iter().any(|a| has(&a)) {
            let message = format!(
                "{}: the page does not have the number `{}`",
                shown(fact),
                self.draft.mpn
            );
            self.tell(Level::Error, "value", Some(index), message);
        }
    }

    fn pads(&mut self, index: usize, anchors: &[Anchor]) {
        let mut pages: Vec<u32> = anchors.iter().map(|a| a.page).collect();
        pages.dedup();
        let draft = self.draft;
        let mut told = Vec::new();
        let mut marks = Vec::new();
        let verdicts: Vec<BTreeMap<&str, Seat>> = pages
            .iter()
            .filter_map(|number| Some(seats(draft, self.pages.get(number)?)))
            .collect();
        for pin in &draft.pins {
            let seen: Vec<(u32, &Seat)> = pages
                .iter()
                .zip(&verdicts)
                .filter_map(|(page, seats)| Some((*page, seats.get(pin.path.as_str())?)))
                .collect();
            let shown = format!("pin `{}` ({}) on pad {}", pin.path, pin.name, pin.pads.join(", "));
            if let Some((page, at)) = seen.iter().find_map(|(page, seat)| match seat {
                Seat::Right(at) => Some((*page, *at)),
                _ => None,
            }) {
                marks.push((page, at));
            } else if let Some((page, has)) = seen.iter().find_map(|(page, seat)| match seat {
                Seat::Other(has) => Some((*page, has)),
                _ => None,
            }) {
                let has = has.join(", ");
                told.push((Level::Error, format!("{shown}: page {page} has it on {has}")));
            } else if seen.iter().any(|(_, seat)| matches!(seat, Seat::Alone)) {
                told.push((
                    Level::Look,
                    format!("{shown}: the page has the name, but no pad number beside it"),
                ));
            } else {
                // Of a diode there is often a drawing only.
                let is_drawing = verdicts
                    .iter()
                    .flat_map(BTreeMap::values)
                    .all(|seat| matches!(seat, Seat::Alone));
                let level = if is_drawing { Level::Look } else { Level::Error };
                let message = format!("{shown}: no page it is read from has the name `{}`", pin.name);
                told.push((level, message));
            }
        }
        for (page, at) in marks {
            self.mark(index, page, at);
        }
        for (level, message) in told {
            self.tell(level, "pins", Some(index), message);
        }
    }

    /// What the limits of one pin say of each other.
    fn limits(&mut self) {
        /// The fact, and its lower and upper end.
        type Ends = (usize, f64, f64);
        // Of each pin and field the operating limit and the absolute maximum rating.
        let mut of: BTreeMap<(&str, &str), [Option<Ends>; 2]> = BTreeMap::new();
        for (index, fact) in self.draft.facts.iter().enumerate() {
            let Kind::Require { is_absolute } = fact.kind else {
                continue;
            };
            for claim in &fact.claims {
                let Some(unit) = Unit::read(&claim.unit) else {
                    continue;
                };
                let value = claim.value * unit.scale;
                let entry = of.entry((&fact.subject, &claim.field)).or_default();
                let slot =
                    entry[usize::from(is_absolute)].get_or_insert((index, f64::NEG_INFINITY, f64::INFINITY));
                match claim.bound {
                    Bound::Min => slot.1 = value,
                    Bound::Max => slot.2 = value,
                    _ => {}
                }
            }
        }
        let mut told = Vec::new();
        for ((pin, field), limits) in of {
            let [Some(works), Some(bears)] = limits else {
                continue;
            };
            if (works.2.is_finite() && works.2 > bears.2) || (works.1.is_finite() && works.1 < bears.1) {
                let message = format!(
                    "`{pin}` may work at a {field} beyond its absolute maximum rating: one of the two is wrong"
                );
                told.push((works.0, message.clone()));
                told.push((bears.0, message));
            }
        }
        for (index, message) in told {
            self.tell(Level::Error, "limits", Some(index), message);
        }
        // A fact may state a typical voltage beside the largest current.
        let ends = |fact: &Fact, field: &str, bound: Bound| {
            let mut claims = fact
                .claims
                .iter()
                .filter(|c| c.field == field && c.bound == bound);
            let claim = claims.next()?;
            Some(claim.value * Unit::read(&claim.unit)?.scale)
        };
        for (index, fact) in self.draft.facts.iter().enumerate() {
            let is_out = |field: &str| {
                let of = |bound| ends(fact, field, bound);
                let (min, max) = (of(Bound::Min), of(Bound::Max));
                let is_out =
                    |typical: f64| min.is_some_and(|m| typical < m) || max.is_some_and(|m| typical > m);
                of(Bound::Typical).is_some_and(is_out)
            };
            if fact.claims.iter().any(|c| is_out(&c.field)) {
                let message = format!("{}: the typical value is not between the limits", shown(fact));
                self.out.findings.push(Finding {
                    level: Level::Error,
                    check: "limits",
                    fact: Some(index),
                    message,
                });
            }
        }
    }

    fn symbol(&mut self, symbol: &Symbol) {
        let index = self.draft.facts.iter().position(|f| f.kind == Kind::Pads);
        let on = |pad: &str| {
            let mut pins = symbol.pins.iter().filter(|(p, _)| p == pad);
            pins.next().map(|(_, name)| name.as_str())
        };
        let names: Vec<String> = symbol.pins.iter().map(|(_, name)| bare(name)).collect();
        let mut told = Vec::new();
        for pin in &self.draft.pins {
            for pad in &pin.pads {
                let shown = format!("pin `{}` ({}) on pad {pad}", pin.path, pin.name);
                match on(pad) {
                    None => told.push((Level::Error, format!("{shown}: {} has no such pad", symbol.from))),
                    // `in` is a word of Zap, so an adopted symbol has `in_`.
                    Some(name) if means(name.trim_end_matches('_'), &pin.name) => {}
                    // The name is there on another pad: one of the two is wrong for certain.
                    Some(name) if names.contains(&bare(&pin.name)) => {
                        told.push((
                            Level::Error,
                            format!("{shown}: {} has `{name}` there", symbol.from),
                        ));
                    }
                    Some(name) => told.push((
                        Level::Look,
                        format!(
                            "{shown}: {} calls it `{name}`; look whether that is the same",
                            symbol.from
                        ),
                    )),
                }
            }
        }
        for (level, message) in told {
            self.tell(level, "symbol", index, message);
        }
    }
}

/// `require(vin)`, `out i_q`, `pads`.
fn shown(fact: &Fact) -> String {
    match fact.kind {
        Kind::Require { is_absolute: true } => format!("`require({}, .., abs_max)`", fact.subject),
        Kind::Require { is_absolute: false } => format!("`require({}, ..)`", fact.subject),
        Kind::Provide => format!("`provide({}, ..)`", fact.subject),
        Kind::Out => format!("`out {}`", fact.subject),
        Kind::Port => format!("`port {}`", fact.subject),
        _ => format!("`{}`", fact.subject),
    }
}

/// Why a number of this column is not what the claim says.
fn wrong_column(claim: &Claim, column: Option<Column>) -> Option<&'static str> {
    match (claim.bound, column?) {
        (Bound::Max, Column::Typical) => {
            Some("is stated as a maximum and stands in the column of typical values")
        }
        (Bound::Min, Column::Typical) => {
            Some("is stated as a minimum and stands in the column of typical values")
        }
        (Bound::Exact, Column::Typical) => Some(
            "is stated without a word and stands in the column of typical values: write `Range { nominal: .. }`,",
        ),
        (Bound::Max, Column::Min) => {
            Some("is stated as a maximum and stands in the column of minimum values")
        }
        (Bound::Min, Column::Max) => {
            Some("is stated as a minimum and stands in the column of maximum values")
        }
        (Bound::Typical, Column::Min | Column::Max) => {
            Some("is stated as typical and stands in the column of a limit")
        }
        _ => None,
    }
}

/// A relative of the part that the nearest line above names in its place: `AP2112-1.8` over the table that a draft of the
/// `AP2112-3.3` was read from.
fn other_variant(page: &Page, line: usize, draft: &Draft) -> Option<String> {
    let own = [squash(&draft.id), squash(&draft.mpn)];
    let is_family = |word: &str| {
        let shared = own.iter().map(|own| {
            let same = own.chars().zip(word.chars()).take_while(|(a, b)| a == b);
            same.count()
        });
        let shared = shared.max().unwrap_or(0);
        let digits = word.chars().take(shared).filter(char::is_ascii_digit).count();
        // `ESDA5V3L` and `ESDA6V1L`.
        let form = |text: &str| -> String {
            let one = |c: char| if c.is_ascii_digit() { '0' } else { c };
            text.chars().map(one).collect()
        };
        let is_alike = shared >= 4 && word.len() >= 7 && own.iter().any(|own| form(own) == form(word));
        (shared >= 5 && digits >= 2) || is_alike
    };
    let clean = |text: &str| {
        squash(text)
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_owned()
    };
    // The part itself, its number without what follows, or a name that stands for all of them.
    let is_own = |word: &str| {
        let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let word = letters(word.trim_end_matches('x'));
        own.iter().any(|own| letters(own).starts_with(&word))
    };
    // The line itself, then the heading of its table. The other lines of a table are about whom they name.
    let own_line = page.lines.get(line).into_iter();
    let heading = page.lines.iter().take(line).rev().find(|l| l.is_heading());
    for line in own_line.chain(heading) {
        let words = line.words.iter().map(|w| clean(&w.text));
        let named: Vec<String> = words
            .flat_map(|w| w.split([',', '/']).map(str::to_owned).collect::<Vec<_>>())
            .filter(|w| is_family(w))
            .collect();
        if named.is_empty() {
            continue;
        }
        return match named.iter().any(|w| is_own(w)) {
            true => None,
            false => named.into_iter().next().map(|w| w.to_uppercase()),
        };
    }
    None
}

/// Where a page has a pin.
enum Seat {
    /// The number of its pad beside its name.
    Right(Rect),
    /// Other numbers beside its name.
    Other(Vec<String>),
    /// The name without a number.
    Alone,
}

/// The names of pins without what datasheets and symbols write differently: overbars, `#`, `/`, underscores.
fn bare(name: &str) -> String {
    let name = squash(name);
    let name = name.trim_start_matches('~');
    let kept = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '+' || *c == '-');
    kept.collect()
}

/// Whether two names are of one pin: equal, or one of several names (`GPIO26/ADC0`).
fn alike(a: &str, b: &str) -> bool {
    let parts = |text: &str| {
        let parts = text
            .split(['/', '(', ')', ','])
            .map(bare)
            .filter(|p| !p.is_empty());
        parts.collect::<Vec<_>>()
    };
    bare(a) == bare(b) || parts(a).iter().any(|p| parts(b).contains(p))
}

/// Whether the word of a line about limits means the pin: its name, the voltage at it (`VEN`), or the first of two
/// (`Drain−Source`).
fn means(word: &str, name: &str) -> bool {
    let (is, wanted) = (bare(word), bare(name));
    let first = is.split('-').next().unwrap_or_default();
    alike(word, name)
        || (wanted.len() >= 2 && is.strip_prefix('v') == Some(&wanted))
        || (wanted.starts_with('v') && is.len() >= 2 && wanted.strip_prefix('v') == Some(&is))
        || (wanted.len() >= 4 && first == wanted)
}

/// Where `page` has each pin of `draft`. A table often has a column of numbers for each package: the one that most pins agree on
/// is that of the draft. A picture, whose lines have the pins of both sides, has the number beside the name.
fn seats<'p>(draft: &'p Draft, page: &Page) -> BTreeMap<&'p str, Seat> {
    let pins = &draft.pins;
    let pads: Vec<&String> = pins.iter().flat_map(|p| &p.pads).collect();
    let mut found: Vec<(&Pin, Vec<Place>)> = Vec::new();
    for pin in pins {
        let mut places = Vec::new();
        for (index, line) in page.lines.iter().enumerate() {
            let is_other = |w: &super::page::Word| {
                let mut others = pins.iter().filter(|p| p.path != pin.path);
                others.any(|p| alike(&w.text, &p.name))
            };
            let is_picture = line.words.iter().any(is_other);
            for word in &line.words {
                // `1-Anode, 2-No Connection`.
                if let Some((number, name)) = word.text.split_once('-')
                    && pads.iter().any(|p| p.as_str() == number.trim_start_matches('('))
                    && alike(name.trim_end_matches([',', ')', ';']), &pin.name)
                {
                    let text = number.trim_start_matches('(').to_owned();
                    let numbers = vec![(text, word.at)];
                    places.push(Place {
                        at: word.at,
                        is_picture: true,
                        numbers,
                    });
                    continue;
                }
                if !alike(&word.text, &pin.name) {
                    continue;
                }
                let is_near = |i: usize, l: &super::page::Line| {
                    i == index || (pin.pads.len() > 1 && (l.y - line.y).abs() <= 1.3 * line.size)
                };
                let near = page.lines.iter().enumerate().filter(|(i, l)| is_near(*i, l));
                let mut numbers = Vec::new();
                for other in near
                    .flat_map(|(_, l)| &l.words)
                    .filter(|w| !alike(&w.text, &pin.name))
                {
                    for part in other.text.split([',', ';']) {
                        let part = part.trim_matches(|c: char| "()[]{}".contains(c));
                        let is_count =
                            (1..4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
                        if is_count || pads.iter().any(|p| *p == part) {
                            numbers.push((part.to_owned(), other.at));
                        }
                    }
                }
                places.push(Place {
                    at: word.at,
                    is_picture,
                    numbers,
                });
            }
        }
        found.push((pin, places));
    }

    let in_column = |at: Rect, x: f32| (at.middle() - x).abs() < 14.0;
    let of_tables = |places: &[Place]| -> Vec<(String, Rect)> {
        let tables = places.iter().filter(|p| !p.is_picture);
        tables.flat_map(|p| p.numbers.clone()).collect()
    };
    // A column that has the package above it is the one, whatever is in it.
    let package = draft.package();
    let is_headed = |at: Rect| {
        let words = page.lines.iter().flat_map(|l| &l.words);
        let mut over =
            words.filter(|w| w.at.y1 < at.y0 && at.y0 - w.at.y1 < 120.0 && in_column(w.at, at.middle()));
        !package.is_empty()
            && over.any(|w| {
                let text: String = squash(&w.text).chars().filter(|c| c.is_alphanumeric()).collect();
                text.starts_with(&package)
            })
    };
    let columns = found.iter().flat_map(|(_, places)| of_tables(places));
    let votes = columns.map(|(_, at)| {
        let x = at.middle();
        let agree = found.iter().filter(|(pin, places)| {
            let numbers = of_tables(places);
            numbers
                .iter()
                .any(|(n, at)| in_column(*at, x) && pin.pads.contains(n))
        });
        // The words of a caption stand over any number.
        let filled = found.iter().filter(|(_, places)| {
            let numbers = of_tables(places);
            numbers.iter().any(|(_, at)| in_column(*at, x))
        });
        (is_headed(at) && 2 * filled.count() > pins.len(), agree.count(), x)
    });
    let column = votes
        .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)))
        .filter(|(is_headed, count, _)| *is_headed || (*count >= 2 && 2 * count > pins.len()));

    let mut out = BTreeMap::new();
    for (pin, places) in &found {
        let mut right: Option<(Rect, usize)> = None;
        let mut others: Vec<String> = Vec::new();
        for place in places {
            let here: Vec<&String> = match column {
                Some((_, _, x)) if !place.is_picture => {
                    let mine = place.numbers.iter().filter(|(_, at)| in_column(*at, x));
                    mine.map(|(n, _)| n).collect()
                }
                _ => {
                    let far = |at: Rect| (place.at.x0 - at.x1).max(at.x0 - place.at.x1).max(0.0);
                    let near = place.numbers.iter().filter(|(_, at)| far(*at) < 90.0);
                    let nearest = near.min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
                    nearest.map(|(n, _)| n).into_iter().collect()
                }
            };
            let fitting = pin.pads.iter().filter(|p| here.contains(p)).count();
            if fitting > right.map_or(0, |(_, most)| most) {
                right = Some((place.at, fitting));
            }
            let wrong = here.into_iter().filter(|n| !pin.pads.contains(n));
            others.extend(wrong.cloned());
        }
        others.sort();
        others.dedup();
        let seat = match right {
            _ if places.is_empty() => continue,
            Some((at, _)) => Seat::Right(at),
            None if others.is_empty() => Seat::Alone,
            None => Seat::Other(others),
        };
        out.insert(pin.path.as_str(), seat);
    }
    out
}

/// A place on a page that has the name of a pin.
struct Place {
    at: Rect,
    /// The line has other pins too.
    is_picture: bool,
    /// The numbers on its line.
    numbers: Vec<(String, Rect)>,
}
