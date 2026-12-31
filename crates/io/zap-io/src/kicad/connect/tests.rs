use super::*;

const ROOT: &str = include_str!("../../../tests/fixtures/hier/root.kicad_sch");
const CHILD: &str = include_str!("../../../tests/fixtures/hier/child.kicad_sch");

fn netlist() -> Netlist {
    let loaded = load("root.kicad_sch", ROOT, &|name| {
        (name == "child.kicad_sch").then(|| CHILD.to_owned())
    })
    .unwrap();
    assert_eq!(loaded.files.len(), 2);
    assert_eq!(loaded.sheets.len(), 3);
    connect(&loaded)
}

fn pins(n: &Netlist, name: &str) -> Vec<String> {
    n.nets
        .iter()
        .filter(|net| net.name == name)
        .flat_map(|net| net.nodes.iter().map(|(r, p)| format!("{r}.{p}")))
        .collect()
}

#[test]
fn every_sheet_instance_has_its_own_references() {
    let n = netlist();
    let refs: Vec<&str> = n.parts.keys().map(String::as_str).collect();
    assert_eq!(refs, ["R1", "R2", "R3", "U1", "U2"]);
}

#[test]
fn labels_sheet_pins_and_power_connect() {
    let n = netlist();
    // R1.1 reaches sheet a's pin through the wire with the `MID` label; inside, the turned R2 joins it.
    assert_eq!(pins(&n, "MID"), ["R1.1", "R2.1"]);
    // Sheet b's input is wired to the power symbol: R3 sits on GND. The buffers' visible GND pins carry
    // no-connect flags, so they join nothing.
    assert_eq!(pins(&n, "GND"), ["R1.2", "R3.1"]);
    // Both buffers drive the global label `OUT`.
    assert_eq!(pins(&n, "OUT"), ["U1.2", "U2.2"]);
    // The hidden power input joins the implicit net named after it.
    assert_eq!(pins(&n, "VCC"), ["U1.3", "U2.3"]);
    assert!(n.power_names.contains("GND"));
    assert_eq!(n.label_shapes.get("OUT").map(String::as_str), Some("output"));
}

#[test]
fn no_connect_flags_and_unwired_wire_crossings() {
    let n = netlist();
    assert!(n.no_connect.contains(&("U1".to_owned(), "4".to_owned())));
    // R2.2 to U1.1 through a wire whose left end meets the turned resistor's pin.
    assert!(
        n.nets
            .iter()
            .any(|net| net.nodes.contains(&("R2".to_owned(), "2".to_owned()))
                && net.nodes.contains(&("U1".to_owned(), "1".to_owned())))
    );
}
