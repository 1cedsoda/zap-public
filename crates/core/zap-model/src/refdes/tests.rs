use std::collections::BTreeMap;

use zap_base::diag::Span;

use super::*;
use crate::{ComponentDef, Design, Path, Value};

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

/// A design with a top component and parts: each `(path, component, symbol)`; arrays as `name[i]`.
fn design(parts: &[(&str, &str, Option<&str>)]) -> Design {
    let mut d = Design::new();
    d.define_component(ComponentDef::new("Main")).expect("Main");
    for name in [
        "Resistor",
        "Capacitor",
        "Rp2040",
        "Usb4105",
        "MountingHole",
        "Ferrite",
        "Led",
    ] {
        d.define_component(ComponentDef::new(name).part()).expect("part");
    }
    d.instantiate(Path::root(), "Main", Span::DETACHED).expect("root");
    for (path, def, symbol) in parts {
        let path = p(path);
        if !d.instances().contains_key(&path) {
            d.instantiate(path.clone(), def, Span::DETACHED)
                .expect("instance");
        }
        if let Some(symbol) = symbol {
            d.record_param(&path, "symbol", Value::variant("Symbol", *symbol))
                .expect("symbol");
        }
        if *def == "MountingHole" {
            d.record_param(&path, "package", Value::variant("Package", "MountingHole"))
                .expect("package");
        }
        if *def == "Usb4105" {
            d.record_param(&path, "package", Value::variant("Package", "UsbC16"))
                .expect("package");
        }
    }
    d
}

fn texts(d: &Designators) -> Vec<(String, String)> {
    d.iter().map(|(p, d)| (p.to_string(), d.to_owned())).collect()
}

#[test]
fn prefixes_come_from_symbol_package_and_name() {
    let d = design(&[
        ("r_a", "Resistor", Some("Resistor")),
        ("c_a", "Capacitor", Some("Capacitor")),
        ("fb", "Ferrite", Some("Ferrite")),
        ("led", "Led", Some("Led")),
        ("mcu", "Rp2040", None),
        ("j", "Usb4105", Some("Box")),
        ("hole", "MountingHole", None),
    ]);
    let got: BTreeMap<String, String> = d
        .instances()
        .keys()
        .filter_map(|path| prefix(&d, path).map(|x| (path.to_string(), x.into_owned())))
        .collect();
    let want: BTreeMap<String, String> = [
        ("c_a", "C"),
        ("fb", "FB"),
        ("hole", "H"),
        ("j", "J"),
        ("led", "D"),
        ("mcu", "U"),
        ("r_a", "R"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_owned(), b.to_owned()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn fresh_numbers_follow_path_order_per_prefix() {
    let d = design(&[
        ("r_b", "Resistor", Some("Resistor")),
        ("r_a", "Resistor", Some("Resistor")),
        ("c", "Capacitor", Some("Capacitor")),
    ]);
    let got = assign(&d, &BTreeMap::new());
    assert_eq!(
        texts(&got),
        [("c", "C1"), ("r_a", "R1"), ("r_b", "R2")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    assert_eq!(got.get(&p("r_b")), Some("R2"));
    assert_eq!(got.path_of("R1"), Some(&p("r_a")));
    assert_eq!(got.reference(&p("nope")), "nope");
}

#[test]
fn pinned_designators_survive_edits_and_new_parts_number_after_the_highest() {
    let before = design(&[
        ("r_a", "Resistor", Some("Resistor")),
        ("r_b", "Resistor", Some("Resistor")),
        ("r_c", "Resistor", Some("Resistor")),
    ]);
    let first = assign(&before, &BTreeMap::new()).to_map();
    // `r_b` is removed, `r_aa` is added between the others in path order.
    let after = design(&[
        ("r_a", "Resistor", Some("Resistor")),
        ("r_aa", "Resistor", Some("Resistor")),
        ("r_c", "Resistor", Some("Resistor")),
    ]);
    let second = assign(&after, &first);
    assert_eq!(
        texts(&second),
        [("r_a", "R1"), ("r_aa", "R4"), ("r_c", "R3")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    // Assigning again from its own result changes nothing.
    assert_eq!(assign(&after, &second.to_map()), second);
}

#[test]
fn a_pin_whose_prefix_no_longer_fits_or_is_taken_is_renumbered() {
    let d = design(&[
        ("x", "Capacitor", Some("Capacitor")),
        ("y", "Capacitor", Some("Capacitor")),
    ]);
    let pinned: BTreeMap<String, String> = [("x", "R1"), ("y", "C7"), ("gone", "C9")]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .collect();
    let got = assign(&d, &pinned);
    assert_eq!(got.get(&p("x")), Some("C10"));
    assert_eq!(got.get(&p("y")), Some("C7"));
}

#[test]
fn designators_split_and_compare_by_number() {
    assert_eq!(split("FB12"), Some(("FB", 12)));
    assert_eq!(split("R0"), None);
    assert_eq!(split("r1"), None);
    assert_eq!(split("R"), None);
    let mut list = vec!["R10", "C2", "R2", "C10"];
    list.sort_by(|a, b| compare(a, b));
    assert_eq!(list, ["C2", "C10", "R2", "R10"]);
}

#[test]
fn a_moved_part_keeps_its_designator() {
    let mut d = design(&[
        ("r_in", "Resistor", Some("Resistor")),
        ("r_b", "Resistor", Some("Resistor")),
        ("r7_new", "Resistor", Some("Resistor")),
    ]);
    let moved = |old: &str, new: &str| crate::Move {
        old: p(old),
        new: p(new),
        span: Span::DETACHED,
        lines: Span::DETACHED,
        used: false,
    };
    // `r_a` (locked as R3) became `r_in`; `r7`, an imported part named by its designator, became `r7_new`.
    d.set_moves(crate::Moves::new(vec![
        moved("r_a", "r_in"),
        moved("r7", "r7_new"),
    ]));
    let pinned = BTreeMap::from([("r_a".to_owned(), "R3".to_owned())]);
    assert_eq!(
        texts(&assign(&d, &pinned)),
        [
            ("r7_new".to_owned(), "R7".to_owned()),
            ("r_b".to_owned(), "R8".to_owned()),
            ("r_in".to_owned(), "R3".to_owned()),
        ]
    );
}
