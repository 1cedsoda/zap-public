use crate::gerber::tests::{board, design, footprints};
use crate::gerber::{FabInput, Options, export};

fn netlist() -> String {
    let (d, b, f) = (design(), board(), footprints());
    let fab = export(&FabInput::new("demo", &d, &b, &f), &Options::default());
    let file = fab
        .files
        .iter()
        .find(|f| f.name == "demo-netlist.ipc")
        .expect("netlist");
    String::from_utf8(file.bytes.clone()).expect("utf-8")
}

#[test]
fn header_records_and_end() {
    let text = netlist();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("C  IPC-D-356A"), "{text}");
    assert!(lines.contains(&"P  UNITS CUST 1"), "{text}");
    assert!(lines.contains(&"P  JOB   demo"), "{text}");
    assert_eq!(lines.last(), Some(&"999"));
    let records: Vec<&str> = lines.iter().copied().filter(|l| l.starts_with('3')).collect();
    // Two pads each of r1, r2 and the header; r3 is not placed.
    assert_eq!(records.len(), 6, "{text}");
    assert!(records.iter().all(|r| r.len() == 74), "fixed columns: {text}");
}

#[test]
fn pads_carry_net_side_hole_and_mask() {
    let text = netlist();
    let find = |reference: &str, pad: &str| -> &str {
        let key = format!("{reference:<6}-{pad:<4}");
        text.lines()
            .find(|l| l.get(20..31) == Some(key.as_str()))
            .unwrap_or_else(|| panic!("{key}: {text}"))
    };
    let r1 = find("r1", "1");
    assert_eq!(&r1[..3], "327");
    assert_eq!(r1[3..17].trim_end(), "sig");
    assert_eq!(&r1[38..41], "A01", "{r1}");
    assert!(r1.ends_with(" S2"), "top pad, bottom covered: {r1}");
    let r2 = find("r2", "1");
    assert_eq!(&r2[38..41], "A02", "{r2}");
    assert!(r2.ends_with(" S1"), "{r2}");
    let j1 = find("j1", "1");
    assert_eq!(&j1[..3], "317");
    assert_eq!(j1[3..17].trim_end(), "sig");
    assert_eq!(&j1[32..33], "D", "{j1}");
    assert_eq!(&j1[37..41], "PA00", "{j1}");
    assert!(j1.ends_with(" S0"), "{j1}");
    assert_eq!(find("j1", "2")[3..17].trim_end(), "j1.p2");
}
