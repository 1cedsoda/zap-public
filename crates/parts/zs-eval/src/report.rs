//! `data/eval/RESULTS.md`, the misses of dev and the comparison with the thresholds.

use crate::collect::FetchReport;
use crate::eval::{Miss, Results, Tally};
use crate::judge::Judgements;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Set, run, metric: a percentage. A metric is one of a tally (`pins`, `pinouts.precision`,
/// `value:<property>`) or a macro average (`class:pins`, `manufacturer:pins`).
pub type Numbers = BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thresholds {
    /// Accepted: the check fails below.
    pub ratchet: Numbers,
    /// Wanted: the check says how far away they are.
    #[serde(default)]
    pub goal: Numbers,
}

pub const NOTES: &str = "<!-- notes -->";
const METRICS: [&str; 8] = [
    "pins",
    "pins_strict",
    "pinouts",
    "package",
    "package_family",
    "terminals",
    "pitch",
    "values",
];
/// Smaller groups are lumped together: a percentage of three documents says nothing.
const MIN_GROUP: usize = 8;

pub fn percent((ok, n): (usize, usize)) -> f64 {
    if n == 0 { 0.0 } else { 100.0 * ok as f64 / n as f64 }
}

fn cell(t: Option<&Tally>, metric: &str) -> String {
    match t.and_then(|t| t.get(metric)) {
        Some(&(ok, n)) => format!("{:.1} % ({ok}/{n})", percent((ok, n))),
        None => "–".into(),
    }
}

/// Every threshold that is not met. A threshold for something that was not measured fails too: a
/// metric that silently disappears must not pass.
pub fn check(results: &Results, ratchet: &Numbers) -> Vec<String> {
    each(ratchet)
        .filter_map(
            |(set, run, metric, min)| match measured(results, set, run, metric) {
                // Thresholds are written with one decimal.
                Some((got, _)) if got + 0.05 >= min => None,
                Some((got, of)) => Some(format!("{set} {run} {metric}: {got:.2} %{of}, accepted {min} %")),
                None => Some(format!("{set} {run} {metric}: not measured, accepted {min} %")),
            },
        )
        .collect()
}

/// The goals with what is there now and whether they are reached.
pub fn goals(results: &Results, goal: &Numbers) -> Vec<(String, f64, Option<f64>)> {
    each(goal)
        .map(|(set, run, metric, want)| {
            let got = measured(results, set, run, metric).map(|g| g.0);
            (format!("{set} {run} {metric}"), want, got)
        })
        .collect()
}

fn each(numbers: &Numbers) -> impl Iterator<Item = (&str, &str, &str, f64)> {
    numbers.iter().flat_map(|(set, runs)| {
        runs.iter().flat_map(move |(run, metrics)| {
            metrics
                .iter()
                .map(move |(m, v)| (set.as_str(), run.as_str(), m.as_str(), *v))
        })
    })
}

/// A number in per cent and what it counts.
fn measured(r: &Results, set: &str, run: &str, metric: &str) -> Option<(f64, String)> {
    if let Some((dim @ ("class" | "manufacturer"), m)) = metric.split_once(':') {
        // Groups are kept for one run only.
        return (run == "count")
            .then(|| r.macros.get(set)?.get(dim)?.get(m))
            .flatten()
            .map(|v| (*v, String::new()));
    }
    let n = r.sets.get(set)?.get(run)?.get(metric)?;
    Some((percent(*n), format!(" ({}/{})", n.0, n.1)))
}

/// Failure classes by what they cost: class to (documents, lost pins or values).
fn classes(misses: &[Miss], metric: &str) -> Vec<(&'static str, usize, usize)> {
    let mut by: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
    for m in misses
        .iter()
        .filter(|m| m.metric == metric && !m.id.starts_with("gold:"))
    {
        let e = by.entry(m.class).or_default();
        e.0 += 1;
        e.1 += m.weight;
    }
    let mut out: Vec<_> = by.into_iter().map(|(c, (d, w))| (c, d, w)).collect();
    out.sort_by_key(|(_, d, w)| std::cmp::Reverse((*w, *d)));
    out
}

pub fn markdown(
    r: &Results,
    judged: &Judgements,
    fetch: Option<&FetchReport>,
    seconds: f64,
    jobs: usize,
    goals: &[(String, f64, Option<f64>)],
    notes: &str,
) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Extraction results\n");
    let _ = writeln!(
        s,
        "Written by `zs-eval run --write`; the text after the `notes` marker is kept. How the sets are \
         made and compared: `data/eval/README.md`. `held_out` was never looked at; compare it with \
         `dev_raw`, which has the same label noise, not with `dev`, whose sampled wrong labels are \
         taken out.\n"
    );
    let docs: Vec<String> = r.documents.iter().map(|(k, n)| format!("{k} {n}")).collect();
    let _ = writeln!(
        s,
        "Documents: {}. This run: {seconds:.0} s with {jobs} workers.\n",
        docs.join(", ")
    );
    if !r.failed.is_empty() {
        let _ = writeln!(s, "Not measured: {}.\n", r.failed.len());
    }
    for (run, about) in [
        ("mpn", "Told the part number only"),
        (
            "count",
            "Told the part number and the pin count (the strict baseline)",
        ),
        ("package", "Told the package too, as the engine does"),
    ] {
        let _ = writeln!(s, "## {about} (`{run}`)\n");
        table(
            &mut s,
            "Set",
            ["gold", "dev", "dev_raw", "held_out"]
                .iter()
                .map(|set| ((*set).to_owned(), r.sets.get(set).and_then(|x| x.get(run)))),
        );
    }
    macro_table(&mut s, r);
    coverage(&mut s, r);
    values_table(&mut s, r);
    if !goals.is_empty() {
        let _ = writeln!(s, "## Goals\n\n| What | Goal | Now |\n|---|---|---|");
        for (what, want, got) in goals {
            let got = got.map_or("not measured".into(), |g| format!("{g:.1} %"));
            let _ = writeln!(s, "| {what} | {want} % | {got} |");
        }
        let _ = writeln!(s);
    }
    let sampled = judged.sampled();
    if !sampled.is_empty() {
        let _ = writeln!(s, "## Unusable silver labels\n");
        let _ = writeln!(
            s,
            "Random disagreements in dev judged against the PDF. Agreements are taken as right, so the \
             estimate is the share of disagreeing labels (`dev_raw`, `count`) times the share of those \
             that are the label's fault, in brackets its 95 % interval.\n"
        );
        let _ = writeln!(
            s,
            "| Label | Judged | Label wrong | Not stated in the document | Only spelled differently | Unusable labels in the set |"
        );
        let _ = writeln!(s, "|---|---|---|---|---|---|");
        for (metric, j) in &sampled {
            // A document's pins are judged together, so for pins the unit is the pinout.
            let key = if metric == "pins" { "pinouts" } else { metric };
            let (set, run) = match key {
                "values" => ("values_dev_raw", "package"),
                _ => ("dev_raw", "count"),
            };
            let miss = r
                .sets
                .get(set)
                .and_then(|x| x.get(run))
                .and_then(|t| t.get(key))
                .map_or(0.0, |n| 100.0 - percent(*n));
            let (lo, hi) = wilson(j.label_wrong + j.not_stated, j.judged);
            let _ = writeln!(
                s,
                "| {key} | {} | {} | {} | {} | {:.1} % ({:.1}–{:.1}) |",
                j.judged,
                j.label_wrong,
                j.not_stated,
                j.spelling,
                miss * (j.label_wrong + j.not_stated) as f64 / j.judged as f64,
                miss * lo,
                miss * hi,
            );
        }
        let _ = writeln!(s);
    }
    let _ = writeln!(s, "## Failure classes in dev (`count`)\n");
    let empty = Vec::new();
    let misses = r.misses.get("count").unwrap_or(&empty);
    let _ = writeln!(s, "| What | Class | Documents | Lost |");
    let _ = writeln!(s, "|---|---|---|---|");
    for metric in ["pins", "package", "pitch"] {
        for (c, d, w) in classes(misses, metric) {
            let _ = writeln!(s, "| {metric} | {c} | {d} | {w} |");
        }
    }
    let _ = writeln!(s);
    for (dim, groups) in &r.groups {
        for set in ["dev", "held_out"] {
            let _ = writeln!(s, "## By {dim}, {set} (`count`)\n");
            let mut rows: Vec<(String, Tally)> = Vec::new();
            let mut rest = Tally::new();
            let mut lumped = BTreeSet::new();
            for (g, sets) in groups {
                let Some(t) = sets.get(set) else { continue };
                if *dim != "class" && t.get("documents").map_or(0, |d| d.1) < MIN_GROUP {
                    lumped.insert(g);
                    for (m, n) in t {
                        let e = rest.entry(m.clone()).or_default();
                        e.0 += n.0;
                        e.1 += n.1;
                    }
                } else {
                    rows.push((g.clone(), t.clone()));
                }
            }
            rows.sort_by_key(|(_, t)| std::cmp::Reverse(t.get("documents").map_or(0, |d| d.1)));
            if !lumped.is_empty() {
                rows.push((format!("{} smaller groups", lumped.len()), rest));
            }
            let named = rows.iter().map(|(g, t)| {
                let n = t.get("documents").map_or(0, |d| d.1);
                (format!("{g} ({n})"), Some(t))
            });
            table(&mut s, dim, named);
        }
    }
    if let Some(f) = fetch {
        let _ = writeln!(s, "## Downloads\n");
        let _ = writeln!(
            s,
            "{} URLs tried, {} usable, {} different documents. Hosts given up: {}, with {} further URLs not asked.\n",
            f.attempted,
            f.usable,
            f.documents,
            f.hosts_given_up.len(),
            f.hosts_given_up.values().map(|h| h.1).sum::<usize>()
        );
        let _ = writeln!(s, "| Failure | URLs |");
        let _ = writeln!(s, "|---|---|");
        let mut rows: Vec<_> = f.failed.iter().collect();
        rows.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (why, n) in rows {
            let _ = writeln!(s, "| {why} | {n} |");
        }
        let _ = writeln!(s, "\n| Host given up | Why | URLs not asked |");
        let _ = writeln!(s, "|---|---|---|");
        let mut rows: Vec<_> = f.hosts_given_up.iter().collect();
        rows.sort_by_key(|(_, h)| std::cmp::Reverse(h.1));
        for (host, (why, n)) in rows {
            let _ = writeln!(s, "| {host} | {why} | {n} |");
        }
        let _ = writeln!(s);
    }
    s.push_str(notes);
    s
}

fn macro_table(s: &mut String, r: &Results) {
    let _ = writeln!(
        s,
        "## Macro averages (`count`)\n\nThe mean of the groups' percentages: every class of part counts \
         once, and every manufacturer with at least three documents. The classes are listed below.\n"
    );
    let metrics = ["pins", "pinouts", "package", "pitch"];
    let _ = writeln!(s, "| Set | Mean over | {} |", metrics.join(" | "));
    let _ = writeln!(s, "|---|---{}|", "|---".repeat(metrics.len()));
    for set in ["dev_raw", "held_out"] {
        for dim in ["class", "manufacturer"] {
            let cells: Vec<String> = metrics
                .iter()
                .map(|m| {
                    measured(r, set, "count", &format!("{dim}:{m}"))
                        .map_or("–".into(), |v| format!("{:.1} %", v.0))
                })
                .collect();
            let _ = writeln!(s, "| {set} | {dim} | {} |", cells.join(" | "));
        }
    }
    let _ = writeln!(s);
}

fn coverage(s: &mut String, r: &Results) {
    let _ = writeln!(
        s,
        "## Coverage and precision\n\nHow often there is an answer, and how often an answer is right. \
         `pinouts`: any pin table, and every labelled pin of it right.\n"
    );
    let sets = ["gold", "dev_raw", "held_out"];
    let _ = writeln!(
        s,
        "| Run | Property |{}",
        sets.map(|x| format!(" {x}: answers | {x}: right |")).concat()
    );
    let _ = writeln!(s, "|---|---|{}", "---|".repeat(2 * sets.len()));
    for run in ["count", "package"] {
        for m in ["pins", "pinouts", "package", "pitch"] {
            let cells = sets.map(|set| {
                let t = r.sets.get(set).and_then(|x| x.get(run));
                let (a, p) = (format!("{m}.answered"), format!("{m}.precision"));
                format!(" {} | {} |", cell(t, &a), cell(t, &p))
            });
            let _ = writeln!(s, "| {run} | {m} |{}", cells.concat());
        }
    }
    let _ = writeln!(
        s,
        "\nPinouts sure enough to stand without a review (`data/extract/confidence.toml`), and the others, \
         which are proposals. Right by the label's word; what that hides: `data/eval/CALIBRATION.md`.\n"
    );
    let _ = writeln!(
        s,
        "| Run | Set | All: right | Stand | Stand: right | Proposed: right |\n|---|---|---|---|---|---|"
    );
    for run in ["mpn", "count", "package"] {
        for set in sets {
            let t = r.sets.get(set).and_then(|x| x.get(run));
            let _ = writeln!(
                s,
                "| {run} | {set} | {} | {} | {} | {} |",
                cell(t, "pinouts.precision"),
                cell(t, "pinouts.standing"),
                cell(t, "pinouts.standing.precision"),
                cell(t, "pinouts.proposed.precision")
            );
        }
    }
    let _ = writeln!(s);
}

/// Values by property: what gold and the distributor label. Properties the extractors cannot read are
/// listed too, since that is where most labels are.
fn values_table(s: &mut String, r: &Results) {
    let _ = writeln!(
        s,
        "## Values (`count` for gold, `package` for the distributor's)\n\nDistributor labels are \
         JLCPCB's attributes; what they are worth: `data/eval/README.md`. `right`: of the answers that \
         can be compared.\n"
    );
    let sets = [
        ("gold", "count"),
        ("values_dev_raw", "package"),
        ("values_dev", "package"),
        ("values_held_out", "package"),
    ];
    let of = |(set, run): (&str, &str)| r.sets.get(set).and_then(|x| x.get(run));
    let mut names: BTreeSet<&str> = BTreeSet::new();
    for t in sets.into_iter().filter_map(of) {
        names.extend(
            t.keys()
                .filter(|k| k.starts_with("value:") && k.ends_with(".answered"))
                .filter_map(|k| k.strip_suffix(".answered")),
        );
    }
    let _ = writeln!(
        s,
        "| Property |{}",
        sets.map(|(x, _)| format!(" {x}: answers | {x}: right |"))
            .concat()
    );
    let _ = writeln!(s, "|---|{}", "---|".repeat(2 * sets.len()));
    for name in std::iter::once("values").chain(names) {
        let cells = sets.map(|x| {
            let (a, p) = (format!("{name}.answered"), format!("{name}.precision"));
            format!(" {} | {} |", cell(of(x), &a), cell(of(x), &p))
        });
        let shown = match name {
            "values" => "all that extractors read",
            n => n.trim_start_matches("value:"),
        };
        let _ = writeln!(s, "| {shown} |{}", cells.concat());
    }
    let _ = writeln!(s);
    let (agree, differ) = &r.distributor_against_gold;
    if agree + differ.len() > 0 {
        let _ = writeln!(
            s,
            "On the gold parts themselves the distributor agrees with {agree} of {} hand-checked values. \
             It differs on: {}.\n",
            agree + differ.len(),
            differ.join(", ")
        );
    }
    let undecided = |set| {
        of((set, "package"))
            .and_then(|t| t.get("values.undecided"))
            .map_or(0, |n| n.1)
    };
    let _ = writeln!(
        s,
        "Left out because label and answer cannot be compared (another basis, other conditions): {} in \
         `values_dev_raw`, {} in `values_held_out`.\n",
        undecided("values_dev_raw"),
        undecided("values_held_out")
    );
}
/// The 95 % Wilson interval of a proportion, as fractions.
pub fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let (n, p, z) = (n as f64, k as f64 / n as f64, 1.96f64);
    let mid = p + z * z / (2.0 * n);
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt();
    let d = 1.0 + z * z / n;
    (((mid - half) / d).max(0.0), ((mid + half) / d).min(1.0))
}

fn table<'a>(s: &mut String, head: &str, rows: impl Iterator<Item = (String, Option<&'a Tally>)>) {
    let rows: Vec<_> = rows.collect();
    let shown: Vec<&str> = METRICS
        .into_iter()
        .filter(|m| rows.iter().any(|(_, t)| t.is_some_and(|t| t.contains_key(*m))))
        .collect();
    let _ = writeln!(s, "| {head} | {} |", shown.join(" | "));
    let _ = writeln!(s, "|---{}|", "|---".repeat(shown.len()));
    for (name, t) in rows {
        let cells: Vec<String> = shown.iter().map(|m| cell(t, m)).collect();
        let _ = writeln!(s, "| {name} | {} |", cells.join(" | "));
    }
    let _ = writeln!(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(ok: usize) -> Results {
        let mut r = Results::default();
        r.sets
            .entry("held_out")
            .or_default()
            .entry("count")
            .or_default()
            .insert("pins".into(), (ok, 1000));
        r
    }

    #[test]
    fn a_number_below_its_threshold_fails() {
        let t: Numbers = toml::from_str("[held_out.count]\npins = 75.3\n").unwrap();
        assert!(check(&results(753), &t).is_empty());
        assert!(check(&results(800), &t).is_empty());
        assert_eq!(check(&results(751), &t).len(), 1);
    }

    #[test]
    fn a_metric_that_vanished_fails() {
        let t: Numbers = toml::from_str("[held_out.package]\npins = 1.0\n").unwrap();
        assert!(check(&results(1000), &t)[0].contains("not measured"));
    }

    #[test]
    fn the_interval_holds_the_share() {
        let (lo, hi) = wilson(5, 20);
        assert!(lo > 0.08 && lo < 0.25 && hi > 0.25 && hi < 0.48);
        assert_eq!(wilson(0, 0), (0.0, 1.0));
    }
}
