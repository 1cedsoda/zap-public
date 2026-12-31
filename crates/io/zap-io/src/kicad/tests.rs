use super::*;

#[test]
fn symbol_libraries_become_components() {
    let text = r#"(kicad_symbol_lib (version 20231120)
      (symbol "LDO" (property "Reference" "U") (property "Description" "A regulator")
        (symbol "LDO_1_1"
          (pin power_in line (at -5.08 0 0) (length 2.54) (name "VIN") (number "1"))
          (pin power_out line (at 5.08 0 180) (length 2.54) (name "VOUT") (number "2"))
          (pin power_in line (at 0 -5.08 90) (length 2.54) (name "GND") (number "3"))))
      (symbol "GND" (power) (symbol "GND_0_1" (pin power_in line (at 0 0 270) (length 0) (name "GND") (number "1")))))"#;
    let src = symbol_library(text).unwrap();
    assert!(src.contains("component LDO("), "{src}");
    assert!(src.contains("port vout: Net is Supply"));
    assert!(!src.contains("component GND"));
}

#[test]
fn wrong_file_kinds_are_errors() {
    assert!(read_board("(kicad_sch)").is_err());
    assert!(read_footprint("(kicad_pcb)").is_err());
    assert!(symbol_library("(footprint \"x\")").is_err());
}
