use super::*;
use crate::kicad::sexpr::parse;

const DUAL: &str = r#"(symbol "Amp:Dual" (property "Reference" "U") (property "Description" "two amps")
  (symbol "Dual_0_1" (pin power_in line (at 0 5.08 270) (length 2.54) (name "V+") (number "8")))
  (symbol "Dual_1_1" (pin input line (at -7.62 2.54 0) (length 3.81) (name "+") (number "3"))
                      (pin output line (at 7.62 0 180) (length 3.81) (name "~") (number "1")))
  (symbol "Dual_1_2" (pin input line (at -7.62 2.54 0) (length 3.81) (name "+") (number "3")))
  (symbol "Dual_2_1" (pin input line hide (at -7.62 2.54 0) (length 3.81) (name "+") (number "5"))))"#;

#[test]
fn pins_of_units_without_de_morgan() {
    let s = LibSymbol::parse(&parse(DUAL).unwrap());
    assert_eq!(s.id, "Amp:Dual");
    assert_eq!(s.description, "two amps");
    let numbers: Vec<_> = s.pins.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["8", "3", "1", "5"]);
    assert_eq!(s.units(), 2);
    assert_eq!(s.unit_pins(2).count(), 2);
    assert!(s.pins[3].hidden);
    assert_eq!(s.pins[0].kind, PinType::PowerIn);
    assert_eq!(s.pins[0].side(), PinSide::Top);
    assert_eq!(s.pins[1].side(), PinSide::Left);
    assert_eq!(s.pins[2].side(), PinSide::Right);
}

#[test]
fn derived_symbols_take_the_parents_pins() {
    let lib = parse(&format!(
        "(kicad_symbol_lib {DUAL} (symbol \"Other\" (extends \"Amp:Dual\")))"
    ))
    .unwrap();
    let symbols = library(&lib);
    assert_eq!(symbols["Other"].pins.len(), 4);
}
