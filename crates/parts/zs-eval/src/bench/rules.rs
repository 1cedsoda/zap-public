//! The rules a label file is checked by, held against an answer. They know the target and the page, not the
//! right answer.

use super::answer::{Answer, DimensionRow, Field, Place};
use super::run::{Checker, Job};
use crate::truth::format::{
    Amount, Dimension, Fact, LabelFile, Labels, LandPattern, Order, Package, Pin, Provenance, Rating, Source,
};
use crate::truth::{check, norm, vocab};
use std::collections::BTreeSet;

pub struct Rules;

/// More would only lengthen the second round.
const MOST: usize = 30;

impl Checker for Rules {
    fn check(&self, job: &Job, a: &Answer) -> Vec<String> {
        let mut out = Vec::new();
        let file = labels(job, a, &mut out);
        newer(job, a, &mut out);
        let r = check(&file, &job.text, None);
        out.extend(r.errors.into_iter().filter(|e| {
            // What was abstained from is not an error.
            !(e.starts_with("pins: ") && a.pins.rows().is_none())
        }));
        if let Some(rows) = a.ratings.rows() {
            let have: BTreeSet<_> = rows.iter().map(|r| (r.quantity.as_str(), r.basis)).collect();
            for (q, bases) in &job.asked {
                for b in bases.iter().filter(|b| !have.contains(&(q.as_str(), **b))) {
                    out.push(format!("ratings: {q} ({b:?}) is asked and missing"));
                }
            }
        }
        out.truncate(MOST);
        for e in &mut out {
            // The box is ours: the method only named a page.
            if let Some((what, _)) = e.split_once(" is not in the box") {
                *e = format!("{what} is not in the text of that page; it may be part of a picture");
            }
            *e = e.chars().take(200).collect();
        }
        out
    }
}

/// What can be told of the newer sections without the page: units, names, and that the pieces of a code make the number.
fn newer(job: &Job, a: &Answer, out: &mut Vec<String>) {
    if let Some(rows) = a.codes.rows().filter(|r| !r.is_empty()) {
        let made: String = rows
            .iter()
            .flat_map(|r| [r.before.as_str(), r.code.as_str()])
            .collect();
        if norm::fold(&made) != norm::fold(&job.target.part) {
            out.push(format!(
                "codes: the positions make {made:?}, not the number of the target part"
            ));
        }
    }
    let known: BTreeSet<&str> = a
        .pins
        .rows()
        .into_iter()
        .flatten()
        .map(|p| p.number.as_str())
        .collect();
    for r in a.contacts.rows().into_iter().flatten() {
        for n in r.joined.iter().flatten().flatten() {
            if !known.is_empty() && !known.contains(n.as_str()) {
                out.push(format!("contacts/{}: {n} is no terminal of `pins`", r.position));
            }
        }
    }
    for m in a.mechanical.rows().into_iter().flatten() {
        let unit = match &m.value {
            Some(Amount::Number(s)) => vocab::unit(&s.unit).map(|u| u.1),
            _ => continue,
        };
        match (vocab::mechanical(&m.quantity), unit) {
            (None, _) => out.push(format!("mechanical/{}: is no quantity asked for", m.quantity)),
            (Some(k), Some(u)) if k.takes(u) => {}
            _ => out.push(format!("mechanical/{}: the unit does not fit", m.quantity)),
        }
    }
    let cells: BTreeSet<usize> = a.table.rows().into_iter().flatten().map(|c| c.cell).collect();
    let missing = (1..=job.cells.len()).filter(|i| !cells.contains(i)).count();
    if missing > 0 && a.table.rows().is_some() {
        out.push(format!("table: {missing} of the cells asked for are missing"));
    }
}
fn labels(job: &Job, a: &Answer, out: &mut Vec<String>) -> LabelFile {
    let mut fact = Facts { job, out };
    let pins: Vec<Pin> = a
        .pins
        .rows()
        .into_iter()
        .flatten()
        .map(|p| Pin {
            number: p.number.clone(),
            name: fact.of(
                &format!("pins/{}", p.number),
                p.name.clone(),
                p.name.as_deref(),
                &p.at,
            ),
            r#type: None,
            function: None,
            group: None,
            r#use: None,
            alternates: None,
        })
        .collect();
    let mut dims = |section: &str, f: &Field<Vec<DimensionRow>>| -> Vec<Dimension> {
        f.rows()
            .into_iter()
            .flatten()
            .map(|d| Dimension {
                symbol: d.symbol.clone(),
                meaning: d.meaning,
                value: fact.of(
                    &format!("{section}/{:?}", d.meaning),
                    Some(d.span.clone()),
                    None,
                    &d.at,
                ),
            })
            .collect()
    };
    let dimensions = dims("package", &a.dimensions);
    let land = dims("land_pattern", &a.land_pattern);
    let ratings = a
        .ratings
        .rows()
        .into_iter()
        .flatten()
        .map(|r| Rating {
            quantity: r.quantity.clone(),
            basis: r.basis,
            on: None,
            conditions: r.conditions.clone(),
            value: fact.of(&format!("ratings/{}", r.quantity), r.limits.clone(), None, &r.at),
        })
        .collect();
    let ordering = a
        .ordering
        .rows()
        .into_iter()
        .flatten()
        .map(|o| Order {
            number: fact.of(
                &format!("ordering/{}", o.number),
                Some(o.number.clone()),
                Some(&o.number),
                &o.at,
            ),
            package_as_printed: Fact::NotStated { not_stated: true },
            terminals: None,
            packing: None,
        })
        .collect();
    let family = a
        .package
        .rows()
        .and_then(|r| r.first())
        .and_then(|p| p.family.clone())
        .unwrap_or_else(|| job.target.package_as_printed.clone());
    // The lists of an answer follow from its rows here: a page missing from a list is no misreading.
    let mut labels = Labels {
        pin_pages: Vec::new(),
        drawing_pages: Vec::new(),
        rating_pages: Vec::new(),
        ordering_pages: Vec::new(),
        table_pages: None,
        mechanical_pages: None,
        pins,
        pins_complete: job.sample.is_none(),
        pins_sampled: job.sample.clone(),
        pins_not_stated: None,
        package: Package {
            family_as_printed: Fact::Read {
                value: family,
                page: 0,
                bbox: [0.0; 4],
                text: String::new(),
            },
            standard: None,
            dimensions,
        },
        land_pattern: LandPattern::Dimensions(land),
        ratings,
        ordering,
        table: None,
        codes: None,
        contacts: None,
        nodes: None,
        mechanical: None,
    };
    let every: Vec<u32> = (1..=job.text.pages.len() as u32).collect();
    labels.pin_pages.clone_from(&every);
    labels.drawing_pages.clone_from(&every);
    labels.rating_pages.clone_from(&every);
    labels.ordering_pages = every;
    // The outline's title only helps the geometry; its own place is not checked.
    if let Fact::Read {
        value,
        page,
        bbox,
        text,
    } = &mut labels.package.family_as_printed
        && let Some((p, b, t)) = anywhere(job)
    {
        (*page, *bbox, *text) = (p, b, t);
        value.make_ascii_uppercase();
    }
    LabelFile {
        version: 1,
        case: job.case.clone(),
        document: Source {
            sha256: job.sha256.clone(),
            url: None,
            pages: job.text.pages.len() as u32,
            language: None,
            revision: None,
        },
        manufacturer: String::new(),
        category: None,
        class: None,
        target: job.target.clone(),
        labels,
        provenance: Provenance::default(),
    }
}

/// A word that certainly stands where it says.
fn anywhere(job: &Job) -> Option<(u32, [f64; 4], String)> {
    job.text.pages.iter().find_map(|p| {
        let w = p.lines.iter().flat_map(|l| &l.words).find(|w| {
            w.bbox[0] >= 0.0
                && w.bbox[1] >= 0.0
                && w.bbox[2] <= p.width
                && w.bbox[3] <= p.height
                && w.text.chars().any(char::is_alphanumeric)
        })?;
        Some((p.number, w.bbox.map(f64::from), w.text.clone()))
    })
}

/// The digits of a quotation, number by number, without signs and units.
fn numbers(text: &str) -> impl Iterator<Item = String> {
    // Word by word: folding takes the space between `.44` and `11.18` away.
    text.split_whitespace()
        .flat_map(|w| {
            norm::plain(w)
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .map(|n| n.trim_matches('.').to_owned())
                .collect::<Vec<_>>()
        })
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .into_iter()
}

struct Facts<'a> {
    job: &'a Job,
    out: &'a mut Vec<String>,
}

impl Facts<'_> {
    /// A value on its page: without a box of its own the whole page is searched for the quotation.
    fn of<T>(&mut self, path: &str, value: Option<T>, quote: Option<&str>, at: &Place) -> Fact<T> {
        let not_stated = Fact::NotStated { not_stated: true };
        let Some(value) = value else {
            return not_stated;
        };
        let page = at
            .page
            .and_then(|n| self.job.text.pages.iter().find(|p| p.number == n));
        let Some(page) = page else {
            self.out
                .push(format!("{path}: page {:?} is not in the document", at.page));
            return not_stated;
        };
        let Some(text) = quote.map(str::to_owned).or_else(|| at.text.clone()) else {
            self.out.push(format!("{path}: nothing is quoted"));
            return not_stated;
        };
        // Not one of the words is in the text layer: a picture, which only an eye can check. The value still
        // counts for the geometry, so it borrows a place that holds.
        let words = || page.lines.iter().flat_map(|l| &l.words);
        let known = |t: &str| words().any(|w| norm::plain(&w.text) == norm::plain(t));
        let picture = !text.split_whitespace().any(|t| t.chars().count() > 1 && known(t));
        // A model joins cells with its own signs (`6 V; -0.1 V`) and adds words of the heading. What it cannot
        // have made up is a number: when each one stands on the page, the joints are no misreading.
        let all: String = words().map(|w| norm::plain(&w.text)).collect();
        let numbers_stand = {
            let mut numbers = numbers(&text).peekable();
            numbers.peek().is_some() && numbers.all(|n| all.contains(&n))
        };
        if at.bbox.is_none()
            && (picture || numbers_stand)
            && let Some(w) = words().find(|w| w.text.chars().any(char::is_alphanumeric))
        {
            return Fact::Read {
                value,
                page: page.number,
                bbox: w.bbox.map(f64::from),
                text: w.text.clone(),
            };
        }
        Fact::Read {
            value,
            page: page.number,
            bbox: at
                .bbox
                .unwrap_or([0.0, 0.0, f64::from(page.width), f64::from(page.height)]),
            text,
        }
    }
}
