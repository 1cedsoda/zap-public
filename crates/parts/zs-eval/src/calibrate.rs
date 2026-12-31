//! Fits the confidence of pin tables, packages and pitches (`data/extract/confidence.toml`) on the dev part of
//! the silver set. Every probability that is reported or that a threshold is chosen by comes from a model that
//! did not see the part's manufacturer: datasheets of one maker look alike.

use crate::docs::Cache;
use crate::eval::{Case, RUNS, Run, Truth, extract, score_silver};
use crate::judge::{Functional, Judgements};
use crate::label::parsed;
use crate::split::{Split, stable};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use zs_extract::confidence::{Facts, Model, Models, PACKAGE, PINS, PITCH};

const FOLDS: usize = 10;
/// Strength of the pull towards zero: one weight unit costs as much as one misjudged document in e.
const RIDGE: f64 = 1.0;
/// A weight below it changes a probability by at most three points and is left out.
const SMALL: f64 = 0.12;
/// The share of right answers wanted among those that stand.
pub const WANTED: f64 = 0.90;
/// Where values go to review when no threshold gives that share (`review_confidence` of the engine).
const FALLBACK: f64 = 0.8;

#[derive(Clone)]
pub struct Example {
    pub id: String,
    pub maker: String,
    pub run: Run,
    pub facts: Facts,
    /// Functionally right: with the label's word or the sheet's.
    pub right: bool,
    /// Right by the ruler of the harness, which accepts spellings only.
    pub spelled: bool,
}

pub type Examples = BTreeMap<&'static str, Vec<Example>>;

pub fn examples(
    cache: &Cache,
    cases: &[Case],
    judged: &Judgements,
    functional: &Functional,
    jobs: usize,
) -> Examples {
    let cases: Vec<&Case> = cases
        .iter()
        .filter(|c| c.split == Split::Dev && matches!(c.truth, Truth::Silver(_)))
        .collect();
    let next = AtomicUsize::new(0);
    let found: Mutex<Vec<(&'static str, Example)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                while let Some(case) = cases.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let out = of_case(cache, case, judged, functional);
                    found.lock().expect("examples").extend(out);
                }
            });
        }
    });
    let mut all = found.into_inner().expect("examples");
    all.sort_by(|a, b| (a.0, &a.1.id, a.1.run).cmp(&(b.0, &b.1.id, b.1.run)));
    let mut out = Examples::new();
    for (answer, e) in all {
        out.entry(answer).or_default().push(e);
    }
    out
}

fn of_case(
    cache: &Cache,
    case: &Case,
    judged: &Judgements,
    functional: &Functional,
) -> Vec<(&'static str, Example)> {
    let Truth::Silver(s) = &case.truth else {
        return Vec::new();
    };
    let (Some(s), Ok(mut doc)) = (judged.apply(s), cache.text(&case.doc.sha256)) else {
        return Vec::new();
    };
    let wide = functional.widen(&s);
    let mut out = Vec::new();
    for run in RUNS {
        let got = extract(cache, &case.doc.sha256, &mut doc, &case.hint(run));
        let tally = score_silver(&s, &got, false).0;
        let widened = score_silver(&wide, &got, false).0;
        for (answer, metric) in [(PINS, "pinouts"), (PACKAGE, "package"), (PITCH, "pitch")] {
            // Told the package, an extractor repeats the label.
            if run == Run::Package && answer != PINS {
                continue;
            }
            let name = format!("{metric}.precision");
            let (Some(j), Some((spelled, 1)), Some((right, 1))) =
                (got.judged.get(answer), tally.get(&name), widened.get(&name))
            else {
                continue;
            };
            // A power package has as many leads as the library counts with or without the one that is cut
            // off or the tab: `TO-252-2` and `TO-252-3` are one body.
            let tabbed = answer == PACKAGE && {
                let got = got.values.iter().find(|v| v.property == PACKAGE);
                let got = got.and_then(|v| v.value.as_text()).and_then(parsed);
                let want = s.package.as_deref().and_then(parsed);
                want.zip(got).is_some_and(|(a, b)| {
                    a.family == b.family && ["TO-252", "TO-263", "SOT-223"].contains(&a.family.as_str())
                })
            };
            let example = Example {
                id: s.id.clone(),
                maker: case.doc.manufacturer.clone(),
                run,
                facts: j.facts.clone(),
                right: *right == 1 || tabbed,
                spelled: *spelled == 1,
            };
            out.push((answer, example));
        }
    }
    out
}

/// Solves `a x = b` for a symmetric positive definite `a`.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for i in 0..n {
        for k in i + 1..n {
            let f = a[k][i] / a[i][i];
            let (upper, lower) = a.split_at_mut(k);
            for (x, y) in lower[0][i..].iter_mut().zip(&upper[i][i..]) {
                *x -= f * y;
            }
            b[k] -= f * b[i];
        }
    }
    for i in (0..n).rev() {
        let known: f64 = (i + 1..n).map(|k| a[i][k] * b[k]).sum();
        b[i] = (b[i] - known) / a[i][i];
    }
    b
}

/// Logistic regression by Newton's method; the runs of one document share its weight of one.
pub fn fit(examples: &[&Example]) -> Model {
    let names: Vec<&String> = examples
        .iter()
        .flat_map(|e| e.facts.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut runs: BTreeMap<&str, f64> = BTreeMap::new();
    for e in examples {
        *runs.entry(&e.id).or_default() += 1.0;
    }
    let rows: Vec<(Vec<f64>, f64, f64)> = examples
        .iter()
        .map(|e| {
            let mut x = vec![1.0];
            x.extend(
                names
                    .iter()
                    .map(|n| f64::from(e.facts.get(*n).copied().unwrap_or(0.0))),
            );
            (x, f64::from(u8::from(e.right)), 1.0 / runs[e.id.as_str()])
        })
        .collect();
    let d = names.len() + 1;
    let mut w = vec![0.0; d];
    for _ in 0..30 {
        let mut hessian = vec![vec![0.0; d]; d];
        let mut gradient = vec![0.0; d];
        for i in 0..d {
            // The bias is hardly held back.
            let pull = if i == 0 { 1e-3 } else { RIDGE };
            hessian[i][i] = pull;
            gradient[i] = -pull * w[i];
        }
        for (x, y, weight) in &rows {
            let z: f64 = x.iter().zip(&w).map(|(a, b)| a * b).sum();
            let p = 1.0 / (1.0 + (-z).exp());
            for i in 0..d {
                gradient[i] += weight * (y - p) * x[i];
                for j in 0..d {
                    hessian[i][j] += weight * p * (1.0 - p) * x[i] * x[j];
                }
            }
        }
        let step = solve(hessian, gradient);
        for (a, b) in w.iter_mut().zip(&step) {
            *a += b;
        }
        if step.iter().all(|s| s.abs() < 1e-6) {
            break;
        }
    }
    let round = |x: f64| (x * 100.0).round() / 100.0;
    Model {
        threshold: 0.0,
        bias: round(w[0]),
        weights: names
            .into_iter()
            .zip(&w[1..])
            .filter(|(_, w)| w.abs() >= SMALL)
            .map(|(n, w)| (n.clone(), round(*w)))
            .collect(),
    }
}

/// Manufacturers dealt out so that the folds hold about as many documents each.
fn folds(examples: &[Example]) -> BTreeMap<String, usize> {
    let mut makers: BTreeMap<&str, usize> = BTreeMap::new();
    for e in examples {
        *makers.entry(&e.maker).or_default() += 1;
    }
    let mut makers: Vec<(&str, usize)> = makers.into_iter().collect();
    makers.sort_by_key(|(m, n)| (std::cmp::Reverse(*n), stable(m)));
    let mut load = [0; FOLDS];
    let mut out = BTreeMap::new();
    for (m, n) in makers {
        let at = (0..FOLDS).min_by_key(|&i| load[i]).unwrap_or(0);
        load[at] += n;
        out.insert(m.to_owned(), at);
    }
    out
}

pub struct Fitted {
    pub model: Model,
    /// Every example with the probability of the model that did not see its manufacturer.
    pub unseen: Vec<(f64, Example)>,
    /// Whether a threshold gives [`WANTED`].
    pub reached: bool,
}

/// The least threshold above which `wanted` of the answers are right, in each run, if there is one.
fn threshold(unseen: &[(f64, Example)], wanted: f64) -> Option<f64> {
    let good = |t: f64| {
        RUNS.iter().all(|run| {
            let all: Vec<&(f64, Example)> = unseen.iter().filter(|(_, e)| e.run == *run).collect();
            let above: Vec<bool> = all
                .iter()
                .filter(|(p, _)| *p >= t)
                .map(|(_, e)| e.right)
                .collect();
            let right = above.iter().filter(|r| **r).count();
            // A share of a handful says nothing.
            all.is_empty() || 4 * above.len() >= all.len() && right as f64 >= wanted * above.len() as f64
        })
    };
    (0..100).map(|i| f64::from(i) / 100.0).find(|t| good(*t))
}

pub fn calibrate(examples: &[Example]) -> Fitted {
    let fold = folds(examples);
    let mut unseen = Vec::new();
    for k in 0..FOLDS {
        let (out, seen): (Vec<&Example>, Vec<&Example>) = examples.iter().partition(|e| fold[&e.maker] == k);
        if out.is_empty() || seen.is_empty() {
            continue;
        }
        let m = fit(&seen);
        unseen.extend(
            out.into_iter()
                .map(|e| (f64::from(m.judge(e.facts.clone()).confidence), e.clone())),
        );
    }
    let mut model = fit(&examples.iter().collect::<Vec<_>>());
    let reached = threshold(&unseen, WANTED);
    model.threshold = reached.unwrap_or(FALLBACK) as f32;
    Fitted {
        model,
        unseen,
        reached: reached.is_some(),
    }
}

/// The calibration curve and what the threshold costs, as Markdown.
pub fn describe(answer: &str, f: &Fitted) -> String {
    let mut s =
        format!("### {answer}\n\n| Confidence | Answers | Mean confidence | Right |\n|---|---|---|---|\n");
    let edges = [0.0, 0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 1.01];
    for w in edges.windows(2) {
        let bin: Vec<&(f64, Example)> = f
            .unseen
            .iter()
            .filter(|(p, _)| (w[0]..w[1]).contains(p))
            .collect();
        if bin.is_empty() {
            continue;
        }
        let n = bin.len() as f64;
        s.push_str(&format!(
            "| {:.2} to {:.2} | {} | {:.0} % | {:.0} % |\n",
            w[0],
            w[1].min(1.0),
            bin.len(),
            100.0 * bin.iter().map(|b| b.0).sum::<f64>() / n,
            100.0 * bin.iter().filter(|b| b.1.right).count() as f64 / n
        ));
    }
    let n = f.unseen.len().max(1) as f64;
    let y = |e: &Example| f64::from(u8::from(e.right));
    let brier = f.unseen.iter().map(|(p, e)| (p - y(e)).powi(2)).sum::<f64>() / n;
    let mean = f.unseen.iter().map(|(_, e)| y(e)).sum::<f64>() / n;
    s.push_str(&format!(
        "\nBrier score {brier:.3} against {:.3} for one confidence for all. Threshold {:.2}:\n\n",
        mean * (1.0 - mean),
        f.model.threshold
    ));
    if !f.reached {
        s.push_str(&format!(
            "No threshold that keeps a quarter of the answers makes {:.0} % of them right in every run.\n\n",
            100.0 * WANTED
        ));
    }
    s.push_str("| Told | Answers | Right | Stand | Right of those that stand | Of these by the label's word | Right answers sent to review |\n|---|---|---|---|---|---|---|\n");
    for run in RUNS {
        let all: Vec<&(f64, Example)> = f.unseen.iter().filter(|(_, e)| e.run == run).collect();
        if all.is_empty() {
            continue;
        }
        let t = f64::from(f.model.threshold);
        let share = |k: usize, n: usize| format!("{:.1} % ({k}/{n})", 100.0 * k as f64 / n.max(1) as f64);
        let right = all.iter().filter(|x| x.1.right).count();
        let stand: Vec<_> = all.iter().filter(|x| x.0 >= t).collect();
        let good = stand.iter().filter(|x| x.1.right).count();
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            run.name(),
            all.len(),
            share(right, all.len()),
            stand.len(),
            share(good, stand.len()),
            share(stand.iter().filter(|x| x.1.spelled).count(), stand.len()),
            share(right - good, right)
        ));
    }
    s
}

pub fn write(models: &Models) -> Result<String, String> {
    let body = toml::to_string(models).map_err(|e| e.to_string())?;
    Ok(format!(
        "# How much each checked fact of an answer is worth, in log odds; the confidence is the logistic function of\n\
         # the bias and the facts' sum. Below the threshold an answer is a proposal for review. Written by\n\
         # `zs-eval calibrate --write` from the dev set; what the facts mean: crates/parts/zs-extract/src/pins.rs (`facts`)\n\
         # and package.rs. How well it holds: data/eval/CALIBRATION.md.\n\n{body}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(i: usize, fact: f32, right: bool) -> Example {
        Example {
            id: format!("p{i}"),
            maker: format!("m{}", i % 7),
            run: Run::Count,
            facts: [("sound".to_owned(), fact)].into_iter().collect(),
            right,
            spelled: right,
        }
    }

    #[test]
    fn a_fact_that_goes_with_right_answers_gets_their_share() {
        // Right in 9 of 10 with the fact, in 3 of 10 without it.
        let all: Vec<Example> = (0..400)
            .map(|i| {
                let with = i % 2 == 0;
                let k = (i / 2) % 10;
                example(i, f32::from(u8::from(with)), if with { k < 9 } else { k < 3 })
            })
            .collect();
        let f = calibrate(&all);
        let p = |x| {
            f.model
                .judge([("sound".to_owned(), x)].into_iter().collect())
                .confidence
        };
        assert!((p(1.0) - 0.9).abs() < 0.03 && (p(0.0) - 0.3).abs() < 0.04);
        assert_eq!(f.unseen.len(), 400);
        assert!((0.25..0.93).contains(&f.model.threshold), "{}", f.model.threshold);
    }

    #[test]
    fn a_manufacturer_is_never_on_both_sides() {
        let all: Vec<Example> = (0..50).map(|i| example(i, 0.0, true)).collect();
        assert_eq!(folds(&all).len(), 7);
    }
}
