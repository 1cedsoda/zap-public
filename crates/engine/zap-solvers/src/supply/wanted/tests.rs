use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::Decimal;
use zap_base::units::Dim;
use zap_model::field::{Origin, ValueSet};
use zap_model::{ComponentDef, Design, FieldDecl, Path, Value};

use super::WantedParts;
use crate::parts::{Catalog, PartId, Source};
use crate::supply::lock::{Lock, LockedPart, PartOrigin, Substitute};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

/// A board with the resistor `r1` in 0402 and the curated part `ldo`.
fn design(lo: &str, hi: &str) -> Design {
    let ohms = |text: &str| Decimal::parse(text).expect("decimal");
    let mut d = Design::new();
    let value = FieldDecl::new(ValueSet::quantity_any(Dim::RESISTANCE));
    let resistor = ComponentDef::new("std::passive::Resistor").part();
    d.define_component(resistor.param("value", value)).expect("def");
    d.define_component(ComponentDef::new("Ldo").part()).expect("def");
    d.define_component(ComponentDef::new("Board")).expect("def");
    d.instantiate(Path::root(), "Board", S).expect("root");
    d.instantiate(p("r1"), "std::passive::Resistor", S).expect("r1");
    let range = ValueSet::exact_between(Dim::RESISTANCE, ohms(lo), ohms(hi));
    d.must(&p("r1.value"), range, Origin::stated(S)).expect("value");
    let chip = Value::Variant {
        ty: "Package".to_owned(),
        variant: "Chip".into(),
        fields: BTreeMap::from([("0".to_owned(), Value::variant("ChipSize", "I0402"))]),
    };
    d.record_param(&p("r1"), "package", chip).expect("package");
    d.instantiate(p("ldo"), "Ldo", S).expect("ldo");
    let id = Value::Struct {
        ty: "PartId".to_owned(),
        fields: BTreeMap::from([
            (
                "manufacturer".to_owned(),
                Value::Str("Diodes Incorporated".to_owned()),
            ),
            ("mpn".to_owned(), Value::Str("AP2112K-3.3TRG1".to_owned())),
        ]),
    };
    d.record_param(&p("ldo"), "part", id).expect("part");
    d
}

fn locked(def: &str, origin: PartOrigin, manufacturer: &str, mpn: &str, family: &str) -> LockedPart {
    LockedPart {
        def: def.to_owned(),
        inputs: String::new(),
        origin,
        manufacturer: manufacturer.to_owned(),
        mpn: mpn.to_owned(),
        family: family.to_owned(),
        component: String::new(),
        package: "Chip(I0402)".to_owned(),
        footprint: String::new(),
        reason: String::new(),
        values: BTreeMap::new(),
        offer: None,
        shelves: BTreeMap::new(),
        alternates: Vec::new(),
        breaks: Vec::new(),
    }
}

fn nobody(_: &Path) -> Vec<Substitute> {
    Vec::new()
}

fn numbers(wanted: &WantedParts) -> Vec<&str> {
    wanted.parts().map(|w| w.part.mpn.as_str()).collect()
}

#[test]
fn the_named_part_and_candidates_are_wanted_without_a_lock() {
    let mut wanted = WantedParts::default();
    wanted.add(&design("9900", "10100"), None, &nobody, &Catalog::standard(), 12);
    assert_eq!(
        numbers(&wanted),
        ["0402WGF1002T*", "AP2112K-3.3TRG1", "RC0402FR-0710KL"]
    );
    assert!(wanted.parts().all(|w| w.held.is_empty()));
}

/// A second source is a part of its own, with a number of its own or the same one from another maker.
#[test]
fn what_can_stand_for_the_named_part_is_wanted_too() {
    let of = |manufacturer: &str, mpn: &str| Substitute {
        component: "Other".to_owned(),
        part: PartId {
            manufacturer: manufacturer.to_owned(),
            mpn: mpn.to_owned(),
            datasheet: String::new(),
            source: Source::Datasheet,
        },
        lacks: Vec::new(),
        allowed: false,
    };
    let others = |path: &Path| match *path == p("ldo") {
        true => vec![of("TECH PUBLIC", "AP2112K-3.3TRG1"), of("Torex", "XC6220B331MR")],
        false => Vec::new(),
    };
    let mut wanted = WantedParts::default();
    wanted.add(&design("9900", "10100"), None, &others, &Catalog::standard(), 0);
    assert_eq!(numbers(&wanted), ["AP2112K-3.3TRG1", "XC6220B331MR"]);
}
/// Whatever the number of candidates, and also where the design of that context no longer asks for the part.
#[test]
fn what_a_lock_holds_is_wanted_under_the_number_selection_looks_for() {
    let mut lock = Lock::new(10);
    let family = locked(
        "Resistor",
        PartOrigin::Family,
        "Uniroyal",
        "0402WGF4871TCE",
        "Uniroyal UniOhm",
    );
    lock.parts.insert("r1".to_owned(), family);
    let second = locked("Ldo", PartOrigin::Curated, "GCT", "USB4105-GF-A-120", "");
    lock.parts.insert("j1".to_owned(), second);
    lock.parts
        .insert("h1".to_owned(), locked("Hole", PartOrigin::Open, "", "", ""));
    let mut wanted = WantedParts::default();
    let catalog = Catalog::standard();
    wanted.add(&design("4465", "4935"), None, &nobody, &catalog, 1);
    wanted.add(&design("9900", "10100"), Some(&lock), &nobody, &catalog, 0);
    let held: Vec<(&str, Vec<&str>)> = wanted
        .parts()
        .filter(|w| !w.held.is_empty())
        .map(|w| (w.part.mpn.as_str(), w.held.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(
        held,
        [
            ("0402WGF4871T*", vec!["0402WGF4871TCE"]),
            ("USB4105-GF-A-120", vec!["USB4105-GF-A-120"]),
        ]
    );
    assert_eq!(wanted.parts().len(), 4, "with the regulator and one candidate");
}

/// Of a wide range the first requests go to both makers and to round values.
#[test]
fn candidates_take_turns_between_families_and_start_with_common_values() {
    let mut wanted = WantedParts::default();
    wanted.add(&design("900", "11000"), None, &nobody, &Catalog::standard(), 8);
    let numbers = numbers(&wanted);
    let uniroyal = numbers.iter().filter(|n| n.starts_with("0402WG")).count();
    assert_eq!(uniroyal, 4, "{numbers:?}");
    assert!(numbers.contains(&"0402WGF1001T*"), "{numbers:?}");
    assert!(numbers.contains(&"RC0402JR-071K5L"), "{numbers:?}");
}
