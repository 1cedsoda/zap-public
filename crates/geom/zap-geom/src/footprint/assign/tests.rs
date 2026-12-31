use zap_model::Path;

use crate::footprint::geom::um;
use crate::footprint::{Drill, PadKind, PinOrder, assign, pin_name, placeholder};

fn path(text: &str) -> Path {
    Path::parse(text).expect("path")
}

#[test]
fn pin_names() {
    assert_eq!(pin_name(&path("u.vin")), Some("vin"));
    assert_eq!(pin_name(&path("j.pin[Gnd]")), Some("Gnd"));
    assert_eq!(pin_name(&path("j.pin[3]")), None);
}

#[test]
fn sequential_and_extra_pads() {
    let fp = placeholder(3);
    let a = assign(&fp, &[path("r.a"), path("r.b")]);
    assert_eq!(a.pads, vec![Some(path("r.a")), Some(path("r.b")), None]);
    assert!(a.unassigned.is_empty());
    let more = assign(&fp, &[path("u.a"), path("u.b"), path("u.c"), path("u.d")]);
    assert_eq!(more.unassigned, vec![path("u.d")]);
}

#[test]
fn rows_interleave() {
    let mut fp = placeholder(4);
    fp.pin_order = PinOrder::Interleaved { rows: 2 };
    let pins = [path("j.a[0]"), path("j.a[1]"), path("j.b[0]"), path("j.b[1]")];
    let a = assign(&fp, &pins);
    let numbered: Vec<(&str, Path)> = fp
        .pads
        .iter()
        .zip(a.pads)
        .map(|(pad, pin)| (pad.number.as_str(), pin.expect("pin")))
        .collect();
    assert_eq!(
        numbered,
        vec![
            ("1", path("j.a[0]")),
            ("2", path("j.b[0]")),
            ("3", path("j.a[1]")),
            ("4", path("j.b[1]"))
        ]
    );
}

#[test]
fn named_pinouts_match_by_name() {
    let named = [
        ("A1B12", "Gnd"),
        ("B1A12", "Gnd"),
        ("B4A9", "Vbus"),
        ("A5", "Cc1"),
        ("B5", "Cc2"),
        ("S1", "Shield"),
        ("S2", "Shield"),
    ];
    let mut fp = placeholder(named.len() + 1);
    for (pad, (number, signal)) in fp.pads.iter_mut().zip(named) {
        pad.number = number.to_owned();
        pad.signal = Some(signal.to_owned());
    }
    // A locating hole.
    fp.pads[named.len()].kind = PadKind::Hole(Drill::round(um(650)));
    let pins = [
        path("j.pin[Cc1]"),
        path("j.pin[Gnd]"),
        path("j.pin[Shield]"),
        path("j.pin[Vbus]"),
        path("j.pin[Extra]"),
    ];
    let a = assign(&fp, &pins);
    let of = |number: &str| {
        let i = fp.pads.iter().position(|p| p.number == number).expect("pad");
        a.pads[i].clone()
    };
    for number in ["A1B12", "B1A12"] {
        assert_eq!(of(number), Some(path("j.pin[Gnd]")));
    }
    for number in ["S1", "S2"] {
        assert_eq!(of(number), Some(path("j.pin[Shield]")));
    }
    assert_eq!(of("B4A9"), Some(path("j.pin[Vbus]")));
    assert_eq!(of("A5"), Some(path("j.pin[Cc1]")));
    assert_eq!(of("B5"), None);
    assert_eq!(a.unassigned, vec![path("j.pin[Extra]")]);
    assert_eq!(a.pads[named.len()], None);
}
