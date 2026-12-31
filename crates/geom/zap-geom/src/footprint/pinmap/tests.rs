use zap_model::Path;

use super::{PinMap, assign_mapped, relative};
use crate::footprint::placeholder;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

#[test]
fn parses_entries_with_several_pads() {
    let map = PinMap::parse("vin=1 gnd=2,6\n  pin[Gnd]=A1,B12").expect("map");
    assert_eq!(map.len(), 3);
    assert_eq!(map.pads("gnd"), Some(&["2".to_owned(), "6".to_owned()][..]));
    assert_eq!(
        map.pads("pin[Gnd]"),
        Some(&["A1".to_owned(), "B12".to_owned()][..])
    );
    assert_eq!(map.pads("en"), None);
}

#[test]
fn rejects_malformed_and_conflicting_entries() {
    for text in ["vin", "vin=", "vin=1,", "=1", "a=1 a=2", "a=1 b=1", "a..b=1"] {
        let error = PinMap::parse(text).expect_err(text);
        assert_eq!(error.code, crate::footprint::codes::PIN_MAP, "{text}");
    }
}

#[test]
fn maps_pins_onto_named_pads_and_reports_what_does_not_fit() {
    let footprint = placeholder(5);
    let map = PinMap::parse("vin=1 gnd=2 en=3 vout=5,9 nope=4").expect("map");
    let scope = p("u");
    let pins = [p("u.en"), p("u.gnd"), p("u.vin"), p("u.vout"), p("u.extra")];
    let mapped = assign_mapped(&footprint, &scope, &pins, &map);
    let names: Vec<Option<String>> = mapped
        .assignment
        .pads
        .iter()
        .map(|p| p.as_ref().map(|p| relative(&scope, p)))
        .collect();
    assert_eq!(
        names,
        [
            Some("vin".to_owned()),
            Some("gnd".to_owned()),
            Some("en".to_owned()),
            None,
            Some("vout".to_owned())
        ]
    );
    assert_eq!(mapped.assignment.unassigned, [p("u.extra")]);
    assert_eq!(mapped.unknown_pads, ["9"]);
    assert_eq!(mapped.unknown_pins, ["nope"]);
}

#[test]
fn relative_paths_keep_keys_and_indices() {
    assert_eq!(relative(&p("j"), &p("j.pin[Gnd]")), "pin[Gnd]");
    assert_eq!(relative(&p("a.u"), &p("a.u.gpio[3]")), "gpio[3]");
    assert_eq!(relative(&p("x"), &p("y.a")), "y.a");
}
