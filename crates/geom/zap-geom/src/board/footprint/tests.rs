use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_model::{ComponentDef, Design, Path, PortType, Value};

use crate::board::codes;
use crate::board::footprint::{Footprint, Footprints, resolve};
use crate::footprint::codes::{PIN_MAP, UNKNOWN_PACKAGE};
use crate::footprint::placeholder;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn fixed(name: &str) -> Value {
    let mut value = Value::variant("Package", "Fixed");
    if let Value::Variant { fields, .. } = &mut value {
        fields.insert("0".to_owned(), Value::Str(name.to_owned()));
    }
    value
}

/// A project with the footprints `Two`, `Three` and `Five`, named after their pads, and one that cannot be read.
fn footprints() -> Footprints {
    let named = |(name, pads): (&str, usize)| {
        let footprint = Footprint {
            name: name.to_owned(),
            ..placeholder(pads)
        };
        (name.to_owned(), Ok(footprint))
    };
    let mut named: BTreeMap<_, _> = [("Two", 2), ("Three", 3), ("Five", 5)].map(named).into();
    named.insert("Torn".to_owned(), Err("it ends early".to_owned()));
    Footprints {
        named,
        ..Footprints::default()
    }
}

/// A three-pin part `u` with the given package, and a two-pin part `r` without.
fn design(package: Value) -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("U")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net)
            .port("c", PortType::Net),
    )
    .expect("U");
    d.define_component(
        ComponentDef::new("R")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("R");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    d.instantiate(p("u"), "U", S).expect("u");
    d.instantiate(p("r"), "R", S).expect("r");
    d.record_param(&p("u"), "package", package).expect("package");
    d
}

#[test]
fn a_package_names_a_footprint_of_the_project() {
    let part = resolve(&design(fixed("Three")), &p("u"), &footprints());
    assert_eq!(part.footprint.name, "Three");
    assert_eq!(part.pins, vec![Some(p("u.a")), Some(p("u.b")), Some(p("u.c"))]);
    assert!(part.diagnostics.is_empty() && !part.placeholder);
}

#[test]
fn no_or_unspecified_package_is_the_placeholder() {
    let d = design(Value::variant("Package", "Unspecified"));
    for (path, name) in [("u", "Placeholder-3"), ("r", "Placeholder-2")] {
        let part = resolve(&d, &p(path), &footprints());
        assert_eq!(part.footprint.name, name);
        assert!(part.diagnostics.is_empty() && part.placeholder);
    }
}

#[test]
fn missing_footprints_and_missing_pads_are_reported() {
    for (package, why) in [
        (fixed("Four"), "`Four`"),
        (fixed("Torn"), "it ends early"),
        (Value::variant("Package", "Soic"), "`Soic`"),
    ] {
        let part = resolve(&design(package), &p("u"), &footprints());
        assert_eq!(part.footprint.name, "Placeholder-3");
        assert_eq!(part.diagnostics.len(), 1);
        assert_eq!(part.diagnostics[0].code, UNKNOWN_PACKAGE);
        assert_eq!(part.diagnostics[0].path.as_deref(), Some("u"));
        assert!(part.diagnostics[0].message.contains(why), "{why}");
    }

    let part = resolve(&design(fixed("Two")), &p("u"), &footprints());
    assert_eq!(part.pins, vec![Some(p("u.a")), Some(p("u.b"))]);
    let codes: Vec<&str> = part.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, [codes::PIN_WITHOUT_PAD.as_str()]);
    assert!(part.diagnostics[0].message.contains("`u.c`"));
}

#[test]
fn a_pin_map_puts_pins_on_the_named_pads() {
    let mut d = design(fixed("Five"));
    d.record_param(&p("u"), "pads", Value::Str("a=5 b=1 c=3,4".to_owned()))
        .expect("pads");
    let part = resolve(&d, &p("u"), &footprints());
    assert!(part.diagnostics.is_empty(), "{:?}", part.diagnostics);
    assert_eq!(
        part.pins,
        [
            Some(p("u.b")),
            None,
            Some(p("u.c")),
            Some(p("u.c")),
            Some(p("u.a"))
        ]
    );
}

#[test]
fn a_pin_map_that_does_not_fit_is_reported() {
    let mut d = design(fixed("Five"));
    d.record_param(&p("u"), "pads", Value::Str("a=1 b=9 x=2".to_owned()))
        .expect("pads");
    let part = resolve(&d, &p("u"), &footprints());
    let codes: Vec<&str> = part.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, [PIN_MAP.as_str(), codes::PIN_WITHOUT_PAD.as_str()]);
    let message = &part.diagnostics[0].message;
    assert!(message.contains("`9`") && message.contains("`x`"), "{message}");

    d.record_param(&p("u"), "pads", Value::Str("a=1 a=2".to_owned()))
        .expect("pads");
    let part = resolve(&d, &p("u"), &footprints());
    assert_eq!(part.diagnostics[0].code, PIN_MAP);
}
