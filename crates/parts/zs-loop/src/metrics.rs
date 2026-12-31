use crate::{KINDS, all_parts};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use zs_derive::Answer;
use zs_engine::Engine;
use zs_engine::reports::{ConflictReport, FootprintReport};
use zs_engine::view::PublishReport;
use zs_identity::mpn_key;

type Counts = BTreeMap<String, usize>;

/// One answer without hashes and versions: a new rule version with the same outcome is no difference.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub answer: String,
    /// The rule that answered, empty for `pending` and `impossible`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub route: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartMetrics {
    /// Whether a distributor lists it; the others are numbers a library or a second document confirmed.
    pub listed: bool,
    pub answers: BTreeMap<String, Answered>,
    /// Library to the status of the generated footprint against it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agreement: BTreeMap<String, String>,
    /// Properties with an open conflict.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub max_offset_mm: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Agreement {
    pub parts: usize,
    pub generated: usize,
    pub libraries: BTreeMap<String, Tally>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mirror {
    pub parts: usize,
    pub artifacts: usize,
    pub refused: usize,
}

/// What one run of the loop found. Everything but `timings` depends only on the code and the answers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// Kind, answer, route, count.
    pub answers: BTreeMap<String, BTreeMap<String, Counts>>,
    /// Open conflicts per property.
    pub conflicts: Counts,
    /// Generated footprints against the libraries, per package.
    pub agreement: BTreeMap<String, Agreement>,
    pub mirror: Mirror,
    pub identities: Counts,
    pub claims: Counts,
    /// Numbers only datasheets name, by verdict, and `promoted.<reason>` for those that became parts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mentions: Counts,
    pub verification: Counts,
    /// Names more than one identity carries; the comparison sees the worst answers of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_names: Vec<String>,
    /// By manufacturer and part number, because internal ids are not stable across versions.
    pub parts: BTreeMap<String, PartMetrics>,
    /// Seconds per stage.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub timings: BTreeMap<String, f64>,
}

/// How good an answer is; higher is better.
pub(crate) fn rank(answer: &str) -> u8 {
    match answer {
        "ready" => 3,
        "degraded" => 2,
        "pending" => 1,
        _ => 0,
    }
}

fn answered(a: Option<Answer>) -> Answered {
    let Some(a) = a else {
        return Answered {
            answer: "none".into(),
            route: String::new(),
        };
    };
    let route = match &a {
        Answer::Ready { route, .. } | Answer::Degraded { route, .. } => {
            route.split('@').next().unwrap_or(route).to_owned()
        }
        _ => String::new(),
    };
    Answered {
        answer: a.name().into(),
        route,
    }
}

fn status<T: Serialize>(s: &T) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_lowercase))
        .unwrap_or_default()
}

fn differing(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let at = |m: &serde_json::Map<String, Value>| m.get(k).cloned().unwrap_or_default();
                differing(&format!("{path}/{k}"), &at(x), &at(y), out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} → {b}")),
        _ => {}
    }
}
impl Metrics {
    /// Without what differs between two runs of the same code: the form that is committed and compared.
    /// Where two runs differ, as paths into the JSON, timings aside.
    pub fn differences(&self, other: &Metrics) -> Vec<String> {
        let json = |m: &Metrics| serde_json::to_value(m.without_timings()).unwrap_or_default();
        let mut out = Vec::new();
        differing("", &json(self), &json(other), &mut out);
        out
    }
    pub fn without_timings(&self) -> Metrics {
        Metrics {
            timings: BTreeMap::new(),
            ..self.clone()
        }
    }

    pub(crate) fn collect(
        &mut self,
        engine: &Engine,
        footprints: &FootprintReport,
        conflicts: &ConflictReport,
        published: &PublishReport,
    ) {
        let mut names = HashMap::new();
        for hit in engine.search(&all_parts()) {
            let name = mpn_key(&hit.manufacturer, &hit.mpn).value;
            let mut part = PartMetrics {
                listed: !hit.orderables.is_empty(),
                ..Default::default()
            };
            for kind in KINDS {
                let a = answered(engine.cached(&hit.id, kind));
                *self
                    .answers
                    .entry(kind.name().into())
                    .or_default()
                    .entry(a.answer.clone())
                    .or_default()
                    .entry(a.route.clone())
                    .or_default() += 1;
                part.answers.insert(kind.name().into(), a);
            }
            names.insert(hit.id, name.clone());
            match self.parts.get_mut(&name) {
                None => {
                    self.parts.insert(name, part);
                }
                Some(known) => {
                    known.listed |= part.listed;
                    for (kind, a) in part.answers {
                        let old = known.answers.entry(kind).or_insert_with(|| a.clone());
                        if (rank(&a.answer), &a.route) < (rank(&old.answer), &old.route) {
                            *old = a;
                        }
                    }
                    self.shared_names.push(name);
                }
            }
        }
        self.shared_names.sort();
        self.shared_names.dedup();

        for row in &footprints.rows {
            let Some(part) = names.get(&row.part).and_then(|n| self.parts.get_mut(n)) else {
                continue;
            };
            for (library, check) in [("kicad", &row.kicad), ("librepcb", &row.librepcb)] {
                if let Some(c) = check {
                    part.agreement.insert(library.into(), status(&c.status));
                }
            }
        }
        for p in &footprints.by_package {
            let tally = |t: &zs_engine::reports::Tally| Tally {
                pass: t.pass,
                warn: t.warn,
                fail: t.fail,
                // Micrometres are finer than any fab; beyond them only float noise is left.
                max_offset_mm: (t.max_offset * 1000.0).round() / 1000.0,
            };
            self.agreement.insert(
                p.package.clone(),
                Agreement {
                    parts: p.parts,
                    generated: p.generated,
                    libraries: [
                        ("kicad".to_owned(), tally(&p.kicad)),
                        ("librepcb".to_owned(), tally(&p.librepcb)),
                    ]
                    .into(),
                },
            );
        }

        self.conflicts = conflicts.by_property.iter().cloned().collect();
        for c in &conflicts.conflicts {
            if let Some(part) = names.get(&c.subject).and_then(|n| self.parts.get_mut(n)) {
                part.conflicts.push(c.property.clone());
                part.conflicts.sort();
                part.conflicts.dedup();
            }
        }

        self.mirror = Mirror {
            parts: published.parts,
            artifacts: published.artifacts,
            refused: published.refused.len(),
        };
        let stats = engine.stats();
        self.identities = stats.identities.into_iter().collect();
        let m = &stats.mentions;
        self.mentions = [
            ("plausible", m.plausible),
            ("not_a_part", m.not_a_part),
            ("rejected", m.rejected),
        ]
        .map(|(k, n)| (k.to_owned(), n))
        .into();
        let promoted = stats.promoted.into_iter();
        self.mentions
            .extend(promoted.map(|(by, n)| (format!("promoted.{by}"), n)));
        self.verification = stats.parts_by_verification.into_iter().collect();
        self.claims = engine.sources().into_iter().map(|s| (s.id, s.claims)).collect();
    }

    /// The numbers without the parts, for the terminal.
    pub fn summary(&self) -> String {
        let mut s = String::new();
        let counts = |c: &Counts| {
            c.iter()
                .map(|(k, n)| format!("{k} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        for (kind, answers) in &self.answers {
            let list: Vec<String> = answers
                .iter()
                .map(|(a, routes)| format!("{a} {}", routes.values().sum::<usize>()))
                .collect();
            s.push_str(&format!("{kind}: {}\n", list.join(", ")));
        }
        s.push_str(&format!("open conflicts: {}\n", counts(&self.conflicts)));
        s.push_str(&format!("identities: {}\n", counts(&self.identities)));
        s.push_str(&format!("mentions: {}\n", counts(&self.mentions)));
        s.push_str(&format!("claims: {}\n", counts(&self.claims)));
        s.push_str(&format!(
            "mirror: {} parts, {} artifacts, {} refused\n",
            self.mirror.parts, self.mirror.artifacts, self.mirror.refused
        ));
        let slow: Vec<String> = self
            .timings
            .iter()
            .map(|(k, t)| format!("{k} {t:.1} s"))
            .collect();
        s.push_str(&format!("timings: {}\n", slow.join(", ")));
        s
    }
}
