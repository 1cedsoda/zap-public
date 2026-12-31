use std::collections::{BTreeMap, BTreeSet};

use crate::parts::Catalog;
use crate::solver::{Bounds, Budget, Solver};
use crate::supply::pinned::{Buyer, SelectSolver, SelectionInput, lock_of, wanted};
use zap_base::diag::Span;
use zap_base::num::Decimal;
use zap_base::units::Dim;
use zap_model::field::{Origin, ValueSet};
use zap_model::{ComponentDef, Design, FieldDecl, Path, Value};

use super::{Lock, PartOrigin, Substitute, check, moved_stale};
use crate::supply::layers::Supply;
use crate::supply::select::{ChangeClass, Greedy, Profile};
use crate::supply::snapshot::Snapshot;
use crate::supply::snapshot::tests::offer;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

fn ohms(lo: &str, hi: &str) -> ValueSet {
    ValueSet::exact_between(Dim::RESISTANCE, d(lo), d(hi))
}

fn chip(size: &str) -> Value {
    Value::Variant {
        ty: "Package".to_owned(),
        variant: "Chip".into(),
        fields: BTreeMap::from([("0".to_owned(), Value::variant("ChipSize", size))]),
    }
}

fn part_id(mpn: &str) -> Value {
    Value::Struct {
        ty: "PartId".to_owned(),
        fields: BTreeMap::from([
            (
                "manufacturer".to_owned(),
                Value::Str("Diodes Incorporated".to_owned()),
            ),
            ("mpn".to_owned(), Value::Str(mpn.to_owned())),
        ]),
    }
}

/// A board with a 10 kΩ ± 1 % resistor `r1` in 0402 and the LDO `ldo`.
fn design(r1: ValueSet, ldo: &str) -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("std::passive::Resistor")
            .part()
            .param("value", FieldDecl::new(ValueSet::quantity_any(Dim::RESISTANCE))),
    )
    .expect("Resistor");
    d.define_component(ComponentDef::new("std::parts::Ap2112k33").part())
        .expect("Ldo");
    d.define_component(ComponentDef::new("Board")).expect("Board");
    d.instantiate(Path::root(), "Board", S).expect("root");
    d.instantiate(p("r1"), "std::passive::Resistor", S).expect("r1");
    d.must(&p("r1.value"), r1, Origin::stated(S)).expect("value");
    d.record_param(&p("r1"), "package", chip("I0402"))
        .expect("package");
    d.instantiate(p("ldo"), "std::parts::Ap2112k33", S).expect("ldo");
    d.record_param(&p("ldo"), "part", part_id(ldo)).expect("part");
    d
}

fn snapshot() -> Snapshot {
    let mut s = Snapshot::new("2026-12-16");
    s.insert(
        "RC0402FR-0710KL",
        vec![offer(
            "JLCPCB",
            "C60490",
            "YAGEO",
            "RC0402FR-0710KL",
            10_000,
            &[(1, "0.0011"), (1000, "0.0008")],
        )],
    );
    s.insert(
        "AP2112K-3.3TRG1",
        vec![
            offer(
                "JLCPCB",
                "C51118",
                "Diodes Incorporated",
                "AP2112K-3.3TRG1",
                500,
                &[(1, "0.166")],
            ),
            offer(
                "JLCPCB",
                "C23380830",
                "TECH PUBLIC",
                "AP2112K-3.3TRG1",
                93_375,
                &[(1, "0.1108")],
            ),
        ],
    );
    s
}

fn footprint(path: &Path) -> Option<String> {
    Some(format!("FP-{path}"))
}

fn nobody(_: &Path) -> Vec<Substitute> {
    Vec::new()
}
fn flat(snapshot: Option<&Snapshot>) -> Supply {
    let file = "supply/2026-12-16.json".to_owned();
    Supply::flat(snapshot.map(|s| (file, s.clone())))
}

/// The parts selection chooses for ten boards of `design`.
fn lock(design: &Design, snapshot: Option<&Snapshot>, footprint: &dyn Fn(&Path) -> Option<String>) -> Lock {
    let buyers = [Buyer {
        context: "Board",
        design,
        footprint,
        draw: &|_| None,
        substitutes: &nobody,
        boards: 10,
    }];
    let input = SelectionInput {
        buyers: &buyers,
        wanted: &wanted(&buyers),
        supply: &flat(snapshot),
        catalog: &Catalog::standard(),
        profile: &Profile::default(),
        selector: &Greedy::default(),
        verifier: None,
        allow: ChangeClass::Breaking,
        pinned: None,
    };
    let solver = SelectSolver::default();
    let objective = solver.objective(&input);
    let solved = solver.solve(&input, None, &objective, &Bounds::All, Budget::default());
    lock_of(&solved.result, input.wanted, &buyers, 0)
}

#[test]
fn locks_the_curated_part_and_the_cheapest_family_part() {
    let catalog = Catalog::standard();
    let snap = snapshot();
    let design = design(ohms("9900", "10100"), "AP2112K-3.3TRG1");
    let lock = lock(&design, Some(&snap), &footprint);
    assert_eq!(lock.boards, 10);
    assert_eq!(
        lock.supply.as_ref().map(|s| s.checksum.clone()),
        Some(snap.checksum())
    );
    let r1 = &lock.parts["r1"];
    assert_eq!(r1.origin, PartOrigin::Family);
    assert_eq!(r1.mpn, "RC0402FR-0710KL");
    assert_eq!(r1.family, "Yageo RC");
    assert_eq!(r1.package, "Chip(I0402)");
    assert_eq!(r1.footprint, "FP-r1");
    assert!(r1.values.contains_key("value"));
    let offer = r1.offer.as_ref().expect("offer");
    assert_eq!((offer.sku.as_str(), offer.unit_price), ("C60490", d("0.0011")));
    let ldo = &lock.parts["ldo"];
    assert_eq!(ldo.origin, PartOrigin::Curated);
    // The clone under the same number is cheaper but not the named manufacturer's.
    assert_eq!(ldo.offer.as_ref().map(|o| o.sku.as_str()), Some("C51118"));
    assert!(check(&design, &lock, &flat(Some(&snap)), &catalog, &footprint, &nobody).is_empty());
}

#[test]
fn without_offers_the_first_candidate_is_recorded() {
    let design = design(ohms("9900", "10100"), "AP2112K-3.3TRG1");
    let lock = lock(&design, None, &footprint);
    assert!(lock.supply.is_none());
    assert_eq!(lock.parts["r1"].mpn, "RC0402FR-0710KL");
    assert!(lock.parts["r1"].offer.is_none());
    assert!(lock.parts["r1"].reason.contains("no offer"));
}

#[test]
fn toml_roundtrips_and_is_stable() {
    let snap = snapshot();
    let design = design(ohms("9900", "10100"), "AP2112K-3.3TRG1");
    let lock = lock(&design, Some(&snap), &footprint);
    let text = lock.to_toml().expect("toml");
    assert!(text.starts_with("# zap.lock"));
    assert!(
        text.contains("[parts.r1]") || text.contains("[parts.\"r1\"]"),
        "{text}"
    );
    assert!(text.contains("unit_price = \"0.0011\""), "{text}");
    let back = Lock::from_toml(&text).expect("read back");
    assert_eq!(back, lock);
    assert_eq!(back.to_toml().expect("toml"), text);
    let again = self::lock(&design, Some(&snap), &footprint);
    assert_eq!(again.to_toml().expect("toml"), text);
    let bad = text.replacen("version = 1", "version = 7", 1);
    assert_eq!(
        Lock::from_toml(&bad).map(|_| ()).expect_err("version").code(),
        "supply.lock_version"
    );
}

#[test]
fn a_narrowed_field_that_the_part_still_meets_is_stale() {
    let catalog = Catalog::standard();
    let snap = snapshot();
    let locked = lock(
        &design(ohms("9900", "10100"), "AP2112K-3.3TRG1"),
        Some(&snap),
        &footprint,
    );
    // 10 kΩ ± 1 % still lies in 9.8 kΩ .. 10.2 kΩ, where a 2 % part would do too.
    let wider = design(ohms("9800", "10200"), "AP2112K-3.3TRG1");
    let found = check(&wider, &locked, &flat(Some(&snap)), &catalog, &footprint, &nobody);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code.as_str(), "lock.stale");
    assert_eq!(found[0].path.as_deref(), Some("r1"));
}

#[test]
fn a_locked_part_that_violates_its_instance_is_an_error() {
    let catalog = Catalog::standard();
    let snap = snapshot();
    let locked = lock(
        &design(ohms("9900", "10100"), "AP2112K-3.3TRG1"),
        Some(&snap),
        &footprint,
    );
    let other = design(ohms("4653", "4747"), "AP2112K-3.3TRG1");
    let found = check(&other, &locked, &flat(Some(&snap)), &catalog, &footprint, &nobody);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code.as_str(), "lock.violated");
    assert!(found[0].message.contains("value"), "{}", found[0].message);
    // A curated part that names another number violates its lock too.
    let renamed = design(ohms("9900", "10100"), "AP2112K-1.8TRG1");
    let found = check(
        &renamed,
        &locked,
        &flat(Some(&snap)),
        &catalog,
        &footprint,
        &nobody,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].code.as_str(), found[0].path.as_deref()),
        ("lock.violated", Some("ldo"))
    );
}

#[test]
fn new_gone_instances_and_a_changed_snapshot_are_stale() {
    let catalog = Catalog::standard();
    let snap = snapshot();
    let design = design(ohms("9900", "10100"), "AP2112K-3.3TRG1");
    let mut locked = lock(&design, Some(&snap), &footprint);
    let r1 = locked.parts.remove("r1").expect("r1");
    locked.parts.insert("r9".to_owned(), r1);
    let mut changed = snap.clone();
    changed.date = "2026-12-17".to_owned();
    let found = check(
        &design,
        &locked,
        &flat(Some(&changed)),
        &catalog,
        &footprint,
        &nobody,
    );
    let paths: Vec<(&str, Option<&str>)> = found
        .iter()
        .map(|d| (d.code.as_str(), d.path.as_deref()))
        .collect();
    assert_eq!(
        paths,
        [
            ("lock.stale", Some("r1")),
            ("lock.stale", Some("r9")),
            ("lock.stale", None)
        ]
    );
    let missing = check(&design, &locked, &flat(None), &catalog, &footprint, &nobody);
    assert!(missing.last().is_some_and(|d| d.message.contains("missing")));
}

#[test]
fn unreadable_lock_files_are_errors_not_panics() {
    for text in [
        "",
        "boards = 10",
        "version = 1\n[parts.r1]\ndef = \"R\"\norigin = \"open\"\nreason = \"\"",
        "version = \"one\"\nboards = 10",
        "version = 1\nboards = -3",
        "[parts.r1]\nmpn = 3",
        "\u{0}\u{feff}[[[",
        "version = 1\nboards = 10\n[parts.r1]\nunit_price = \"ten\"",
    ] {
        let result = Lock::from_toml(text);
        assert!(result.is_err(), "{text:?} was read as {result:?}");
    }
    let empty = Lock::new(5);
    let text = empty.to_toml().expect("toml");
    assert_eq!(Lock::from_toml(&text).expect("an empty lock reads back"), empty);
}

#[test]
fn locking_an_empty_design_records_nothing() {
    assert!(
        lock(&Design::new(), Some(&snapshot()), &footprint)
            .parts
            .is_empty()
    );
}
/// [`design`] with `r1` renamed `r_in` and the `moved r1 -> r_in` the rename wrote.
fn renamed_design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("std::passive::Resistor")
            .part()
            .param("value", FieldDecl::new(ValueSet::quantity_any(Dim::RESISTANCE))),
    )
    .expect("Resistor");
    d.define_component(ComponentDef::new("std::parts::Ap2112k33").part())
        .expect("Ldo");
    d.define_component(ComponentDef::new("Board")).expect("Board");
    d.instantiate(Path::root(), "Board", S).expect("root");
    d.instantiate(p("r_in"), "std::passive::Resistor", S)
        .expect("r_in");
    d.must(&p("r_in.value"), ohms("9900", "10100"), Origin::stated(S))
        .expect("value");
    d.record_param(&p("r_in"), "package", chip("I0402"))
        .expect("package");
    d.instantiate(p("ldo"), "std::parts::Ap2112k33", S).expect("ldo");
    d.record_param(&p("ldo"), "part", part_id("AP2112K-3.3TRG1"))
        .expect("part");
    d.set_moves(zap_model::Moves::new(vec![zap_model::Move {
        old: p("r1"),
        new: p("r_in"),
        span: S,
        lines: S,
        used: false,
    }]));
    d
}

/// A rename keeps the lock: the entry recorded under the old path counts for the new one, nothing is stale, and once no
/// pinned result names the old path the `moved` is.
#[test]
fn a_renamed_instance_keeps_its_entry() {
    let catalog = Catalog::standard();
    let snap = snapshot();
    let same_footprint = |_: &Path| Some("R_0402".to_owned());
    let before = lock(
        &design(ohms("9900", "10100"), "AP2112K-3.3TRG1"),
        Some(&snap),
        &same_footprint,
    );
    let after = renamed_design();
    let found = check(
        &after,
        &before,
        &flat(Some(&snap)),
        &catalog,
        &same_footprint,
        &nobody,
    );
    assert!(found.is_empty(), "{found:?}");
    let pinned = BTreeSet::from([p("r1.a")]);
    assert!(moved_stale(&after, &pinned).is_empty());
    let found = moved_stale(&after, &BTreeSet::new());
    let codes: Vec<&str> = found.iter().map(|d| d.code.0).collect();
    assert_eq!(codes, ["moved.stale"]);
    assert_eq!(found[0].fixes.len(), 1);
}
