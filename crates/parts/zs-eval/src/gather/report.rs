//! The tables of `data/truth/COLLECTION.md`.

use super::category::Category;
use super::choose::{Item, QUOTAS, Set};
use super::crawl::{Done, Fetched};
use super::strata::{PinsIn, Strata};
use super::{Row, makers::Makers};
use crate::net::host;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write;

fn percent(n: usize, of: usize) -> String {
    #[allow(clippy::cast_precision_loss, reason = "counts of documents")]
    let p = n as f64 * 100.0 / of.max(1) as f64;
    format!("{p:.0} %")
}

fn name<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_default()
}

/// One column of the table of variety: the makers and strata of its documents.
pub struct Column<'a> {
    pub title: &'a str,
    pub rows: Vec<(&'a str, &'a Strata)>,
}

fn band(n: u32, steps: &[u32]) -> String {
    let mut low = 1;
    for s in steps {
        if n <= *s {
            return if low == *s {
                format!("{s}")
            } else {
                format!("{low} to {s}")
            };
        }
        low = s + 1;
    }
    format!("over {}", low - 1)
}

type Trait = (&'static str, fn(&Strata) -> String);

const TRAITS: &[Trait] = &[
    ("Pins stand in", |s| name::<PinsIn>(&s.pins_in)),
    ("Most pins", |s| {
        if s.pins == 0 {
            "not known".into()
        } else {
            band(s.pins, &[3, 8, 16, 32, 64, 100])
        }
    }),
    ("Packages named", |s| {
        if s.packages == 0 {
            "none".into()
        } else {
            band(s.packages, &[1, 3, 10])
        }
    }),
    ("Pages", |s| band(s.pages, &[1, 2, 5, 10, 30, 100])),
    ("Language", |s| {
        s.languages.first().map_or("not known".into(), Clone::clone)
    }),
    ("Scan", |s| if s.scan { "yes" } else { "no" }.into()),
    ("Date", Strata::decade),
];

pub fn variety(columns: &[Column<'_>]) -> String {
    let mut out = String::from("| | |");
    for c in columns {
        let _ = write!(out, " {} |", c.title);
    }
    out.push_str("\n|---|---|");
    out.push_str(&"---|".repeat(columns.len()));
    out.push('\n');
    let mut line = |a: &str, b: &str, f: &dyn Fn(&Column<'_>) -> String| {
        let _ = write!(out, "| {a} | {b} |");
        for c in columns {
            let _ = write!(out, " {} |", f(c));
        }
        out.push('\n');
    };
    line("Documents", "", &|c| c.rows.len().to_string());
    line("Makers", "", &|c| {
        c.rows
            .iter()
            .map(|r| r.0)
            .collect::<BTreeSet<_>>()
            .len()
            .to_string()
    });
    line("Largest five makers", "", &|c| {
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        for r in &c.rows {
            *n.entry(r.0).or_default() += 1;
        }
        let mut n: Vec<usize> = n.into_values().collect();
        n.sort_unstable_by(|a, b| b.cmp(a));
        percent(n.iter().take(5).sum(), c.rows.len())
    });
    for (title, of) in TRAITS {
        let mut values: BTreeMap<String, usize> = BTreeMap::new();
        for r in columns.iter().flat_map(|c| &c.rows) {
            *values.entry(of(r.1)).or_default() += 1;
        }
        let mut values: Vec<(String, usize)> = values.into_iter().collect();
        let start = |s: &str| {
            s.trim_start_matches("over ")
                .split(' ')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .map(|n| n + u32::from(s.starts_with("over ")))
        };
        values.sort_by_key(|(v, n)| (start(v).unwrap_or(0), std::cmp::Reverse(*n), v.clone()));
        for (i, (v, _)) in values.iter().enumerate() {
            line(if i == 0 { title } else { "" }, v, &|c| {
                let n = c.rows.iter().filter(|r| of(r.1) == *v).count();
                format!("{n} ({})", percent(n, c.rows.len()))
            });
        }
    }
    out
}

/// The quotas that go across the categories.
pub fn quotas(rows: &[Row], usable: &[Item]) -> String {
    let mut out = String::from(
        "| Quota | Wanted in `train` | There | Missing | In `dev` | In `test` | Usable documents of the kind |\n|---|---|---|---|---|---|---|\n",
    );
    for q in QUOTAS {
        let count = |set: Set| {
            rows.iter()
                .filter(|r| r.set == set && !r.reserve && (q.meets)(&r.strata))
                .count()
        };
        let have = count(Set::Train);
        let _ = writeln!(
            out,
            "| {} | {} | {have} | {} | {} | {} | {} |",
            q.name,
            q.train,
            q.train.saturating_sub(have),
            count(Set::Dev),
            count(Set::Test),
            usable.iter().filter(|i| (q.meets)(&i.strata)).count()
        );
    }
    out
}

/// Per category: what was found, what is left without copies, what was chosen and how varied that is.
pub fn categories(
    list: &[Category],
    found: &[Strata],
    usable: &[Item],
    rows: &[Row],
    makers: &Makers,
) -> String {
    let mut out = String::from(
        "| Category | Found | Usable | `train`, wanted | `train` | Missing | `dev` | `test`, wanted | `test` | Missing | Reserve | Makers in `train` | Largest maker | Languages in `train` |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    let mut sum = [0usize; 10];
    for c in list {
        let of = |set: Set, reserve: bool| -> Vec<&Row> {
            rows.iter()
                .filter(|r| r.set == set && r.reserve == reserve && r.strata.category == c.id)
                .collect()
        };
        let (train, dev, test) = (of(Set::Train, false), of(Set::Dev, false), of(Set::Test, false));
        let mut houses: BTreeMap<&str, usize> = BTreeMap::new();
        let mut languages: BTreeMap<&str, usize> = BTreeMap::new();
        for r in &train {
            *houses.entry(makers.house(&r.maker)).or_default() += 1;
            let l = r.strata.languages.first().map_or("?", String::as_str);
            *languages.entry(l).or_default() += 1;
        }
        let mut languages: Vec<_> = languages.into_iter().collect();
        languages.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let languages: Vec<String> = languages.iter().map(|(l, n)| format!("{l} {n}")).collect();
        let numbers = [
            found.iter().filter(|s| s.category == c.id).count(),
            usable.iter().filter(|i| i.strata.category == c.id).count(),
            c.least.train,
            train.len(),
            c.least.train.saturating_sub(train.len()),
            dev.len(),
            c.least.test,
            test.len(),
            c.least.test.saturating_sub(test.len()),
            of(Set::Test, true).len() + of(Set::Dev, true).len(),
        ];
        let _ = write!(out, "| {} |", c.id);
        for (s, n) in sum.iter_mut().zip(numbers) {
            *s += n;
            let _ = write!(out, " {n} |");
        }
        let _ = writeln!(
            out,
            " {} | {} | {} |",
            houses.len(),
            houses.values().max().unwrap_or(&0),
            languages.join(", ")
        );
    }
    let _ = write!(out, "| all |");
    for n in sum {
        let _ = write!(out, " {n} |");
    }
    let _ = writeln!(
        out,
        " | | |\n\n{} found documents name no category.",
        found
            .iter()
            .filter(|s| s.category == super::category::UNKNOWN)
            .count()
    );
    out
}
pub fn per_maker(rows: &[Row]) -> String {
    let mut n: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for r in rows {
        n.entry(&r.maker).or_default()[r.set as usize] += 1;
    }
    let mut n: Vec<_> = n.into_iter().collect();
    n.sort_by_key(|(m, c)| (std::cmp::Reverse(c[0]), std::cmp::Reverse(c[2]), *m));
    let mut out = String::from("| Maker | `train` | `dev` | `test` |\n|---|---|---|---|\n");
    for (m, c) in n {
        let _ = writeln!(out, "| {m} | {} | {} | {} |", c[0], c[1], c[2]);
    }
    out
}

/// What became of the addresses, and of the makers.
pub fn failures(fetched: &[Fetched], done: &[Done], makers: &Makers) -> String {
    let short = |e: &str| -> String {
        let e = e.split(": robots.txt Content-Signal").next().unwrap_or(e);
        let e = if e.starts_with("leaves the maker's sites") {
            "leaves the maker's sites"
        } else {
            e
        };
        e.to_owned()
    };
    let mut why: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
    for f in fetched {
        if let Err(e) = &f.outcome {
            let w = why.entry(short(e)).or_default();
            w.0 += 1;
            w.1.insert(host(&f.url).unwrap_or_default());
        }
    }
    let mut why: Vec<_> = why.into_iter().collect();
    why.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
    let mut out = String::from("| Address asked for as a datasheet | Addresses | Hosts |\n|---|---|---|\n");
    let shas: HashSet<&String> = fetched.iter().filter_map(|f| f.outcome.as_ref().ok()).collect();
    let _ = writeln!(
        out,
        "| usable | {} ({} different files) | {} |",
        fetched.iter().filter(|f| f.outcome.is_ok()).count(),
        shas.len(),
        fetched
            .iter()
            .filter(|f| f.outcome.is_ok())
            .filter_map(|f| host(&f.url))
            .collect::<BTreeSet<_>>()
            .len()
    );
    for (e, (n, hosts)) in why {
        let _ = writeln!(out, "| {e} | {n} | {} |", hosts.len());
    }
    let mut ends: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let last: BTreeMap<&str, &Done> = done.iter().map(|d| (d.maker.as_str(), d)).collect();
    for (m, d) in &last {
        let key = if d.usable > 0 {
            "at least one usable document".to_owned()
        } else {
            short(&d.why)
        };
        ends.entry(key).or_default().push(m);
    }
    let mut ends: Vec<_> = ends.into_iter().collect();
    ends.sort_by_key(|(_, m)| std::cmp::Reverse(m.len()));
    let _ = write!(
        out,
        "\n| Maker's sites ({} makers in the list, {} searched) | Makers | |\n|---|---|---|\n",
        makers.all.len(),
        last.len()
    );
    for (e, m) in ends {
        let list = if e.starts_with("at least") {
            String::new()
        } else {
            m.join(", ")
        };
        let _ = writeln!(out, "| {e} | {} | {list} |", m.len());
    }
    out
}

/// What an eye saw in a document of the sample (`data/truth/strata-check.toml`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    pub sha256: String,
    /// Which look the document was part of: a random sample says how good the script is, others do not.
    pub round: String,
    /// The script's category in the draw that was looked at. The draw itself takes the seen one.
    pub guess: String,
    /// Not a datasheet at all: nothing else is judged.
    pub other: Option<String>,
    pub category: Option<String>,
    pub pins_in: Option<PinsIn>,
    pub pins: Option<u32>,
    pub several_packages: Option<bool>,
    pub language: Option<String>,
    pub scan: Option<bool>,
    /// 0 when the sheet prints none.
    pub year: Option<u16>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    #[serde(default)]
    pub document: Vec<Seen>,
}

/// The guesses of a draw against what was seen, per round of looking and per category guessed. A round says nothing
/// about the rules that were changed after it.
pub fn accuracy(check: &Check, rows: &[Row]) -> String {
    let mut out = String::from(
        "| Round | Looked at | Datasheets | With a guess | Guess right |\n|---|---|---|---|---|\n",
    );
    let mut rounds: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
    let mut each: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
    let mut wrong: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for d in &check.document {
        let guessed = d.guess != super::category::UNKNOWN;
        let right = d.category.as_deref() == Some(d.guess.as_str());
        let sheet = d.other.is_none();
        for n in [
            rounds.entry(&d.round).or_default(),
            each.entry(&d.guess).or_default(),
        ] {
            n[0] += 1;
            n[1] += usize::from(sheet);
            n[2] += usize::from(sheet && guessed);
            n[3] += usize::from(sheet && right);
        }
        if let Some(c) = d.category.as_deref().filter(|_| !right) {
            *wrong.entry(&d.guess).or_default().entry(c).or_default() += 1;
        }
    }
    for (r, [all, sheets, guessed, right]) in rounds {
        let _ = writeln!(
            out,
            "| {r} | {all} | {sheets} ({}) | {guessed} | {right} ({}) |",
            percent(sheets, all),
            percent(right, guessed)
        );
    }
    out.push_str("\n| Category guessed | Looked at | Datasheets | Guess right | Was in truth |\n|---|---|---|---|---|\n");
    for (c, [all, sheets, _, right]) in each {
        let list: Vec<String> = wrong
            .get(c)
            .into_iter()
            .flatten()
            .map(|(c, n)| format!("{c} {n}"))
            .collect();
        let _ = writeln!(out, "| {c} | {all} | {sheets} | {right} | {} |", list.join(", "));
    }
    out.push('\n');
    out.push_str(&others(check, rows));
    out
}

/// The strata beside the category, where an eye judged them.
fn others(check: &Check, rows: &[Row]) -> String {
    let mut n: BTreeMap<&str, (usize, usize, Vec<String>)> = BTreeMap::new();
    let mut add = |what: &'static str, ok: bool, wrong: String| {
        let e = n.entry(what).or_default();
        e.0 += usize::from(ok);
        e.1 += 1;
        if !ok {
            e.2.push(wrong);
        }
    };
    for d in &check.document {
        let Some(r) = rows.iter().find(|r| r.sha256 == d.sha256) else {
            continue;
        };
        let s = &r.strata;
        let id = format!("{} {}", r.maker, r.part);
        if let Some(p) = d.pins_in {
            add(
                "where the pins are",
                p == s.pins_in,
                format!("{id}: {} for {}", name(&s.pins_in), name(&p)),
            );
        }
        if let Some(p) = d.pins {
            add(
                "most pins (exact)",
                p == s.pins,
                format!("{id}: {} for {p}", s.pins),
            );
            add(
                "more than 100 pins",
                (p > 100) == (s.pins > 100),
                format!("{id}: {} for {p}", s.pins),
            );
        }
        if let Some(p) = d.several_packages {
            add(
                "several packages",
                p == (s.packages > 1),
                format!("{id}: {} named", s.packages),
            );
        }
        if let Some(l) = &d.language {
            let have = s.languages.first().map_or("", String::as_str);
            add("language", l == have, format!("{id}: {have} for {l}"));
        }
        if let Some(x) = d.scan {
            add("scan", x == s.scan, format!("{id}: {}", s.scan));
        }
        if let Some(y) = d.year {
            let have = if s.year_of_file { None } else { s.year };
            add(
                "printed year",
                have.unwrap_or(0) == y,
                format!("{id}: {} for {y}", have.unwrap_or(0)),
            );
            add(
                "before 2000",
                (y > 0 && y < 2000) == s.old() || y == 0,
                format!("{id}: {:?} for {y}", s.year),
            );
        }
    }
    let mut out = String::from("| Stratum | Right | Wrong ones |\n|---|---|---|\n");
    for (what, (ok, of, wrong)) in n {
        let _ = writeln!(out, "| {what} | {ok} of {of} | {} |", wrong.join("; "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands() {
        let b = |n| band(n, &[1, 3, 10]);
        assert_eq!([b(1), b(2), b(10), b(11)], ["1", "2 to 3", "4 to 10", "over 10"]);
    }
}
