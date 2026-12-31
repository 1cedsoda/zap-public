use super::name::{in_channel, letter, with_suffix};
use super::*;
use crate::altium::sch::tests::sheet;

/// A part with one pin whose tip is at a place.
fn pin(index: usize, name: &str, x: i64, y: i64) -> String {
    format!(
        "1|LibReference=P|CurrentPartId=1|Location.X={0}|Location.Y={y}\n\
         2|OwnerIndex={index}|OwnerPartId=1|Designator=1|Location.X={0}|Location.Y={y}|PinLength=10\n\
         34|OwnerIndex={index}|Text={name}",
        x - 10
    )
}

/// A sheet of parts (name, x, y) and other records.
fn drawn(parts: &[(&str, i64, i64)], rest: &str) -> Vec<u8> {
    let mut text = String::from("31\n");
    for (k, (name, x, y)) in parts.iter().enumerate() {
        text += &format!("{}\n", pin(1 + 3 * k, name, *x, *y));
    }
    sheet(&(text + rest))
}

fn design(options: &str, sheets: &[(&str, Vec<u8>)]) -> Design {
    let mut project = format!("[Design]\n{options}\n");
    for (k, (name, _)) in sheets.iter().enumerate() {
        project += &format!("[Document{}]\nDocumentPath={name}.SchDoc\n", k + 1);
    }
    let read = |path: &str| {
        let found = sheets.iter().find(|(n, _)| path == format!("{n}.SchDoc"));
        found.map(|(_, bytes)| bytes.clone())
    };
    load(project.as_bytes(), &read).unwrap()
}

/// The nets as text, `NAME: A B`, in order.
fn nets(design: &Design) -> Vec<String> {
    let of = |n: &Net| {
        let parts: Vec<&str> = n.nodes.iter().map(|(r, _)| r.as_str()).collect();
        format!("{}: {}", n.name, parts.join(" "))
    };
    connect(design).nets.iter().map(of).collect()
}

fn wire(x1: i64, y1: i64, x2: i64, y2: i64) -> String {
    format!("27|LocationCount=2|X1={x1}|Y1={y1}|X2={x2}|Y2={y2}\n")
}

#[test]
fn a_hidden_pin_joins_its_supply_and_no_wire_under_it() {
    // X1 at (100, 100) has a second pin there, hidden and called GND.
    let hidden = |name: &str| {
        let rest = [
            format!("2|OwnerIndex=1|OwnerPartId=1|Designator=2|Name={name}|Location.X=90|Location.Y=100|PinLength=10|PinConglomerate=4\n"),
            "17|Location.X=300|Location.Y=300|Text=GND\n".to_owned(),
            wire(100, 100, 200, 100),
        ]
        .concat();
        let sheet = drawn(&[("X1", 100, 100), ("C1", 200, 100), ("G1", 300, 300)], &rest);
        nets(&design("", &[("a", sheet)]))
    };
    let of = |name: &str, part: &str| hidden(name).iter().find(|n| n.contains(part)).cloned().unwrap();
    assert!(of("GND", "G1").contains("X1"));
    assert!(!of("GND", "C1").contains("G1"));
    // One that names no supply is a pin like any other.
    assert!(!of("OSC", "G1").contains("X1"));
}

#[test]
fn what_touches_joins_and_what_crosses_does_not() {
    let rest = [
        wire(100, 100, 200, 100),
        // Ends on the first wire, a third of a step off.
        "27|LocationCount=2|X1=150|Y1=100|Y1_Frac=30000|X2=150|Y2=200\n".to_owned(),
        // Crosses the first.
        wire(120, 50, 120, 150),
        // Crosses with a junction.
        wire(180, 50, 180, 150),
        "29|Location.X=180|Location.Y=100\n".to_owned(),
    ]
    .concat();
    let parts = [
        ("A1", 100, 100),
        ("B1", 150, 200),
        ("C1", 120, 50),
        ("D1", 180, 50),
        ("E1", 300, 300),
        ("F1", 300, 300),
    ];
    let d = design("", &[("a", drawn(&parts, &rest))]);
    assert_eq!(nets(&d), ["NetA1_1: A1 B1 D1", "NetC1_1: C1", "NetE1_1: E1 F1"]);
}

/// Two sheets with a label, a power port and a port of the same names on both.
fn two_sheets(mode: u8) -> Vec<String> {
    let of = |n: &str| {
        let names = [format!("A{n}"), format!("B{n}"), format!("C{n}")];
        let parts = [
            (names[0].as_str(), 100, 100),
            (names[1].as_str(), 100, 200),
            (names[2].as_str(), 100, 300),
        ];
        drawn(
            &parts,
            "25|Text=sig|Location.X=100|Location.Y=100
            17|Text=GND|Location.X=100|Location.Y=200
            18|Name=IN|Location.X=100|Location.Y=300|Width=50",
        )
    };
    let options = format!("HierarchyMode={mode}\nAllowPortNetNames=1");
    nets(&design(&options, &[("a", of("1")), ("b", of("2"))]))
}

#[test]
fn the_scope_says_how_far_names_reach() {
    let flat = ["GND: B1 B2", "IN: C1 C2", "sig: A1", "sig_2: A2"];
    assert_eq!(two_sheets(0), flat, "automatic, without sheet entries");
    assert_eq!(two_sheets(1), flat);
    assert_eq!(
        two_sheets(2),
        ["GND: B1 B2", "IN: C1", "IN_2: C2", "sig: A1", "sig_2: A2"]
    );
    assert_eq!(two_sheets(3), ["GND: B1 B2", "IN: C1 C2", "sig: A1 A2"]);
    assert_eq!(
        two_sheets(4),
        [
            "GND: B1",
            "GND_2: B2",
            "IN: C1",
            "IN_2: C2",
            "sig: A1",
            "sig_2: A2"
        ]
    );
}

fn symbol(index: usize, name: &str, file: &str, entries: &str) -> String {
    let mut out = format!(
        "15|Location.X=200|Location.Y=300|XSize=80|YSize=200\n\
         32|OwnerIndex={index}|Text={name}\n33|OwnerIndex={index}|Text={file}.SchDoc\n"
    );
    for (k, entry) in entries.split_whitespace().enumerate() {
        out += &format!("16|OwnerIndex={index}|Name={entry}|DistanceFromTop={}\n", k + 1);
    }
    out
}

#[test]
fn a_repeated_sheet_has_parts_and_nets_of_its_own() {
    let cell = drawn(
        &[("R1", 100, 100), ("R2", 100, 200), ("R3", 100, 300)],
        "18|Name=IN|Location.X=100|Location.Y=100|Width=10
        18|Name=EN|Location.X=100|Location.Y=200|Width=10
        25|Text=BIAS|Location.X=100|Location.Y=300",
    );
    let parts = [("J1", 100, 290), ("J2", 100, 50), ("J3", 100, 280)];
    let rest = [
        symbol(10, "Repeat(CH,1,2)", "cell", "Repeat(IN) EN"),
        // A bus into the repeated entry, its members wired by their labels.
        "26|LocationCount=2|X1=150|Y1=290|X2=200|Y2=290\n25|Text=S[1..2]|Location.X=170|Location.Y=290\n"
            .to_owned(),
        "25|Text=S1|Location.X=100|Location.Y=290\n25|Text=S2|Location.X=100|Location.Y=50\n".to_owned(),
        wire(100, 280, 200, 280),
    ]
    .concat();
    let d = design(
        "HierarchyMode=2",
        &[("top", drawn(&parts, &rest)), ("cell", cell)],
    );
    assert_eq!(
        nets(&d),
        [
            "BIAS_CH1: R3_CH1",
            "BIAS_CH2: R3_CH2",
            "NetJ3_1: J3 R2_CH1 R2_CH2",
            "S1: J1 R1_CH1",
            "S2: J2 R1_CH2"
        ]
    );
}

#[test]
fn a_bus_carries_members_from_sheet_to_sheet() {
    let one = |part: &str, other: &str| {
        drawn(
            &[(part, 100, 100), (other, 100, 120)],
            "26|LocationCount=2|X1=150|Y1=50|X2=150|Y2=200
            18|Name=D[0..1]|Location.X=150|Location.Y=200|Width=20
            25|Text=D0|Location.X=100|Location.Y=100
            25|Text=D1|Location.X=100|Location.Y=120",
        )
    };
    let d = design(
        "HierarchyMode=1",
        &[("a", one("A1", "A2")), ("b", one("B1", "B2"))],
    );
    assert_eq!(nets(&d), ["D0: A1 B1", "D1: A2 B2"]);
}

#[test]
fn a_harness_carries_its_members_and_nested_ones() {
    // Two sheets with a connector whose bundle leaves by the port BUS; its member CLK is a signal, SUB is a bundle.
    let side = |a: &str, b: &str| {
        drawn(
            &[(a, 160, 290), (b, 460, 290)],
            "18|Name=BUS|Location.X=100|Location.Y=280|Width=-50|HarnessType=T
            215|Location.X=100|Location.Y=300|XSize=60|YSize=40|PrimaryConnectionPosition=20
            216|Name=CLK|DistanceFromTop=1
            216|Name=SUB|DistanceFromTop=2|HarnessType=U
            215|Location.X=400|Location.Y=300|XSize=60|YSize=40|PrimaryConnectionPosition=20
            216|Name=CLK|DistanceFromTop=1
            218|LocationCount=2|X1=160|Y1=280|X2=400|Y2=280",
        )
    };
    let d = design(
        "HierarchyMode=1",
        &[("a", side("A1", "A2")), ("b", side("B1", "B2"))],
    );
    assert_eq!(nets(&d), ["NetA1_1: A1 B1", "NetA2_1: A2 B2"]);
}

#[test]
fn names_of_channels() {
    assert_eq!(in_channel("$Component_$RoomName", "R5", 2, "MPPT2"), "R5_MPPT2");
    assert_eq!(
        in_channel("$ComponentPrefix_$ChannelIndex_$ComponentIndex", "R5", 2, "X"),
        "R_2_5"
    );
    assert_eq!(in_channel("$Component$ChannelAlpha", "C12", 3, "X"), "C12C");
    assert_eq!((letter(1), letter(27)), ("A".to_owned(), "[".to_owned()));
    assert_eq!(with_suffix("HV_P", "_3"), "HV_3_P");
    assert!(designator_key("R9") < designator_key("R11"));
    assert!(designator_key("SUMPB_U1") < designator_key("SUMPBX_C1"));
}

#[test]
fn symbols_can_leave_out_the_ending_and_circles_end() {
    let cell = drawn(
        &[("R1", 100, 100)],
        "18|Name=IN|Location.X=100|Location.Y=100|Width=10",
    );
    let top = symbol(4, "U", "cell", "IN").replace("cell.SchDoc", "cell");
    let top = drawn(&[("J1", 200, 290)], &top);
    let d = design("HierarchyMode=2", &[("top", top), ("cell", cell)]);
    assert_eq!(nets(&d), ["NetJ1_1: J1 R1"]);
    let round = |other: &str, part: &str| drawn(&[(part, 100, 100)], &symbol(4, "U", other, ""));
    let d = design("", &[("a", round("b", "A1")), ("b", round("a", "B1"))]);
    assert_eq!(d.instances.len(), 4);
}
