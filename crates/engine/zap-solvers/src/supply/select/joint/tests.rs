use std::cell::Cell;

use zap_base::diag::{Code, Span};
use zap_base::units::Dim;
use zap_model::field::ValueSet;

use super::super::demand::own_fields;
use super::super::{Greedy, LineCandidate, Narrowed, Pin, Resolved, Verifier, resolve};
use super::*;
use crate::parts::select::{Kind, select as fitting};
use crate::parts::{Catalog, Requirement};
use crate::supply::snapshot::Snapshot;
use crate::supply::snapshot::tests::offer;

/// `v_in` over two resistors has to come to `want` between them.
struct Divider {
    reads: Vec<(String, String)>,
    v_in: f64,
    want: (f64, f64),
    judged: Cell<usize>,
}

fn divider(v_in: f64, want: (f64, f64)) -> Divider {
    let read = |item: &str| (item.to_owned(), "value".to_owned());
    Divider {
        reads: vec![read("top"), read("bottom")],
        v_in,
        want,
        judged: Cell::new(0),
    }
}

impl Divider {
    fn output(&self, sets: &[Limits]) -> (f64, f64) {
        let at = |top: f64, bottom: f64| self.v_in / (1.0 + top / bottom);
        (
            at(high(&sets[0]), low(&sets[1])),
            at(low(&sets[0]), high(&sets[1])),
        )
    }
}

impl Relation for Divider {
    fn reads(&self) -> &[(String, String)] {
        &self.reads
    }
    fn judge(&self, sets: &[Limits], is_wide: bool) -> Judged {
        self.judged.set(self.judged.get() + 1);
        let ((lo, hi), want) = (self.output(sets), self.want);
        let (middle, half) = ((want.0 + want.1) / 2.0, (want.1 - want.0) / 2.0);
        let (miss, off) = match is_wide {
            true => (
                (lo - want.1).max(want.0 - hi),
                (lo - middle).max(middle - hi).max(0.0),
            ),
            false => ((hi - want.1).max(want.0 - lo), ((lo + hi) / 2.0 - middle).abs()),
        };
        Judged {
            holds: match (want.0 <= lo && hi <= want.1, hi < want.0 || want.1 < lo) {
                (true, _) => Some(true),
                (_, true) => Some(false),
                _ => None,
            },
            miss: (miss / want.1).max(0.0),
            off: off / half,
        }
    }
    fn width(&self) -> Option<f64> {
        Some((self.want.1 - self.want.0) / 2.0 / self.want.1)
    }
    fn told(&self, sets: &[Limits]) -> String {
        let (lo, hi) = self.output(sets);
        format!("it comes to {lo:.3} .. {hi:.3}")
    }
    fn fault(&self, message: String) -> Diagnostic {
        Diagnostic::error(Code("assert.failed"), Span::DETACHED, message)
    }
    fn key(&self) -> String {
        format!("{} {:?}", self.v_in, self.want)
    }
}

/// Checks nothing but the relations.
struct Only(Vec<Box<dyn Relation>>);

impl Verifier for Only {
    fn verify(&self, _: &[Narrowed]) -> Vec<Diagnostic> {
        Vec::new()
    }
    fn relations(&self) -> &[Box<dyn Relation>] {
        &self.0
    }
}

fn only(v_in: f64, want: (f64, f64)) -> Only {
    Only(vec![Box::new(divider(v_in, want))])
}

/// The resistors of the families from `lo` to `hi`.
fn resistors(lo: i64, hi: i64) -> Vec<LineCandidate> {
    let value = ValueSet::quantity(Dim::RESISTANCE, Limits::new(lo, hi));
    let req = Requirement::new(Kind::Resistor)
        .field("value", value)
        .package("Chip(I0402)");
    let found = fitting(&Catalog::standard(), &req).matches;
    let of = found.iter().map(|c| LineCandidate {
        part: c.part.clone(),
        family: c.family.clone(),
        package: c.package.clone(),
        fields: own_fields(c),
        scores: BTreeMap::new(),
        component: String::new(),
    });
    of.collect()
}

fn line(path: &str, candidates: Vec<LineCandidate>) -> Line {
    Line {
        path: path.to_owned(),
        def: "std::passive::Resistor".to_owned(),
        boards: 10,
        candidates,
        draw: None,
        pinned: None,
        earlier: None,
        placed: None,
        excluded: Default::default(),
        note: String::new(),
        considered: 0,
        ruled_out: BTreeMap::new(),
    }
}

fn demand(candidates: &[LineCandidate]) -> Demand {
    Demand {
        lines: vec![
            line("bottom", candidates.to_vec()),
            line("top", candidates.to_vec()),
        ],
    }
}

fn solved(demand: Demand, supply: &Supply, verifier: &Only) -> Resolved {
    let profile = Profile::default();
    resolve(demand, &Greedy::default(), supply, &profile, Some(verifier))
}

fn candidates(resolved: &Resolved) -> [usize; 2] {
    ["top", "bottom"].map(|path| {
        let line = resolved.assignment.line(path).expect("a line");
        line.choice.as_ref().expect("a part").candidate
    })
}

fn values(all: &[LineCandidate], [top, bottom]: [usize; 2]) -> [Limits; 2] {
    [top, bottom].map(|c| all[c].fields["value"].hull().expect("a range"))
}

/// Every part has a price of its own, some none at all.
fn market(all: &[LineCandidate]) -> Supply {
    let mut snapshot = Snapshot::new("2026-12-16");
    for (i, c) in all.iter().enumerate().filter(|(i, _)| i % 7 != 3) {
        let price = format!("0.{:03}", 1 + i * 37 % 400);
        let of = offer(
            "JLCPCB",
            &format!("C{i}"),
            &c.part.manufacturer,
            &c.part.mpn,
            5000,
            &[(1, &price)],
        );
        snapshot.insert(&c.part.mpn, vec![of]);
    }
    Supply::flat(Some(("supply/2026-12-16.json".to_owned(), snapshot)))
}

#[test]
fn a_divider_for_one_percent_gets_the_pair_a_full_search_finds() {
    let mut all = resistors(9_000, 48_000);
    // Few enough to buy the whole design with every pair of them.
    let mut i = 0;
    all.retain(|_| {
        i += 1;
        i % 6 == 0
    });
    assert!(all.len() > 30, "{} parts", all.len());
    let supply = market(&all);
    let profile = Profile::default();
    for (v_in, v_out) in [(5.0, 3.3), (3.3, 1.65), (12.0, 2.5), (5.0, 1.8)] {
        let want = (v_out * 0.99, v_out * 1.01);
        let relation = divider(v_in, want);
        let mut best: Option<i64> = None;
        for top in 0..all.len() {
            for bottom in 0..all.len() {
                let sets = values(&all, [top, bottom]);
                if relation.judge(&sets, false).holds != Some(true) {
                    continue;
                }
                let pair = Demand {
                    lines: vec![
                        line("bottom", vec![all[bottom].clone()]),
                        line("top", vec![all[top].clone()]),
                    ],
                };
                let input = SelectInput {
                    demand: &pair,
                    supply: &supply,
                    profile: &profile,
                };
                let total = Greedy::default().select(&input).total.total();
                let total = round_f64_to_i64(total * 1000.0).expect("a cost");
                best = Some(best.map_or(total, |b| b.min(total)));
            }
        }
        let resolved = solved(demand(&all), &supply, &only(v_in, want));
        let total = resolved.assignment.total.total();
        let total = round_f64_to_i64(total * 1000.0);
        match best {
            Some(best) => {
                assert_eq!(total, Some(best), "{v_in} V to {v_out} V");
                assert!(resolved.broken.is_empty());
                let sets = values(&all, candidates(&resolved));
                assert_eq!(relation.judge(&sets, false).holds, Some(true));
            }
            None => assert_eq!(resolved.broken.len(), 2),
        }
    }
}

#[test]
fn at_one_price_the_pair_nearest_to_the_middle_wins() {
    let all = resistors(1_000, 100_000);
    let want = (3.3 * 0.99, 3.3 * 1.01);
    let relation = divider(5.0, want);
    let mut best = f64::INFINITY;
    for top in 0..all.len() {
        for bottom in 0..all.len() {
            let judged = relation.judge(&values(&all, [top, bottom]), false);
            if judged.holds == Some(true) {
                best = best.min(judged.off);
            }
        }
    }
    let of_all = relation.judged.get();
    let resolved = solved(demand(&all), &Supply::flat(None), &only(5.0, want));
    let sets = values(&all, candidates(&resolved));
    let off = relation.judge(&sets, false).off;
    assert!((off - best).abs() < 1e-9, "{off} against {best}");
    assert!(of_all > 300_000, "{of_all} pairs");
}

#[test]
fn without_a_pair_the_nearest_is_named_with_its_miss() {
    let all: Vec<LineCandidate> = resistors(9_000, 48_000);
    let want = (3.3 * 0.9995, 3.3 * 1.0005);
    let relation = divider(5.0, want);
    let mut nearest = f64::INFINITY;
    for top in 0..all.len() {
        for bottom in 0..all.len() {
            let judged = relation.judge(&values(&all, [top, bottom]), false);
            assert_ne!(judged.holds, Some(true));
            nearest = nearest.min(judged.miss);
        }
    }
    let resolved = solved(demand(&all), &Supply::flat(None), &only(5.0, want));
    let chosen = candidates(&resolved);
    let miss = relation.judge(&values(&all, chosen), false).miss;
    assert!((miss - nearest).abs() < 1e-12, "{miss} against {nearest}");
    let told = &resolved.broken["top"][0].message;
    for part in [
        all[chosen[0]].part.mpn.as_str(),
        all[chosen[1]].part.mpn.as_str(),
        "no parts that can be had hold this together",
        "it comes to",
        "% off",
    ] {
        assert!(told.contains(part), "`{part}` in: {told}");
    }
    assert_eq!(resolved.broken["bottom"], resolved.broken["top"]);
}

#[test]
fn a_pair_that_still_fits_stays_and_else_one_part_changes() {
    let all = resistors(9_000, 48_000);
    let supply = market(&all);
    let first = solved(demand(&all), &supply, &only(5.0, (3.2, 3.4)));
    let [top, bottom] = candidates(&first);
    let had = |c: usize| Pin {
        candidate: c,
        mpn: all[c].part.mpn.clone(),
        offer: None,
        own: BTreeMap::new(),
    };
    let again = |want: (f64, f64)| {
        let mut demand = demand(&all);
        for (line, c) in demand.lines.iter_mut().zip([bottom, top]) {
            line.earlier = Some(had(c));
        }
        solved(demand, &supply, &only(5.0, want))
    };
    assert_eq!(candidates(&again((3.0, 3.5))), [top, bottom]);
    let moved = candidates(&again((2.9, 3.1)));
    let same = usize::from(moved[0] == top) + usize::from(moved[1] == bottom);
    assert_eq!(same, 1, "{moved:?} after {:?}", [top, bottom]);

    // A part that may not change is kept, and the other one follows.
    let mut fixed = demand(&all);
    fixed.lines[0].pinned = Some(had(bottom));
    let resolved = solved(fixed, &supply, &only(5.0, (2.4, 2.6)));
    assert_eq!(candidates(&resolved)[1], bottom);
    assert!(resolved.broken.is_empty());
}

#[test]
fn a_search_that_is_cut_short_says_so() {
    let all = resistors(1_000, 100_000);
    let demand = demand(&all);
    let supply = Supply::flat(None);
    let input = SelectInput {
        demand: &demand,
        supply: &supply,
        profile: &Profile::default(),
    };
    let relation = divider(5.0, (3.2, 3.4));
    let relations: [&dyn Relation; 1] = [&relation];
    let group = Group::new(&input, &Greedy::default(), &[0, 1], &relations, &[0, 1]);
    let (whole, cut) = group.best(MAX_STEPS);
    assert!(whole.is_some() && !cut);
    let (_, cut) = group.best(10);
    assert!(cut);
    // The bound is never near for a pair.
    relation.judged.set(0);
    let _ = group.best(MAX_STEPS);
    assert!(
        relation.judged.get() < MAX_STEPS / 4,
        "{} steps",
        relation.judged.get()
    );
}
