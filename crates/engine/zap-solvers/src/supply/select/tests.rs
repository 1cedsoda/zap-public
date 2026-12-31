use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::parts::{PartId, Source};
use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::Decimal;
use zap_base::units::Dim;
use zap_model::field::{Score, ValueSet};

use super::change::{ChangeClass, classify};
use super::{
    Assignment, Demand, Greedy, Line, LineCandidate, Narrowed, Pin, Profile, SelectInput, Selector, Verifier,
    resolve,
};
use crate::supply::layers::Supply;
use crate::supply::lock::{LockedOffer, LockedPart, PartOrigin};
use crate::supply::snapshot::Snapshot;
use crate::supply::snapshot::tests::offer;

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

fn ohms(lo: &str, hi: &str) -> ValueSet {
    ValueSet::exact_between(Dim::RESISTANCE, d(lo), d(hi))
}

/// A 10 kΩ part `mpn` with the given tolerance range in `package`.
fn cand(mpn: &str, package: &str, lo: &str, hi: &str) -> LineCandidate {
    LineCandidate {
        part: PartId {
            manufacturer: "Yageo".to_owned(),
            mpn: mpn.to_owned(),
            datasheet: String::new(),
            source: Source::Unverified,
        },
        family: "Yageo RC".to_owned(),
        component: String::new(),
        package: package.to_owned(),
        fields: BTreeMap::from([("value".to_owned(), ohms(lo, hi))]),
        scores: BTreeMap::new(),
    }
}

fn one_pct(mpn: &str) -> LineCandidate {
    cand(mpn, "Chip(I0402)", "9900", "10100")
}

fn five_pct(mpn: &str) -> LineCandidate {
    cand(mpn, "Chip(I0402)", "9500", "10500")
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
        excluded: BTreeSet::new(),
        note: String::new(),
        considered: 0,
        ruled_out: BTreeMap::new(),
    }
}

fn demand(lines: Vec<Line>) -> Demand {
    Demand { lines }
}

/// Offers: (mpn, price, stock), one JLCPCB offer each.
fn snapshot(parts: &[(&str, &str, u64)]) -> Snapshot {
    let mut s = Snapshot::new("2026-12-16");
    for (i, (mpn, price, stock)) in parts.iter().enumerate() {
        s.insert(
            mpn,
            vec![offer(
                "JLCPCB",
                &format!("C{}", i + 1),
                "YAGEO",
                mpn,
                *stock,
                &[(1, price)],
            )],
        );
    }
    s
}

fn flat(snapshot: &Snapshot) -> Supply {
    let file = "supply/2026-12-16.json".to_owned();
    Supply::flat(Some((file, snapshot.clone())))
}

fn run(demand: &Demand, snapshot: &Snapshot, profile: &Profile) -> Assignment {
    Greedy::default().select(&SelectInput {
        demand,
        supply: &flat(snapshot),
        profile,
    })
}

fn chosen(a: &Assignment, path: &str) -> String {
    a.line(path)
        .and_then(|l| l.choice.as_ref())
        .map(|c| c.mpn.clone())
        .unwrap_or_default()
}

/// Two instances of part A on ten boards: `r1` from the shelf or the public library, `r2` from the shelf alone.
fn two_stages(on_shelf: u64, r1_has: u64) -> Assignment {
    use crate::supply::layers::{Draw, Layer, LayerName};
    let layer = |name: &str, sku: &str, price: &[(u64, &str)], stock: u64| {
        let mut snapshot = Snapshot::new("2026-12-16");
        snapshot.insert("A", vec![offer("JLCPCB", sku, "YAGEO", "A", stock, price)]);
        Layer {
            name: LayerName::parse(name),
            only: Vec::new(),
            file: String::new(),
            snapshot,
        }
    };
    let supply = Supply::layered(vec![
        layer("shelf/lab", "", &[], on_shelf),
        layer("jlcpcb", "C1", &[(1, "0.5")], 100_000),
    ]);
    let drawn = |path: &str, by: &str, layers: &[&str]| Line {
        draw: Some(Draw {
            by: by.to_owned(),
            layers: layers.iter().filter_map(|l| LayerName::parse(l)).collect(),
        }),
        ..line(path, vec![one_pct("A")])
    };
    let mut r1 = drawn("r1", "Jlcpcb", &["shelf/lab", "jlcpcb"]);
    if r1_has > 0 {
        r1.pinned = Some(Pin {
            candidate: 0,
            mpn: "A".to_owned(),
            offer: None,
            own: [("shelf/lab".to_owned(), r1_has)].into(),
        });
    }
    let demand = demand(vec![r1, drawn("r2", "InHouse", &["shelf/lab"])]);
    Greedy::default().select(&SelectInput {
        demand: &demand,
        supply: &supply,
        profile: &Profile::default(),
    })
}

fn pieces(a: &Assignment, path: &str) -> u64 {
    let choice = a.line(path).and_then(|l| l.choice.as_ref()).expect("choice");
    choice.own.iter().map(|t| t.quantity).sum()
}

#[test]
fn stages_divide_a_shelf_and_who_has_no_other_source_goes_first() {
    let a = two_stages(12, 0);
    assert_eq!((pieces(&a, "r1"), pieces(&a, "r2")), (2, 10));
    let reason = &a.line("r1").expect("r1").reason;
    assert!(reason.contains("2 of 10 from shelf/lab"), "{reason}");
    assert!(
        reason.contains("10 in shelf/lab are for other stages"),
        "{reason}"
    );
    assert!(reason.contains("each for 8 at"), "{reason}");
    let enough = two_stages(20, 0);
    assert_eq!((pieces(&enough, "r1"), pieces(&enough, "r2")), (10, 10));
}

#[test]
fn a_locked_line_keeps_its_pieces_even_where_another_split_is_cheaper() {
    let a = two_stages(12, 10);
    assert_eq!((pieces(&a, "r1"), pieces(&a, "r2")), (10, 2));
    // What it needs beyond them is up for all.
    let some = two_stages(12, 1);
    assert_eq!((pieces(&some, "r1"), pieces(&some, "r2")), (2, 10));
    // The shelf has fewer than the lock says.
    let fewer = two_stages(4, 10);
    assert_eq!((pieces(&fewer, "r1"), pieces(&fewer, "r2")), (4, 0));
}

#[test]
fn instances_share_a_part_when_the_saved_part_outweighs_the_price() {
    // r1 may take the cheaper 5 % part; r2 needs 1 %. One reel saves more than 10 × 0.001.
    let demand = demand(vec![
        line("r1", vec![one_pct("A"), five_pct("B")]),
        line("r2", vec![one_pct("A")]),
    ]);
    let snap = snapshot(&[("A", "0.002", 100_000), ("B", "0.001", 100_000)]);
    let profile = Profile::default();
    let a = run(&demand, &snap, &profile);
    assert_eq!(
        (chosen(&a, "r1"), chosen(&a, "r2")),
        ("A".to_owned(), "A".to_owned())
    );
    assert_eq!(a.purchases.len(), 1);
    assert_eq!(a.purchases[0].needed, 20);
    let r1 = a.line("r1").and_then(|l| l.choice.as_ref()).expect("r1");
    assert_eq!(r1.shared_with, ["r1", "r2"]);
    assert!(a.line("r1").expect("r1").reason.contains("shared with r2"));
    // Without a cost per distinct part each takes its cheapest.
    let free = Profile {
        distinct_part: 0.0,
        ..Profile::default()
    };
    let a = run(&demand, &snap, &free);
    assert_eq!(
        (chosen(&a, "r1"), chosen(&a, "r2")),
        ("B".to_owned(), "A".to_owned())
    );
    assert_eq!(a.purchases.len(), 2);
}

#[test]
fn group_moves_bring_a_whole_part_over() {
    // Both can take A or B; the start puts them on B (cheaper alone), but A has a price break the pair
    // reaches together.
    let demand = demand(vec![
        line("r1", vec![one_pct("A"), one_pct("B")]),
        line("r2", vec![one_pct("A"), one_pct("B")]),
    ]);
    let mut snap = Snapshot::new("2026-12-16");
    snap.insert(
        "A",
        vec![offer(
            "JLCPCB",
            "C1",
            "YAGEO",
            "A",
            100_000,
            &[(1, "0.01"), (20, "0.001")],
        )],
    );
    snap.insert(
        "B",
        vec![offer("JLCPCB", "C2", "YAGEO", "B", 100_000, &[(1, "0.005")])],
    );
    let a = run(&demand, &snap, &Profile::default());
    assert_eq!(
        (chosen(&a, "r1"), chosen(&a, "r2")),
        ("A".to_owned(), "A".to_owned())
    );
}

#[test]
fn preference_scores_trade_against_price() {
    let mut liked = one_pct("A");
    liked.scores.insert("value".to_owned(), Score::ONE);
    let mut disliked = one_pct("B");
    disliked.scores.insert("value".to_owned(), Score::ZERO);
    let demand = demand(vec![line("r1", vec![liked, disliked])]);
    let snap = snapshot(&[("A", "0.002", 100_000), ("B", "0.001", 100_000)]);
    // One point at 0.01 per board over 10 boards is 0.1, more than the 0.01 saved.
    let a = run(&demand, &snap, &Profile::default());
    assert_eq!(chosen(&a, "r1"), "A");
    assert!(a.line("r1").expect("r1").breakdown.prefer.abs() < 1e-12);
    let cheap = Profile {
        prefer: 0.0001,
        ..Profile::default()
    };
    let a = run(&demand, &snap, &cheap);
    assert_eq!(chosen(&a, "r1"), "B");
    assert!(a.line("r1").expect("r1").breakdown.prefer > 0.0);
}

#[test]
fn stock_availability_and_fees() {
    let demand = demand(vec![line("r1", vec![one_pct("A"), one_pct("B")])]);
    // A is cheaper but 5 in stock do not cover 10 boards.
    let snap = snapshot(&[("A", "0.001", 5), ("B", "0.002", 100_000)]);
    let a = run(&demand, &snap, &Profile::default());
    assert_eq!(chosen(&a, "r1"), "B");
    // A fee on extended parts outweighs the price difference.
    let mut snap = snapshot(&[("A", "0.001", 100_000), ("B", "0.002", 100_000)]);
    if let Some(offers) = snap.parts.get_mut("A") {
        offers[0]
            .attributes
            .insert("jlcpcb.library".to_owned(), "extended".to_owned());
    }
    let a = run(&demand, &snap, &Profile::default());
    assert_eq!(chosen(&a, "r1"), "A");
    let fees = Profile {
        fees: BTreeMap::from([("jlcpcb.library=extended".to_owned(), 3.0)]),
        ..Profile::default()
    };
    assert_eq!(chosen(&run(&demand, &snap, &fees), "r1"), "B");
    // So does a distributor that is not preferred.
    let elsewhere = Profile {
        distributors: vec!["LCSC".to_owned()],
        manufacturers: vec!["Murata".to_owned()],
        ..Profile::default()
    };
    let a = run(&demand, &snap, &elsewhere);
    assert!(a.total.policy > 0.0);
}

#[test]
fn locks_are_honoured_and_draw_others_to_them() {
    let mut r1 = line("r1", vec![one_pct("A"), one_pct("B")]);
    r1.pinned = Some(Pin {
        candidate: 1,
        mpn: "B".to_owned(),
        offer: None,
        own: BTreeMap::new(),
    });
    let demand = demand(vec![r1, line("r2", vec![one_pct("A"), one_pct("B")])]);
    let snap = snapshot(&[("A", "0.001", 100_000), ("B", "0.002", 100_000)]);
    let a = run(&demand, &snap, &Profile::default());
    assert_eq!(
        (chosen(&a, "r1"), chosen(&a, "r2")),
        ("B".to_owned(), "B".to_owned())
    );
    assert!(a.line("r1").expect("r1").reason.starts_with("kept from zap.lock"));
    // The locked line still ranks its alternates.
    assert_eq!(a.line("r1").expect("r1").alternates.len(), 1);
}

#[test]
fn alternates_share_the_package_and_are_ranked() {
    let demand = demand(vec![line(
        "r1",
        vec![
            one_pct("A"),
            one_pct("B"),
            one_pct("C"),
            cand("D", "Chip(I0603)", "9900", "10100"),
        ],
    )]);
    let snap = snapshot(&[
        ("A", "0.001", 100_000),
        ("B", "0.003", 100_000),
        ("C", "0.002", 100_000),
        ("D", "0.0015", 100_000),
    ]);
    let a = run(&demand, &snap, &Profile::default());
    let r1 = a.line("r1").expect("r1");
    let alternates: Vec<&str> = r1.alternates.iter().map(|r| r.mpn.as_str()).collect();
    assert_eq!(alternates, ["C", "B"]);
    let others: Vec<&str> = r1.others.iter().map(|r| r.mpn.as_str()).collect();
    assert_eq!(others, ["D", "C", "B"]);
    assert!(r1.others.windows(2).all(|w| w[0].delta <= w[1].delta));
}

#[test]
fn selection_is_deterministic() {
    let lines: Vec<Line> = (0..8)
        .map(|i| line(&format!("r{i}"), vec![one_pct("A"), five_pct("B"), one_pct("C")]))
        .collect();
    let demand = demand(lines);
    let snap = snapshot(&[
        ("A", "0.002", 100_000),
        ("B", "0.001", 40),
        ("C", "0.0015", 100_000),
    ]);
    let first = run(&demand, &snap, &Profile::default());
    for _ in 0..3 {
        assert_eq!(run(&demand, &snap, &Profile::default()), first);
    }
    // All eight share one part.
    assert_eq!(first.purchases.len(), 1);
}

/// Fails every narrowing that contains one of `bad` (by part number).
struct Fails {
    bad: Vec<&'static str>,
    calls: RefCell<usize>,
}

impl Verifier for Fails {
    fn verify(&self, narrowed: &[Narrowed]) -> Vec<Diagnostic> {
        *self.calls.borrow_mut() += 1;
        narrowed
            .iter()
            .filter(|n| self.bad.contains(&n.part.as_str()))
            .map(|n| {
                Diagnostic::error(
                    Code("assert.failed"),
                    Span::DETACHED,
                    format!("`i_led` fails with {}", n.part),
                )
            })
            .collect()
    }
}

#[test]
fn a_second_source_goes_before_a_cheaper_value_of_the_maker_that_is_bought() {
    let of = |maker: &str, mut c: LineCandidate| {
        c.part.manufacturer = maker.to_owned();
        c
    };
    let near = |mpn: &str| cand(mpn, "Chip(I0402)", "10098", "10302");
    let candidates = vec![
        of("Uniroyal", one_pct("CHOSEN")),
        of("Uniroyal", near("NEAR1")),
        of("Uniroyal", near("NEAR2")),
        of("Uniroyal", five_pct("SAME")),
        of("Yageo", near("OTHER")),
        of("Yageo", one_pct("SECOND")),
    ];
    let mut snap = snapshot(&[
        ("CHOSEN", "0.001", 100_000),
        ("NEAR1", "0.002", 100_000),
        ("NEAR2", "0.003", 100_000),
        ("SAME", "0.004", 100_000),
        ("OTHER", "0.005", 100_000),
        ("SECOND", "0.006", 100_000),
    ]);
    for offer in snap.parts.values_mut().flatten() {
        if !matches!(offer.mpn.as_str(), "OTHER" | "SECOND") {
            "Uniroyal".clone_into(&mut offer.manufacturer);
        }
    }
    let a = run(&demand(vec![line("r1", candidates)]), &snap, &Profile::default());
    let r1 = a.line("r1").expect("r1");
    assert_eq!(r1.choice.as_ref().expect("choice").mpn, "CHOSEN");
    let alternates: Vec<&str> = r1.alternates.iter().map(|r| r.mpn.as_str()).collect();
    assert_eq!(alternates, ["SECOND", "OTHER", "SAME"]);
}

#[test]
fn a_choice_that_breaks_a_check_is_excluded_and_alternates_are_verified() {
    let demand = demand(vec![line(
        "r1",
        vec![one_pct("A"), one_pct("B"), one_pct("C"), one_pct("D")],
    )]);
    let snap = snapshot(&[
        ("A", "0.001", 100_000),
        ("B", "0.002", 100_000),
        ("C", "0.003", 100_000),
        ("D", "0.004", 100_000),
    ]);
    let verifier = Fails {
        bad: vec!["A", "C"],
        calls: RefCell::new(0),
    };
    let r = resolve(
        demand,
        &Greedy::default(),
        &flat(&snap),
        &Profile::default(),
        Some(&verifier),
    );
    assert_eq!(chosen(&r.assignment, "r1"), "B");
    assert_eq!(r.excluded.len(), 1);
    assert_eq!((r.excluded[0].0.as_str(), r.excluded[0].1.as_str()), ("r1", "A"));
    assert!(r.excluded[0].2.contains("assert.failed"));
    assert!(r.broken.is_empty() && r.together.is_empty());
    let verified: Vec<&str> = r.verified["r1"].iter().map(|a| a.mpn.as_str()).collect();
    assert_eq!(verified, ["D"]);
    assert_eq!(r.rejected["r1"][0].0.mpn, "C");
}

#[test]
fn a_locked_choice_that_breaks_a_check_is_kept_and_reported() {
    let mut r1 = line("r1", vec![one_pct("A"), one_pct("B")]);
    r1.pinned = Some(Pin {
        candidate: 0,
        mpn: "A".to_owned(),
        offer: None,
        own: BTreeMap::new(),
    });
    let snap = snapshot(&[("A", "0.001", 100_000), ("B", "0.002", 100_000)]);
    let verifier = Fails {
        bad: vec!["A"],
        calls: RefCell::new(0),
    };
    let r = resolve(
        demand(vec![r1]),
        &Greedy::default(),
        &flat(&snap),
        &Profile::default(),
        Some(&verifier),
    );
    assert_eq!(chosen(&r.assignment, "r1"), "A");
    assert_eq!(r.broken["r1"].len(), 1);
}

fn locked(mpn: &str, package: &str, footprint: &str, sku: &str) -> LockedPart {
    LockedPart {
        def: "std::passive::Resistor".to_owned(),
        inputs: String::new(),
        origin: PartOrigin::Family,
        manufacturer: "Yageo".to_owned(),
        mpn: mpn.to_owned(),
        family: "Yageo RC".to_owned(),
        component: String::new(),
        package: package.to_owned(),
        footprint: footprint.to_owned(),
        reason: String::new(),
        values: BTreeMap::new(),
        shelves: Default::default(),
        offer: Some(LockedOffer {
            layer: String::new(),
            distributor: "JLCPCB".to_owned(),
            sku: sku.to_owned(),
            currency: "USD".to_owned(),
            unit_price: d("0.001"),
        }),
        alternates: Vec::new(),
        breaks: Vec::new(),
    }
}

#[test]
fn changes_are_classified() {
    let old = locked("A", "Chip(I0402)", "R_0402", "C1");
    let class = |new: &LockedPart, old_f: &LineCandidate, new_f: &LineCandidate, breaks: &[String]| {
        classify(&old, new, Some(&old_f.fields), Some(&new_f.fields), breaks).0
    };
    let same = locked("A", "Chip(I0402)", "R_0402", "C1");
    assert_eq!(
        class(&same, &one_pct("A"), &one_pct("A"), &[]),
        ChangeClass::Unchanged
    );
    let resourced = locked("A", "Chip(I0402)", "R_0402", "C9");
    assert_eq!(
        class(&resourced, &one_pct("A"), &one_pct("A"), &[]),
        ChangeClass::Sourcing
    );
    // 5 % → 1 %: within the old part's range.
    let tighter = locked("B", "Chip(I0402)", "R_0402", "C2");
    assert_eq!(
        class(&tighter, &five_pct("A"), &one_pct("B"), &[]),
        ChangeClass::DropIn
    );
    // 1 % → 5 %: fields changed, checks hold.
    assert_eq!(
        class(&tighter, &one_pct("A"), &five_pct("B"), &[]),
        ChangeClass::Compatible
    );
    assert_eq!(
        class(
            &tighter,
            &one_pct("A"),
            &five_pct("B"),
            &["assert.failed".to_owned()]
        ),
        ChangeClass::Breaking
    );
    let bigger = locked("B", "Chip(I0603)", "R_0603", "C2");
    assert_eq!(
        class(&bigger, &five_pct("A"), &one_pct("B"), &[]),
        ChangeClass::Breaking
    );
    assert_eq!(ChangeClass::parse("drop-in"), Some(ChangeClass::DropIn));
    assert!(ChangeClass::DropIn < ChangeClass::Compatible);
}

#[test]
fn nothing_to_buy_is_an_empty_assignment() {
    let a = run(&demand(Vec::new()), &snapshot(&[]), &Profile::default());
    assert!(a.purchases.is_empty());
    assert!(a.line("r1").is_none());
}

#[test]
fn a_line_without_candidates_gets_no_choice_and_others_still_do() {
    let demand = demand(vec![line("r1", Vec::new()), line("r2", vec![one_pct("A")])]);
    let snap = snapshot(&[("A", "0.002", 100_000)]);
    let a = run(&demand, &snap, &Profile::default());
    assert_eq!(chosen(&a, "r1"), "");
    assert_eq!(chosen(&a, "r2"), "A");
    assert!(!a.line("r1").expect("r1 is reported").reason.is_empty());
}

#[test]
fn parts_without_offers_or_stock_are_still_chosen_when_nothing_else_fits() {
    // No offer at all and an offer without stock: the only candidate is still the line's choice, priced
    // as unavailable, rather than leaving the instance without a part.
    for snap in [snapshot(&[]), snapshot(&[("A", "0.002", 0)])] {
        let demand = demand(vec![line("r1", vec![one_pct("A")])]);
        let a = run(&demand, &snap, &Profile::default());
        assert_eq!(chosen(&a, "r1"), "A");
    }
}

#[test]
fn the_order_of_lines_and_candidates_does_not_change_the_choice() {
    let lines = vec![
        line(
            "r1",
            vec![
                one_pct("A"),
                five_pct("B"),
                cand("C", "Chip(I0603)", "9900", "10100"),
            ],
        ),
        line("r2", vec![one_pct("A"), five_pct("B")]),
        line(
            "r3",
            vec![five_pct("B"), cand("C", "Chip(I0603)", "9900", "10100")],
        ),
    ];
    let snap = snapshot(&[
        ("A", "0.002", 100_000),
        ("B", "0.001", 100_000),
        ("C", "0.0005", 5),
    ]);
    let profile = Profile::default();
    let forward = run(&demand(lines.clone()), &snap, &profile);
    let mut reversed: Vec<Line> = lines
        .into_iter()
        .rev()
        .map(|mut l| {
            l.candidates.reverse();
            l
        })
        .collect();
    reversed.rotate_left(1);
    let backward = run(&demand(reversed), &snap, &profile);
    for path in ["r1", "r2", "r3"] {
        assert_eq!(chosen(&forward, path), chosen(&backward, path), "{path}");
    }
}

#[test]
// Powers of two and halves: every sum and product here is exact.
#[allow(clippy::float_cmp)]
fn breakdowns_add_scale_and_print_term_by_term() {
    use super::Breakdown;
    let a = Breakdown {
        price: 1.0,
        stock: 2.0,
        prefer: 4.0,
        parts: 8.0,
        policy: 16.0,
        unavailable: 32.0,
    };
    assert_eq!(a.total(), 63.0);
    let mut b = a;
    b.add(&a.scaled(0.5));
    assert_eq!(
        b,
        Breakdown {
            price: 1.5,
            stock: 3.0,
            prefer: 6.0,
            parts: 12.0,
            policy: 24.0,
            unavailable: 48.0,
        }
    );
    assert_eq!(
        a.text(),
        "price 1.0000, stock 2.0000, prefer 4.0000, parts 8.0000, policy 16.0000, unavailable 32.0000"
    );
    let only = Breakdown {
        parts: 0.5,
        ..Breakdown::default()
    };
    assert_eq!(only.text(), "parts 0.5000");
    assert_eq!(Breakdown::default().text(), "0");
    let negative = Breakdown {
        prefer: -0.25,
        ..Breakdown::default()
    };
    assert_eq!(negative.text(), "prefer -0.2500");
}
