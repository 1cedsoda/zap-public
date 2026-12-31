//! The scores of the sections that came with guideline 3. What a sheet says in words is counted and does not decide about a
//! document: two honest readers copy the same number and disagree about how many of the words beside it belong to it.

use super::answer::{Answer, CodeRow, ContactRow, MechanicalRow};
use super::config::Section;
use super::score::{Score, anchor, conditions, hidden, same_text, verdict};
use crate::truth::format::{
    Amount, Codes, Contacts, Fact, Joined, LabelFile, Mechanical, Pin, Span, Stated, Table,
};
use crate::truth::{cells, draw, norm, vocab};
use std::collections::BTreeSet;

/// A cell that a method is asked for and the label of it.
pub struct Cell<'a> {
    pub table: &'a Table,
    pub row: usize,
    pub column: usize,
    pub fact: &'a Fact<Amount>,
}

/// Of every labelled table together the drawn cells, in reading order.
pub fn asked(l: &LabelFile) -> Vec<Cell<'_>> {
    let tables = || l.labels.table.iter().filter_map(Stated::given).flatten();
    let all = tables().flat_map(|t| {
        cells(t).filter_map(move |(name, row, column)| {
            let fact = t.rows[row].cells[column].as_ref()?;
            Some((
                name,
                Cell {
                    table: t,
                    row,
                    column,
                    fact,
                },
            ))
        })
    });
    let all: Vec<(String, Cell<'_>)> = all.collect();
    let drawn = draw(all.iter().map(|x| x.0.clone()), &l.case);
    all.into_iter()
        .filter(|x| drawn.contains(&x.0))
        .map(|x| x.1)
        .collect()
}

fn number(a: &Span, b: &Span) -> bool {
    let base = |s: &Span| {
        let (k, u) =
            vocab::unit(&s.unit).map_or_else(|| (1.0, norm::fold(&s.unit)), |(k, u)| (k, format!("{u:?}")));
        ([s.min, s.nom, s.max].map(|x| x.map(|x| x * k)), u)
    };
    let ((x, u), (y, v)) = (base(a), base(b));
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs());
    let one = |v: &[Option<f64>; 3]| {
        let mut all = v.iter().flatten().copied();
        all.next().filter(|_| all.next().is_none())
    };
    u == v
        && (x.iter().zip(&y).all(|p| match p {
            (Some(a), Some(b)) => near(*a, *b),
            (a, b) => a.is_none() && b.is_none(),
        })
        // One number alone says the same in every column.
        || one(&x).zip(one(&y)).is_some_and(|(a, b)| near(a, b)))
}

pub fn amount(a: &Amount, b: &Amount) -> bool {
    match (a, b) {
        (Amount::Number(a), Amount::Number(b)) => number(a, b),
        (Amount::Words { words: a }, Amount::Words { words: b }) => {
            let t = |s: &str| norm::fold(s).to_lowercase().trim_end_matches('.').to_owned();
            t(a) == t(b)
        }
        (Amount::List { list: a }, Amount::List { list: b }) => {
            a.len() == b.len() && a.iter().all(|x| b.iter().any(|y| amount(x, y)))
        }
        _ => false,
    }
}

fn fits(label: &Fact<Amount>, got: Option<&Amount>) -> bool {
    match got {
        None => label.values().is_empty(),
        Some(g) => label.values().iter().any(|v| amount(v, g)),
    }
}

/// Said in words, or explained nowhere.
fn words(f: &Fact<Amount>) -> bool {
    matches!(f.values().first(), None | Some(Amount::Words { .. }))
}

/// `false` when there is nothing to ask: no table, or none labelled.
pub fn table(l: &LabelFile, a: &Answer, s: &mut Score) -> bool {
    let asked = asked(l);
    if asked.is_empty() {
        return false;
    }
    let empty = Vec::new();
    let rows = a.table.rows().unwrap_or(&empty);
    let (mut wrong, mut hides) = (0, false);
    for (i, c) in asked.iter().enumerate() {
        if hidden(c.fact) {
            hides = true;
            continue;
        }
        let got = rows.iter().find(|r| r.cell == i + 1);
        let right = got.is_some_and(|r| fits(c.fact, r.value.as_ref()));
        let said = words(c.fact) && !c.fact.values().is_empty();
        let metric = if said { "table.words" } else { "table" };
        s.count(metric, usize::from(right), usize::from(got.is_some()), 1);
        if let Some(r) = got {
            anchor(c.fact, &r.at, right, s);
        }
        if !right {
            wrong += usize::from(!said);
            if a.table.rows().is_some() {
                s.misses.push(format!(
                    "table/{}/{}/{}: {:?} instead of {:?}",
                    c.table.id,
                    c.table.rows[c.row].key,
                    c.table.columns[c.column].heading,
                    got.map(|r| &r.value),
                    c.fact.values()
                ));
            }
        }
    }
    let v = verdict(&a.table, wrong == 0, hides);
    s.sections.insert(Section::Table, v);
    true
}

pub fn codes(label: Option<&Codes>, a: &Answer, s: &mut Score) {
    let empty = Vec::new();
    let rows: &Vec<CodeRow> = a.codes.rows().unwrap_or(&empty);
    let mut wrong = 0;
    let positions = label.map(|c| c.positions.as_slice()).unwrap_or_default();
    for (i, p) in positions.iter().enumerate() {
        let got = rows.get(i);
        let right = got.is_some_and(|r| same_text(&r.code, &p.code) && r.meaning == p.meaning);
        s.count("codes", usize::from(right), usize::from(got.is_some()), 1);
        if !right {
            wrong += 1;
            if a.codes.rows().is_some() {
                s.misses.push(format!(
                    "codes/{}: {:?} instead of {:?}",
                    i + 1,
                    got.map(|r| (&r.code, &r.meaning)),
                    (&p.code, &p.meaning)
                ));
            }
        }
        for o in p.options.iter().filter(|o| !hidden(&o.means)) {
            let hit = got.and_then(|r| r.options.iter().find(|x| same_text(&x.code, &o.code)));
            let right = hit.is_some_and(|x| fits(&o.means, x.means.as_ref()));
            let metric = if words(&o.means) {
                "codes.words"
            } else {
                "codes.options"
            };
            s.count(metric, usize::from(right), usize::from(hit.is_some()), 1);
            if !right && !words(&o.means) {
                wrong += 1;
                if a.codes.rows().is_some() {
                    s.misses.push(format!(
                        "codes/{}/{}: {:?} instead of {:?}",
                        i + 1,
                        o.code,
                        hit.map(|x| &x.means),
                        o.means.values()
                    ));
                }
            }
        }
    }
    let extra = rows.len().saturating_sub(positions.len());
    s.count("codes", 0, extra, 0);
    let v = verdict(&a.codes, wrong + extra == 0, false);
    s.sections.insert(Section::Codes, v);
}

fn groups(j: &Joined) -> BTreeSet<BTreeSet<String>> {
    j.iter()
        .map(|g| g.iter().map(|n| norm::fold(n)).collect())
        .collect()
}

pub fn contacts(label: Option<&Contacts>, a: &Answer, s: &mut Score) {
    const ALWAYS: &str = "always";
    let empty = Vec::new();
    let rows: &Vec<ContactRow> = a.contacts.rows().unwrap_or(&empty);
    let mut all: Vec<(&str, Option<bool>, &Fact<Joined>)> = Vec::new();
    if let Some(c) = label {
        all.extend(c.always.iter().map(|f| (ALWAYS, None, f)));
        all.extend(
            c.positions
                .iter()
                .map(|p| (p.name.as_str(), p.returns, &p.joined)),
        );
    }
    let low = |t: &str| norm::fold(t).to_lowercase();
    // A name the sheet does not print is the reader's: then the order tells.
    let positions: Vec<&ContactRow> = rows.iter().filter(|r| low(&r.position) != ALWAYS).collect();
    let named = all
        .iter()
        .filter(|x| x.0 != ALWAYS)
        .all(|x| positions.iter().any(|r| low(&r.position) == low(x.0)));
    let (mut wrong, mut hides, mut nth) = (0, false, 0);
    for (name, returns, joined) in &all {
        let got = if *name == ALWAYS {
            rows.iter().find(|r| low(&r.position) == ALWAYS)
        } else if named {
            positions.iter().find(|r| low(&r.position) == low(name)).copied()
        } else {
            nth += 1;
            positions.get(nth - 1).copied()
        };
        if hidden(joined) {
            hides = true;
            continue;
        }
        let right = got.is_some_and(|r| match &r.joined {
            None => joined.values().is_empty(),
            Some(g) => joined.values().iter().any(|v| groups(v) == groups(g)),
        });
        s.count("contacts", usize::from(right), usize::from(got.is_some()), 1);
        if let (Some(want), Some(r)) = (returns, got) {
            s.count(
                "contacts.returns",
                usize::from(r.returns == Some(*want)),
                usize::from(r.returns.is_some()),
                1,
            );
        }
        if !right {
            wrong += 1;
            if a.contacts.rows().is_some() {
                s.misses.push(format!(
                    "contacts/{name}: {:?} instead of {:?}",
                    got.map(|r| &r.joined),
                    joined.values()
                ));
            }
        }
    }
    let known = all.iter().filter(|x| x.0 != ALWAYS).count();
    let extra = positions.len().saturating_sub(known);
    s.count("contacts", 0, extra, 0);
    let v = verdict(&a.contacts, wrong + extra == 0, hides);
    s.sections.insert(Section::Contacts, v);
}

/// Same quantity, same amount, same conditions as far as they are numbers.
fn mechanical_fit(l: &Mechanical, r: &MechanicalRow) -> (bool, bool) {
    (
        fits(&l.value, r.value.as_ref()),
        conditions(&l.conditions).0 == conditions(&r.conditions).0,
    )
}

pub fn mechanical(labels: &[Mechanical], a: &Answer, whole: bool, s: &mut Score) {
    let empty = Vec::new();
    let rows = a.mechanical.rows().unwrap_or(&empty);
    let mut used = vec![false; rows.len()];
    let mut wrong = 0;
    let (unseen, mut seen): (Vec<&Mechanical>, Vec<&Mechanical>) =
        labels.iter().partition(|m| hidden(&m.value));
    // The sure pairs first, so that a missing row does not take its neighbour's.
    let sure = |m: &Mechanical| {
        rows.iter()
            .any(|r| r.quantity == m.quantity && mechanical_fit(m, r) == (true, true))
    };
    seen.sort_by_key(|m| !sure(m));
    for m in seen {
        let hit = (0..rows.len())
            .filter(|i| !used[*i] && rows[*i].quantity == m.quantity)
            .min_by_key(|i| {
                let (value, conditions) = mechanical_fit(m, &rows[*i]);
                (!value, !conditions)
            });
        let right = hit.is_some_and(|i| mechanical_fit(m, &rows[i]) == (true, true));
        let said = words(&m.value);
        let metric = if said { "mechanical.words" } else { "mechanical" };
        s.count(metric, usize::from(right), usize::from(hit.is_some()), 1);
        if let Some(i) = hit {
            used[i] = true;
            anchor(&m.value, &rows[i].at, right, s);
            if right {
                let basis = rows[i].basis == m.basis;
                s.count("mechanical.basis", usize::from(basis), 1, 1);
                let on = rows[i].on.is_some() == m.on.is_some();
                if rows[i].on.is_some() || m.on.is_some() {
                    s.count("mechanical.on", usize::from(on), 1, 1);
                }
            }
        }
        if !right {
            wrong += usize::from(!said);
            if a.mechanical.rows().is_some() {
                s.misses.push(format!(
                    "mechanical/{}: {:?} instead of {:?}",
                    m.quantity,
                    hit.map(|i| &rows[i].value),
                    m.value.values()
                ));
            }
        }
    }
    for m in &unseen {
        if let Some(i) = (0..rows.len()).find(|i| !used[*i] && rows[*i].quantity == m.quantity) {
            used[i] = true;
        }
    }
    for (r, _) in rows.iter().zip(&used).filter(|(_, u)| whole && !**u) {
        let said = matches!(r.value, Some(Amount::Words { .. }));
        wrong += usize::from(!said);
        s.count(if said { "mechanical.words" } else { "mechanical" }, 0, 1, 0);
        s.misses.push(format!(
            "mechanical/{}: {:?} is not in the label",
            r.quantity, r.value
        ));
    }
    let v = verdict(&a.mechanical, wrong == 0, !unseen.is_empty());
    s.sections.insert(Section::Mechanical, v);
}

/// Which terminal plays which part. A label names a role only where the sheet makes it clear, so one more in the answer
/// is no error, and none of it decides about a document.
pub fn roles(l: &LabelFile, a: &Answer, s: &mut Score) {
    let Some(rows) = a.roles.rows() else { return };
    let set = |t: &[String]| t.iter().map(|n| norm::fold(n)).collect::<BTreeSet<_>>();
    let nodes = l.labels.nodes.as_deref().unwrap_or_default();
    for (n, r) in nodes.iter().flat_map(|n| n.roles.iter().map(move |r| (n, r))) {
        if r.terminals.values().is_empty() {
            continue;
        }
        let same = |x: &&super::answer::RoleRow| x.r#trait == n.r#trait && x.role == r.role;
        let hit = rows
            .iter()
            .filter(same)
            .any(|x| r.terminals.values().iter().any(|t| set(t) == set(&x.terminals)));
        let answered = rows.iter().any(|x| same(&x));
        s.count("roles", usize::from(hit), usize::from(answered), 1);
    }
}

/// Bank, use and alternate functions of one pin.
pub fn functions(p: &Pin, r: &super::answer::PinRow, s: &mut Score) {
    if let Some(g) = p.group.as_ref().filter(|g| !g.values().is_empty()) {
        let right = r
            .group
            .as_ref()
            .is_some_and(|x| g.values().iter().any(|v| same_text(v, x)));
        s.count(
            "pins.group",
            usize::from(right),
            usize::from(r.group.is_some()),
            1,
        );
    }
    if let Some(u) = p.r#use.as_ref().filter(|u| !u.values().is_empty()) {
        let right = r.r#use.is_some_and(|x| u.values().contains(&x));
        s.count("pins.use", usize::from(right), usize::from(r.r#use.is_some()), 1);
    }
    if let Some(list) = p.alternates.as_ref().and_then(|f| f.values().first()) {
        for want in list {
            let right = r
                .alternates
                .iter()
                .any(|x| same_text(&x.name, &want.name) && same_text(&x.heading, &want.heading));
            s.count("pins.alternates", usize::from(right), usize::from(right), 1);
        }
        let extra = r.alternates.len().saturating_sub(list.len());
        s.count("pins.alternates", 0, extra, 0);
    }
}
