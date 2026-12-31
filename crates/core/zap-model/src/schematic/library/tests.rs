#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use crate::Value;

use super::*;

fn variant(name: &str, fields: &[(&str, Value)]) -> Value {
    Value::Variant {
        ty: "std::symbol::Symbol".to_owned(),
        variant: name.into(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

#[test]
fn every_std_variant_has_a_generator() {
    let library = Library::standard();
    for name in STD_VARIANTS {
        assert!(library.generate(&variant(name, &[])).is_ok(), "{name}");
    }
}

#[test]
fn variants_map_to_drawings() {
    let library = Library::standard();
    assert_eq!(
        library.generate(&variant("Resistor", &[])).unwrap(),
        SymbolSpec::Passive(PassiveKind::Resistor)
    );
    assert_eq!(
        library
            .generate(&variant("OpAmp", &[("units", Value::Int(2))]))
            .unwrap(),
        SymbolSpec::Glyph {
            glyph: Glyph::OpAmp,
            units: 2
        }
    );
    let SymbolSpec::Box(layout) = library
        .generate(&variant(
            "Box",
            &[("left", Value::Str("usb.p usb.n | run, swclk".to_owned()))],
        ))
        .unwrap()
    else {
        panic!("a box");
    };
    assert_eq!(
        layout.left,
        vec![
            vec!["usb.p".to_owned(), "usb.n".to_owned()],
            vec!["run".to_owned(), "swclk".to_owned()]
        ]
    );
    assert!(layout.right.is_empty());
}

#[test]
fn unknown_and_invalid_values_are_diagnostics() {
    let library = Library::standard();
    let unknown = library.generate(&variant("Valve", &[])).unwrap_err();
    assert_eq!(unknown.code, codes::UNKNOWN);
    let other = Value::Variant {
        ty: "vendor::Sym".to_owned(),
        variant: "Relay".into(),
        fields: BTreeMap::new(),
    };
    assert_eq!(library.generate(&other).unwrap_err().code, codes::UNKNOWN);
    assert_eq!(library.generate(&Value::Int(3)).unwrap_err().code, codes::INVALID);
    let bad = variant("OpAmp", &[("units", Value::Int(0))]);
    assert_eq!(library.generate(&bad).unwrap_err().code, codes::INVALID);
}

#[test]
fn a_registered_generator_wins() {
    fn relay(_: &Params<'_>) -> Result<SymbolSpec, zap_base::diag::Diagnostic> {
        Ok(SymbolSpec::Connector)
    }
    let mut library = Library::standard();
    assert!(library.register("Sym", "Relay", relay).is_none());
    let value = Value::Variant {
        ty: "vendor::Sym".to_owned(),
        variant: "Relay".into(),
        fields: BTreeMap::new(),
    };
    assert_eq!(library.generate(&value).unwrap(), SymbolSpec::Connector);
}
