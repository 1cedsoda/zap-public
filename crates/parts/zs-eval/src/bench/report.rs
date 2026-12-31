//! What the methods are worth: the main number with its interval, the fields, coverage against precision, and
//! what it took.

use super::client::Usage;
use super::config::Section;
use super::run::Outcome;
use super::score::{Count, Score, Verdict};
use crate::report::{percent, wilson};
use serde::Serialize;
use std::collections::BTreeMap;

/// Of what is delivered, at most this share may be wrong.
const MAX_WRONG: f64 = 0.02;
/// Without a single error among this many the upper end of the interval is just below [`MAX_WRONG`].
const ENOUGH: usize = 189;

pub struct Row {
    pub method: String,
    pub case: String,
    pub class: String,
    /// `Err`: not run, or it failed.
    pub result: Result<(Outcome, Option<Score>), String>,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Main {
    pub documents: usize,
    pub right: usize,
    pub wrong: usize,
    pub abstained: usize,
    /// Completely right documents delivered while at most 2 % of the delivered ones are wrong.
    pub main: usize,
    /// The confidence from which on is delivered to get there; `None` when no threshold does.
    pub threshold: Option<f64>,
    /// 95 %, of `main` over `documents`.
    pub interval: (f64, f64),
    /// Confidence, share delivered, share of the delivered that is right.
    pub curve: Vec<(f64, f64, f64)>,
}

/// A document without an answer of the method is one it did not deliver.
pub fn main_number(all: &[(Verdict, f64)]) -> Main {
    let n = all.len();
    let count = |v: Verdict| all.iter().filter(|x| x.0 == v).count();
    let mut m = Main {
        documents: n,
        right: count(Verdict::Right),
        wrong: count(Verdict::Wrong),
        abstained: count(Verdict::Abstained),
        ..Main::default()
    };
    let mut steps: Vec<f64> = all
        .iter()
        .filter(|x| x.0 != Verdict::Abstained)
        .map(|x| x.1)
        .collect();
    steps.sort_by(|a, b| b.total_cmp(a));
    steps.dedup();
    for t in steps {
        let given = |v: Verdict| all.iter().filter(|x| x.0 == v && x.1 >= t).count();
        let (right, wrong) = (given(Verdict::Right), given(Verdict::Wrong));
        let delivered = right + wrong;
        m.curve
            .push((t, delivered as f64 / n as f64, right as f64 / delivered as f64));
        if wrong as f64 <= MAX_WRONG * delivered as f64 && right > m.main {
            m.main = right;
            m.threshold = Some(t);
        }
    }
    m.interval = wilson(m.main, n);
    m
}

#[derive(Debug, Default, Serialize)]
pub struct Cost {
    pub calls: usize,
    pub repairs: usize,
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cached: u64,
    pub seconds: f64,
    /// In credits, of the calls whose provider names a price.
    pub credits: Option<f64>,
    /// Calls whose server did not say what they used.
    pub unknown: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct MethodReport {
    pub title: String,
    pub family: Option<String>,
    /// The labels were made by a model of the same family.
    pub labeller_family: bool,
    pub models: Vec<String>,
    pub scopes: BTreeMap<String, Main>,
    pub fields: BTreeMap<String, Count>,
    pub classes: BTreeMap<String, BTreeMap<String, Main>>,
    pub cost: Cost,
    pub not_scored: Vec<(String, String)>,
    pub misses: BTreeMap<String, Vec<String>>,
}

pub struct Named {
    pub title: String,
    pub family: Option<String>,
    pub labeller_family: bool,
}

pub fn build(
    rows: &[Row],
    scopes: &BTreeMap<String, Vec<Section>>,
    named: &BTreeMap<String, Named>,
) -> BTreeMap<String, MethodReport> {
    let mut out: BTreeMap<String, MethodReport> = BTreeMap::new();
    for (name, n) in named {
        let mine: Vec<&Row> = rows.iter().filter(|r| r.method == *name).collect();
        let r = out.entry(name.clone()).or_default();
        r.title.clone_from(&n.title);
        r.family.clone_from(&n.family);
        r.labeller_family = n.labeller_family;
        let mut verdicts: Vec<(&str, &Score)> = Vec::new();
        for row in &mine {
            match &row.result {
                Err(e) => r.not_scored.push((row.case.clone(), e.clone())),
                Ok((o, s)) => {
                    cost(&mut r.cost, o);
                    for c in &o.calls {
                        if !r.models.contains(&c.model) {
                            r.models.push(c.model.clone());
                        }
                    }
                    let Some(s) = s else {
                        r.not_scored.push((row.case.clone(), "no label file".into()));
                        continue;
                    };
                    for (k, c) in &s.counts {
                        *r.fields.entry(k.clone()).or_default() += *c;
                    }
                    if !s.misses.is_empty() {
                        r.misses.insert(row.case.clone(), s.misses.clone());
                    }
                    verdicts.push((&row.class, s));
                }
            }
        }
        for (scope, sections) in scopes {
            let of = |v: &[(&str, &Score)]| -> Vec<(Verdict, f64)> {
                v.iter().filter_map(|(_, s)| s.verdict(sections)).collect()
            };
            r.scopes.insert(scope.clone(), main_number(&of(&verdicts)));
            let mut classes: BTreeMap<&str, Vec<(&str, &Score)>> = BTreeMap::new();
            for v in &verdicts {
                classes.entry(v.0).or_default().push(*v);
            }
            for (class, v) in classes {
                r.classes
                    .entry(class.to_owned())
                    .or_default()
                    .insert(scope.clone(), main_number(&of(&v)));
            }
        }
    }
    out
}

fn cost(c: &mut Cost, o: &Outcome) {
    for call in &o.calls {
        c.calls += 1;
        c.repairs += usize::from(call.purpose == "repair");
        c.seconds += call.seconds;
        if let Some(x) = call.cost {
            *c.credits.get_or_insert(0.0) += x;
        }
        match call.usage {
            Some(Usage {
                input,
                output,
                reasoning,
                cached,
            }) => {
                c.input += input;
                c.output += output;
                c.reasoning += reasoning;
                c.cached += cached;
            }
            None => c.unknown += 1,
        }
    }
}

pub fn markdown(reports: &BTreeMap<String, MethodReport>, set: &str) -> String {
    let mut s = format!(
        "# Methods on `{set}`\n\nWritten by `zs-eval method`; how it is counted: `data/eval/README.md`.\n"
    );
    let n = reports
        .values()
        .flat_map(|r| r.scopes.values())
        .map(|m| m.documents)
        .max()
        .unwrap_or(0);
    s.push_str("\n## Main number\n\n");
    s.push_str("Documents delivered completely right while at most 2 % of the delivered ones are wrong, of all documents.\n");
    if n < ENOUGH {
        s.push_str(&format!(
            "**With {n} documents this proves nothing:** even without a single error it takes {ENOUGH} delivered documents to \
             show that no more than 2 % are wrong. The interval is that of the share; the threshold was chosen on the same documents, which \
             flatters it.\n"
        ));
    }
    s.push_str("\n| Method | Scope | Main number | 95 % interval | Right | Wrong | Abstained | Threshold |\n|---|---|---|---|---|---|---|---|\n");
    for (name, r) in reports {
        for (scope, m) in &r.scopes {
            s.push_str(&format!(
                "| {name}{} | {scope} | {} of {} | {:.0} to {:.0} % | {} | {} | {} | {} |\n",
                if r.labeller_family { " (1)" } else { "" },
                m.main,
                m.documents,
                100.0 * m.interval.0,
                100.0 * m.interval.1,
                m.right,
                m.wrong,
                m.abstained,
                m.threshold.map_or("none".into(), |t| format!("{t:.2}")),
            ));
        }
    }
    if reports.values().any(|r| r.labeller_family) {
        s.push_str("\n(1) A model of the same family made the labels or decided about them, which may favour the method.\n");
    }
    s.push_str("\n## Fields\n\nRight of what there is / right of what was answered.\n");
    for (name, r) in reports {
        s.push_str(&format!("\n### {name}: {}\n\n", r.title));
        if r.fields.is_empty() {
            s.push_str("Nothing scored.\n");
        } else {
            s.push_str("| Field | Right | Of all | Of answered |\n|---|---|---|---|\n");
        }
        for (field, c) in &r.fields {
            let share = |of: usize| {
                if of == 0 {
                    "-".to_owned()
                } else {
                    format!("{:.1} % ({of})", percent((c.right, of)))
                }
            };
            s.push_str(&format!(
                "| {field} | {} | {} | {} |\n",
                c.right,
                share(c.total),
                share(c.answered)
            ));
        }
        for (case, why) in &r.not_scored {
            s.push_str(&format!("\n- {case}: {why}"));
        }
        if !r.not_scored.is_empty() {
            s.push('\n');
        }
    }
    s.push_str("\n## Coverage against precision\n\nFrom the surest answer on: share delivered, share of it completely right.\n");
    for (name, r) in reports {
        for (scope, m) in r.scopes.iter().filter(|(_, m)| !m.curve.is_empty()) {
            let points: Vec<String> = m
                .curve
                .iter()
                .map(|(t, c, p)| format!("{t:.2}: {:.0} % / {:.0} %", 100.0 * c, 100.0 * p))
                .collect();
            s.push_str(&format!("\n- {name}, {scope}: {}", points.join("; ")));
        }
    }
    s.push_str("\n\n## Per class of part\n\nMain number, right, wrong, abstained.\n\n| Method | Class | Scope | Main | Right | Wrong | Abstained |\n|---|---|---|---|---|---|---|\n");
    for (name, r) in reports {
        for (class, scopes) in &r.classes {
            for (scope, m) in scopes {
                s.push_str(&format!(
                    "| {name} | {class} | {scope} | {} of {} | {} | {} | {} |\n",
                    m.main, m.documents, m.right, m.wrong, m.abstained
                ));
            }
        }
    }
    s.push_str(
        "\n## Cost\n\nPer document that has an answer. A combination counts the calls of its parts, also where they were \
         made only once for both.\n\n| Method | Model as answered | Calls | Repairs | Input tokens | of them cached | Output tokens \
         | of them reasoning | Seconds | Credits, where named |\n|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (name, r) in reports {
        let answered = r.scopes.values().map(|m| m.documents).max().unwrap_or(0)
            + r.not_scored.iter().filter(|x| x.1 == "no label file").count();
        let per = |x: u64| x / answered.max(1) as u64;
        let c = &r.cost;
        s.push_str(&format!(
            "| {name} | {} | {:.1} | {} | {}{} | {} | {} | {} | {:.1} | {} |\n",
            r.models.join(", "),
            c.calls as f64 / answered.max(1) as f64,
            c.repairs,
            per(c.input),
            if c.unknown > 0 { " (incomplete)" } else { "" },
            per(c.cached),
            per(c.output),
            per(c.reasoning),
            c.seconds / answered.max(1) as f64,
            c.credits
                .map_or("-".to_owned(), |x| format!("{:.4}", x / answered.max(1) as f64))
        ));
    }
    s
}
