//! What got worse between two runs, part by part. A finding has a stable id, so an intended change is
//! accepted by name and with a reason instead of by loosening the comparison.

use crate::metrics::{Metrics, rank};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

/// `data/loop/tolerances.toml`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub tolerance: Tolerance,
    /// Artifact kind to its routes, best first. An answer that moves to a later or to an unlisted route
    /// got worse although it is still `ready`: a library drawing hides that our generator gave up.
    pub routes: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tolerance {
    /// Fraction a count may drop.
    pub identities: f64,
    pub claims: f64,
    pub mirror: f64,
    /// Open conflicts a property may gain.
    pub conflicts: usize,
    /// How much the largest pad offset of a package may grow.
    pub offset_mm: f64,
}

/// One entry of `data/loop/accepted.toml`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accept {
    /// The id of a finding; `*` stands for any text.
    pub finding: String,
    pub reason: String,
    /// How many findings it may cover, so a wide pattern does not swallow the next accident.
    pub max: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accepted {
    #[serde(default)]
    pub accept: Vec<Accept>,
}

fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

impl Rules {
    pub fn load(path: &Path) -> Result<Rules, String> {
        load(path)
    }
}

impl Accepted {
    /// No file means nothing is accepted.
    pub fn load(path: &Path) -> Result<Accepted, String> {
        if !path.exists() {
            return Ok(Accepted::default());
        }
        let a: Accepted = load(path)?;
        match a.accept.iter().find(|a| a.reason.trim().is_empty()) {
            Some(a) => Err(format!(
                "{}: `{}` is accepted without a reason",
                path.display(),
                a.finding
            )),
            None => Ok(a),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Regression,
    Accepted,
    Improvement,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// `<what>:<where>`, such as `answer:symbol:ti/lm358dr`.
    pub id: String,
    pub text: String,
    pub verdict: Verdict,
    /// Why it is accepted.
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Comparison {
    pub findings: Vec<Finding>,
    /// Acceptances that cover nothing: the baseline moved on and they should go.
    pub unused: Vec<String>,
}

fn matches(pattern: &str, id: &str) -> bool {
    let mut pieces = pattern.split('*');
    let first = pieces.next().unwrap_or_default();
    let Some(mut rest) = id.strip_prefix(first) else {
        return false;
    };
    let Some(last) = pieces.next_back() else {
        return rest.is_empty();
    };
    for p in pieces {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

impl Comparison {
    fn add(&mut self, verdict: Verdict, id: String, text: String) {
        self.findings.push(Finding {
            id,
            text,
            verdict,
            reason: None,
        });
    }

    fn worse(&mut self, id: String, text: String) {
        self.add(Verdict::Regression, id, text);
    }

    fn better(&mut self, id: String, text: String) {
        self.add(Verdict::Improvement, id, text);
    }

    fn accept(&mut self, accepted: &Accepted) {
        for a in &accepted.accept {
            let mut left = a.max;
            let mut used = false;
            for f in &mut self.findings {
                if f.verdict == Verdict::Regression && left > 0 && matches(&a.finding, &f.id) {
                    f.verdict = Verdict::Accepted;
                    f.reason = Some(a.reason.clone());
                    left -= 1;
                    used = true;
                }
            }
            if !used {
                self.unused.push(a.finding.clone());
            }
        }
    }

    pub fn of(&self, v: Verdict) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(move |f| f.verdict == v)
    }

    pub fn failed(&self) -> bool {
        self.of(Verdict::Regression).next().is_some()
    }

    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for (v, title) in [
            (Verdict::Improvement, "Better"),
            (Verdict::Accepted, "Worse, accepted"),
            (Verdict::Regression, "WORSE"),
        ] {
            let n = self.of(v).count();
            if n == 0 {
                continue;
            }
            let _ = writeln!(s, "{title} ({n}):");
            for f in self.of(v) {
                let _ = write!(s, "  {}  {}", f.id, f.text);
                let _ = match &f.reason {
                    Some(r) => writeln!(s, "  [{r}]"),
                    None => writeln!(s),
                };
            }
        }
        for u in &self.unused {
            let _ = writeln!(s, "accepted.toml: `{u}` covers nothing, remove it");
        }
        if self.findings.is_empty() {
            s.push_str("No difference to the baseline.\n");
        }
        s
    }
}

fn agreement_rank(status: Option<&String>) -> u8 {
    match status.map(String::as_str) {
        Some("pass") => 3,
        Some("warn") => 2,
        Some("fail") => 1,
        _ => 0,
    }
}

pub fn compare(base: &Metrics, new: &Metrics, rules: &Rules, accepted: &Accepted) -> Comparison {
    let mut c = Comparison::default();
    parts(&mut c, base, new, rules);
    packages(&mut c, base, new, rules);
    conflicts(&mut c, base, new, rules);
    let t = &rules.tolerance;
    for (name, tolerance, old, new) in [
        ("identities", t.identities, &base.identities, &new.identities),
        ("claims", t.claims, &base.claims, &new.claims),
        ("mentions", t.identities, &base.mentions, &new.mentions),
    ] {
        for (key, old) in old {
            let new = new.get(key).copied().unwrap_or(0);
            count(&mut c, format!("{name}:{key}"), tolerance, *old, new);
        }
    }
    let (a, b) = (&base.mirror, &new.mirror);
    count(&mut c, "mirror:parts".into(), t.mirror, a.parts, b.parts);
    count(
        &mut c,
        "mirror:artifacts".into(),
        t.mirror,
        a.artifacts,
        b.artifacts,
    );
    c.accept(accepted);
    c
}

fn count(c: &mut Comparison, id: String, tolerance: f64, old: usize, new: usize) {
    let text = format!("{old} → {new}");
    if (new as f64) < old as f64 * (1.0 - tolerance) {
        c.worse(id, text);
    } else if new > old {
        c.better(id, text);
    }
}

fn parts(c: &mut Comparison, base: &Metrics, new: &Metrics, rules: &Rules) {
    let routes_of = |kind: &str| rules.routes.get(kind).map(Vec::as_slice).unwrap_or_default();
    for (name, old) in &base.parts {
        let Some(now) = new.parts.get(name) else {
            let class = if old.listed { "listed" } else { "unlisted" };
            c.worse(format!("gone:{class}:{name}"), "no such part any more".into());
            continue;
        };
        for (kind, was) in &old.answers {
            let is = now.answers.get(kind).cloned().unwrap_or_default();
            let text = format!("{} {} → {} {}", was.answer, was.route, is.answer, is.route);
            let place = |route: &str| {
                let list = routes_of(kind);
                list.iter().position(|r| r == route).unwrap_or(list.len())
            };
            match rank(&is.answer).cmp(&rank(&was.answer)) {
                std::cmp::Ordering::Less => c.worse(format!("answer:{kind}:{name}"), text),
                std::cmp::Ordering::Greater => c.better(format!("answer:{kind}:{name}"), text),
                std::cmp::Ordering::Equal if is.route == was.route => {}
                std::cmp::Ordering::Equal if place(&is.route) < place(&was.route) => {
                    c.better(format!("route:{kind}:{name}"), text);
                }
                std::cmp::Ordering::Equal => c.worse(format!("route:{kind}:{name}"), text),
            }
        }
        for library in ["kicad", "librepcb"] {
            let (was, is) = (old.agreement.get(library), now.agreement.get(library));
            // A first comparison that fails is news about the library, counted per package below.
            let Some(before) = was else { continue };
            let text = format!("{before} → {}", is.map_or("not compared", String::as_str));
            let id = format!("agreement:{library}:{name}");
            match agreement_rank(is).cmp(&agreement_rank(was)) {
                std::cmp::Ordering::Less => c.worse(id, text),
                std::cmp::Ordering::Greater => c.better(id, text),
                std::cmp::Ordering::Equal => {}
            }
        }
    }
    let added = new.parts.keys().filter(|k| !base.parts.contains_key(*k)).count();
    if added > 0 {
        c.better("parts:new".into(), format!("{added} parts more"));
    }
}

fn packages(c: &mut Comparison, base: &Metrics, new: &Metrics, rules: &Rules) {
    for (package, now) in &new.agreement {
        // A package under a new name has no history; its parts carry the comparison.
        let Some(old) = base.agreement.get(package) else {
            continue;
        };
        for (library, is) in &now.libraries {
            let Some(was) = old.libraries.get(library) else {
                continue;
            };
            if is.fail > was.fail {
                c.worse(
                    format!("package:{library}:{package}"),
                    format!("{} → {} footprints disagree", was.fail, is.fail),
                );
            }
            if is.max_offset_mm > was.max_offset_mm + rules.tolerance.offset_mm {
                c.worse(
                    format!("offset:{library}:{package}"),
                    format!(
                        "largest pad offset {} → {} mm",
                        was.max_offset_mm, is.max_offset_mm
                    ),
                );
            }
        }
    }
}

fn conflicts(c: &mut Comparison, base: &Metrics, new: &Metrics, rules: &Rules) {
    // The total is comparable even when properties were renamed or split between the two runs.
    let (was, is) = (
        base.conflicts.values().sum::<usize>(),
        new.conflicts.values().sum::<usize>(),
    );
    let text = format!("{was} → {is} open");
    if is > was + rules.tolerance.conflicts {
        c.worse("conflicts-total".into(), text);
    } else if is < was {
        c.better("conflicts-total".into(), text);
    }
    let properties: std::collections::BTreeSet<&String> =
        base.conflicts.keys().chain(new.conflicts.keys()).collect();
    for p in properties {
        let was = base.conflicts.get(p).copied().unwrap_or(0);
        let is = new.conflicts.get(p).copied().unwrap_or(0);
        let id = format!("conflicts:{p}");
        if is > was + rules.tolerance.conflicts {
            let has = |m: &Metrics, name: &str| m.parts.get(name).is_some_and(|x| x.conflicts.contains(p));
            let names: Vec<&str> = new
                .parts
                .keys()
                .filter(|n| has(new, n) && !has(base, n))
                .map(String::as_str)
                .collect();
            let text = format!("{was} → {is} open");
            // One finding per part, so that `max` of an acceptance bounds the parts it covers.
            for n in &names {
                c.worse(format!("{id}:{n}"), text.clone());
            }
            if names.is_empty() {
                c.worse(id, text);
            }
        } else if is < was {
            c.better(id, format!("{was} → {is} open"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{Answered, PartMetrics};

    fn rules() -> Rules {
        toml::from_str(
            "[tolerance]\nidentities = 0.1\nclaims = 0.1\nmirror = 0.0\nconflicts = 0\noffset_mm = 0.005\n\
             [routes]\nfootprint = [\"generate.footprint\", \"import.kicad.footprint\"]\n",
        )
        .unwrap()
    }

    fn metrics(list: &[(&str, &str, &str)]) -> Metrics {
        let mut m = Metrics::default();
        for (name, answer, route) in list {
            let a = Answered {
                answer: (*answer).into(),
                route: (*route).into(),
            };
            m.parts.insert(
                (*name).into(),
                PartMetrics {
                    listed: true,
                    answers: [("footprint".to_owned(), a)].into(),
                    ..Default::default()
                },
            );
        }
        m
    }

    fn worse(c: &Comparison) -> Vec<&str> {
        c.of(Verdict::Regression).map(|f| f.id.as_str()).collect()
    }

    #[test]
    fn each_part_that_got_worse_or_disappeared_is_named() {
        let base = metrics(&[
            ("a/1", "ready", "generate.footprint"),
            ("a/2", "ready", "generate.footprint"),
            ("a/3", "ready", "generate.footprint"),
            ("a/4", "impossible", ""),
            ("a/5", "ready", "import.kicad.footprint"),
            ("a/6", "ready", "generate.footprint"),
        ]);
        let new = metrics(&[
            ("a/1", "impossible", ""),
            ("a/2", "ready", "import.kicad.footprint"),
            ("a/4", "ready", "generate.footprint"),
            ("a/5", "ready", "generate.footprint"),
            ("a/6", "ready", "a.new.route"),
        ]);
        let c = compare(&base, &new, &rules(), &Accepted::default());
        assert_eq!(
            worse(&c),
            [
                "answer:footprint:a/1",
                "route:footprint:a/2",
                "gone:listed:a/3",
                "route:footprint:a/6"
            ]
        );
        assert_eq!(c.of(Verdict::Improvement).count(), 2);
        let same = compare(&base, &base, &rules(), &Accepted::default());
        assert!(same.findings.is_empty());
    }

    #[test]
    fn acceptance_needs_a_match_and_covers_no_more_than_it_says() {
        let base = metrics(&[("a/1", "ready", ""), ("a/2", "ready", ""), ("b/1", "ready", "")]);
        let accept = |finding: &str, max| Accept {
            finding: finding.into(),
            reason: "ordering rows became mentions".into(),
            max,
        };
        let accepted = Accepted {
            accept: vec![accept("gone:*:a/*", 1), accept("gone:*:c/*", 1)],
        };
        let c = compare(&base, &Metrics::default(), &rules(), &accepted);
        assert_eq!(c.of(Verdict::Accepted).count(), 1);
        assert_eq!(worse(&c), ["gone:listed:a/2", "gone:listed:b/1"]);
        assert_eq!(c.unused, ["gone:*:c/*"]);
        assert!(c.failed());
    }

    #[test]
    fn counts_have_tolerances_and_conflicts_name_the_parts() {
        let mut base = metrics(&[("a/1", "ready", "")]);
        base.claims.insert("kicad".into(), 100);
        base.claims.insert("jlcpcb".into(), 100);
        let mut new = base.clone();
        new.claims.insert("kicad".into(), 91);
        new.claims.insert("jlcpcb".into(), 89);
        new.conflicts.insert("vin_max".into(), 1);
        new.parts.get_mut("a/1").unwrap().conflicts = vec!["vin_max".into()];
        let c = compare(&base, &new, &rules(), &Accepted::default());
        assert_eq!(
            worse(&c),
            ["conflicts-total", "conflicts:vin_max:a/1", "claims:jlcpcb"]
        );
    }

    #[test]
    fn patterns() {
        assert!(matches("a:*", "a:b"));
        assert!(matches("a:*:c", "a:b:c"));
        assert!(matches("*", ""));
        assert!(matches("a", "a"));
        assert!(!matches("a", "ab"));
        assert!(!matches("a*b*c", "ac"));
        assert!(!matches("ab*bc", "abc"));
    }
}
