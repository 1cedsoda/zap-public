//! The checks of the sections that came with guideline 3: value tables, part-number codes, contacts, nodes and mechanical
//! facts, and which of them the category asks for.

use super::format::{Amount, Codes, Contacts, Fact, LabelFile, Node, Pin, Span, Stated, Table};
use super::norm;
use super::targets::{Ask, SAMPLE, cell_name, cells, draw};
use super::validate::Report;
use super::vocab::{self, Kind};
use std::collections::BTreeSet;

/// More options of one position are not listed.
const OPTIONS: usize = 20;

pub fn check(file: &LabelFile, r: &mut Report) {
    let l = &file.labels;
    let functions = file
        .category
        .as_deref()
        .and_then(vocab::category)
        .is_some_and(|c| c.asks.contains(&Ask::Functions));
    let bare = |p: &Pin| p.group.is_none() && p.r#use.is_none() && p.alternates.is_none();
    if functions && l.pins.iter().any(bare) {
        r.notes.push(
            "pins: the category asks for group, use and alternates, and some pins have none of them".into(),
        );
    }
    let mut error = |e: String| r.errors.push(e);
    asked(file, &mut error);
    let numbers: BTreeSet<&str> = l.pins.iter().map(|p| p.number.as_str()).collect();
    // With a sample, or where the category asks no pins, nobody can tell whether a terminal exists.
    let known = |n: &str| !l.pins_complete || l.pins.is_empty() || numbers.contains(n);
    let nodes = l.nodes.as_deref().unwrap_or_default();
    let ids: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    if ids.len() != nodes.len() {
        error("nodes: an id twice".into());
    }
    for n in nodes {
        node(n, &known, &mut error);
    }
    for x in &l.ratings {
        if let Some(on) = x.on.as_deref().filter(|on| !ids.contains(on)) {
            error(format!("ratings/{}: no node {on}", x.quantity));
        }
    }
    if let Some(Stated::Given(t)) = &l.table {
        tables(&file.case, t, &mut error);
    }
    if let Some(Stated::Given(c)) = &l.codes {
        codes(c, &mut error);
        if norm::fold(&c.number) != norm::fold(&file.target.part) {
            error(format!(
                "codes: {} is not the target {}",
                c.number, file.target.part
            ));
        }
    }
    if let Some(Stated::Given(c)) = &l.contacts {
        contacts(c, &known, &mut error);
    }
    for m in l.mechanical.iter().filter_map(Stated::given).flatten() {
        let path = format!("mechanical/{}", m.quantity);
        if let Some(on) = m.on.as_deref().filter(|on| !ids.contains(on)) {
            error(format!("{path}: no node {on}"));
        }
        match vocab::mechanical(&m.quantity) {
            None => error(format!("{path}: is no mechanical quantity")),
            Some(k) => amounts(&path, &m.value, Some(k), &mut error),
        }
    }
}

fn asked(file: &LabelFile, error: &mut dyn FnMut(String)) {
    let l = &file.labels;
    let Some(name) = &file.category else { return };
    let Some(c) = vocab::category(name) else {
        error(format!("category: taxonomy.toml has no {name}"));
        return;
    };
    match &file.class {
        Some(k) if !c.classes.contains(k) => {
            error(format!("class: {k} is no class of {name}"));
        }
        None if !c.classes.is_empty() => error(format!("class: one of {:?}", c.classes)),
        _ => {}
    }
    // A changed copy labels one fact and leaves the rest out.
    if file.partial().is_some() {
        return;
    }
    for (ask, section, there, pages) in [
        (Ask::Table, "table", l.table.is_some(), l.table_pages.is_some()),
        (Ask::Table, "codes", l.codes.is_some(), l.table_pages.is_some()),
        (
            Ask::Mechanical,
            "mechanical",
            l.mechanical.is_some(),
            l.mechanical_pages.is_some(),
        ),
        (Ask::Contacts, "contacts", l.contacts.is_some(), true),
    ] {
        if !c.asks.contains(&ask) {
            if there {
                error(format!("{section}: {name} does not ask for it"));
            }
        } else if !there || !pages {
            error(format!(
                "{section}: asked and missing, or without its page list; label it not_stated if the sheet has none"
            ));
        }
    }
}

fn amounts(path: &str, f: &Fact<Amount>, kind: Option<Kind>, error: &mut dyn FnMut(String)) {
    for a in f.values() {
        amount(path, a, kind, error);
    }
}

fn amount(path: &str, a: &Amount, kind: Option<Kind>, error: &mut dyn FnMut(String)) {
    match a {
        Amount::Words { words } => {
            if words.trim().is_empty() {
                error(format!("{path}: no words"));
            }
        }
        Amount::List { list } => {
            if list.len() < 2 || list.iter().any(|x| matches!(x, Amount::List { .. })) {
                error(format!("{path}: a list has two or more plain values"));
            }
            for x in list {
                amount(path, x, kind, error);
            }
        }
        Amount::Number(Span { min, nom, max, unit }) => {
            let given: Vec<f64> = [*min, *nom, *max].into_iter().flatten().collect();
            if given.is_empty() || given.iter().any(|x| !x.is_finite()) || !given.is_sorted() {
                error(format!("{path}: {given:?} is empty or not in ascending order"));
            }
            match (vocab::unit(unit), kind) {
                (_, Some(Kind::Words)) => {
                    error(format!("{path}: is said in words, not as a number"));
                }
                // Without a quantity the printed unit stands as it is.
                (_, None) => {}
                (None, _) => error(format!("{path}: {unit:?} is no known unit (quantities.toml)")),
                (Some((_, u)), Some(k)) if !k.takes(u) => {
                    error(format!("{path}: {unit:?} is no unit of this quantity"));
                }
                _ => {}
            }
        }
    }
}

fn tables(case: &str, all: &[Table], error: &mut dyn FnMut(String)) {
    let ids: BTreeSet<&str> = all.iter().map(|t| t.id.as_str()).collect();
    if all.is_empty() || ids.len() != all.len() {
        error("table: an empty list, or an id twice".into());
    }
    for t in all {
        let path = format!("table/{}", t.id);
        if !vocab::table_key(&t.key) {
            error(format!("{path}: {:?} is no kind of key", t.key));
        }
        let kinds: Vec<Option<Kind>> = t
            .columns
            .iter()
            .map(|c| {
                let q = c.quantity.as_deref()?;
                let k = vocab::column(q);
                if k.is_none() {
                    error(format!("{path}: column {:?}: no quantity {q}", c.heading));
                }
                k
            })
            .collect();
        let mut keys = BTreeSet::new();
        for row in &t.rows {
            if row.key.trim().is_empty() || !keys.insert(norm::fold(&row.key)) {
                error(format!("{path}: row {:?} is empty or twice", row.key));
            }
            if row.cells.len() != t.columns.len() {
                error(format!(
                    "{path}/{}: {} cells for {} columns",
                    row.key,
                    row.cells.len(),
                    t.columns.len()
                ));
            }
            for (i, c) in row.cells.iter().enumerate() {
                match c {
                    Some(f) => amounts(
                        &format!("{path}/{}/{}", row.key, i + 1),
                        f,
                        kinds.get(i).copied().flatten(),
                        error,
                    ),
                    None if t.complete => {
                        error(format!("{path}/{}/{}: complete and empty", row.key, i + 1));
                    }
                    None => {}
                }
            }
        }
    }
    if all.iter().all(|t| t.complete) {
        return;
    }
    // A part of the cells: exactly the drawn ones, which only the extent of every table can tell.
    let mut names = Vec::new();
    for t in all {
        let Some(extent) = &t.extent else {
            error(format!("table/{}: a draw needs the extent of every table", t.id));
            return;
        };
        if t.rows.iter().any(|r| r.at.is_none()) {
            error(format!("table/{}: a drawn row needs its place", t.id));
            return;
        }
        for e in extent {
            for row in 1..=e.rows {
                names.extend((0..t.columns.len()).map(|c| cell_name(&t.id, [e.page, row], c)));
            }
        }
    }
    let want = draw(names, case);
    let have: BTreeSet<String> = all
        .iter()
        .flat_map(|t| cells(t).filter(|(_, i, j)| t.rows[*i].cells[*j].is_some()))
        .map(|x| x.0)
        .collect();
    if want != have {
        error(format!(
            "table: {} cells are labelled that were not drawn, {} drawn ones are missing: {:?}",
            have.difference(&want).count(),
            want.difference(&have).count(),
            want.difference(&have).take(5).collect::<Vec<_>>()
        ));
    }
}

/// `p3-1:6:3=40,4=12`: table p3-1 with 6 columns, 40 rows on page 3 and 12 on page 4.
pub fn draw_of(case: &str, tables: &[String]) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for t in tables {
        let bad = || format!("{t:?} is not <id>:<columns>:<page>=<rows>,...");
        let mut parts = t.split(':');
        let (Some(id), Some(columns), Some(pages), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(bad());
        };
        let columns: usize = columns.parse().map_err(|_| bad())?;
        for p in pages.split(',') {
            let (page, rows) = p.split_once('=').ok_or_else(bad)?;
            let page: u32 = page.parse().map_err(|_| bad())?;
            for row in 1..=rows.parse::<u32>().map_err(|_| bad())? {
                names.extend((0..columns).map(|c| cell_name(id, [page, row], c)));
            }
        }
    }
    // In reading order, which is how they are looked up.
    let all = names.len();
    let drawn = draw(names.iter().cloned(), case);
    if all <= SAMPLE {
        return Ok(names);
    }
    Ok(names.into_iter().filter(|n| drawn.contains(n)).collect())
}

fn codes(c: &Codes, error: &mut dyn FnMut(String)) {
    let made: String = c
        .positions
        .iter()
        .flat_map(|p| [p.before.as_str(), p.code.as_str()])
        .collect();
    if norm::fold(&made) != norm::fold(&c.number) {
        error(format!("codes: the positions make {made:?}, not {:?}", c.number));
    }
    for (i, p) in c.positions.iter().enumerate() {
        let path = format!("codes/{} ({:?})", i + 1, p.code);
        if !vocab::code_meaning(&p.meaning) {
            error(format!("{path}: no meaning {:?}", p.meaning));
        }
        let listed: BTreeSet<&str> = p.options.iter().map(|o| o.code.as_str()).collect();
        if listed.len() != p.options.len() {
            error(format!("{path}: an option twice"));
        }
        if !p.code.is_empty() && !listed.contains(p.code.as_str()) {
            error(format!("{path}: the target's own code is no option"));
        }
        if p.options.len() > OPTIONS {
            error(format!("{path}: more than {OPTIONS} options: only the target's"));
        }
        for o in &p.options {
            amounts(&format!("{path}/{}", o.code), &o.means, None, error);
        }
    }
}

fn contacts(c: &Contacts, known: &dyn Fn(&str) -> bool, error: &mut dyn FnMut(String)) {
    let names: BTreeSet<&str> = c.positions.iter().map(|p| p.name.as_str()).collect();
    if names.len() != c.positions.len() {
        error("contacts: a position twice".into());
    }
    let every = c.always.iter().map(|f| ("always", f));
    let every = every.chain(c.positions.iter().map(|p| (p.name.as_str(), &p.joined)));
    for (name, joined) in every {
        for sets in joined.values() {
            let mut seen = BTreeSet::new();
            if sets.iter().any(|s| s.len() < 2) {
                error(format!("contacts/{name}: one terminal alone is not joined"));
            }
            for n in sets.iter().flatten() {
                if !seen.insert(n) {
                    error(format!("contacts/{name}: {n} in two groups, which are one then"));
                }
                if !known(n) {
                    error(format!("contacts/{name}: no terminal {n}"));
                }
            }
        }
    }
}

fn node(n: &Node, known: &dyn Fn(&str) -> bool, error: &mut dyn FnMut(String)) {
    let path = format!("nodes/{}", n.id);
    let Some(t) = vocab::traits().get(&n.r#trait) else {
        error(format!("{path}: nodes.toml has no trait {}", n.r#trait));
        return;
    };
    if n.count == 0 {
        error(format!("{path}: a count of 0"));
    }
    let mut seen = BTreeSet::new();
    for x in &n.roles {
        if !t.roles.contains(&x.role) && !t.optional.contains(&x.role) {
            error(format!("{path}: {} has no role {}", n.r#trait, x.role));
        }
        if !seen.insert(&x.role) {
            error(format!("{path}: the role {} twice", x.role));
        }
        for number in x.terminals.values().iter().flatten().filter(|t| !known(t)) {
            error(format!("{path}/{}: no terminal {number}", x.role));
        }
    }
}
