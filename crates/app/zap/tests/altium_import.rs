// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used)]
//! What `zap import altium` says of paths it cannot import. Real projects are imported by `tools/altium_projects.py`.

use std::fs;
use std::path::Path;

use zap::cli::{Env, run};

use crate::common;

fn import(cwd: &Path, args: &[&str]) -> (u8, String) {
    let env = Env {
        cwd: cwd.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let all = ["zap", "import", "altium"].iter().chain(args).copied();
    let code = run(all, &env, &mut out, &mut err);
    (code, String::from_utf8_lossy(&err).into_owned())
}

/// A sheet of parts with one pin (name, place of its tip) and other records.
fn sheet(parts: &[(&str, i64, i64)], rest: &str) -> String {
    let mut out = String::from(
        "|HEADER=Protel for Windows - Schematic Capture Ascii File Version 5.0\r\n|RECORD=31\r\n",
    );
    for (k, (name, x, y)) in parts.iter().enumerate() {
        let (owner, left) = (1 + 3 * k, x - 10);
        out += &format!(
            "|RECORD=1|LibReference=P|CurrentPartId=1|Location.X={left}|Location.Y={y}\r\n\
             |RECORD=2|OwnerIndex={owner}|OwnerPartId=1|Designator=1|Location.X={left}|Location.Y={y}|PinLength=10\r\n\
             |RECORD=34|OwnerIndex={owner}|Text={name}\r\n"
        );
    }
    let rest = rest.lines().map(str::trim).filter(|l| !l.is_empty());
    out + &rest.map(|l| format!("|RECORD={l}\r\n")).collect::<String>()
}

/// A symbol whose entries are at its left, ten below each other.
fn symbol(index: usize, (x, y): (i64, i64), name: &str, file: &str, entries: &[&str]) -> String {
    let mut out = format!(
        "15|Location.X={x}|Location.Y={y}|XSize=80|YSize=100\n32|OwnerIndex={index}|Text={name}\n\
         33|OwnerIndex={index}|Text={file}.SchDoc\n"
    );
    for (k, entry) in entries.iter().enumerate() {
        out += &format!("16|OwnerIndex={index}|Name={entry}|DistanceFromTop={}\n", k + 1);
    }
    out
}

/// A channel twice, a bus between two copies of a sheet and a harness between two of another.
fn sheets(at: &Path) {
    let first = 10;
    let top = [
        symbol(first, (200, 300), "Repeat(CH,1,2)", "cell", &["Repeat(IN)", "EN"]),
        "26|LocationCount=2|X1=150|Y1=290|X2=200|Y2=290
        25|Text=S[1..2]|Location.X=170|Location.Y=290
        25|Text=S1|Location.X=100|Location.Y=290
        25|Text=S2|Location.X=100|Location.Y=50
        27|LocationCount=2|X1=100|Y1=280|X2=200|Y2=280\n"
            .to_owned(),
        symbol(first + 10, (200, 600), "LEFT", "mem", &["D[0..1]"]),
        symbol(first + 14, (400, 600), "RIGHT", "mem", &["D[0..1]"]),
        "26|LocationCount=2|X1=200|Y1=590|X2=400|Y2=590\n".to_owned(),
        symbol(first + 19, (200, 800), "IO1", "io", &["BUS|HarnessType=T"]),
        symbol(first + 23, (400, 800), "IO2", "io", &["BUS|HarnessType=T"]),
        "218|LocationCount=2|X1=200|Y1=790|X2=400|Y2=790\n".to_owned(),
    ];
    let files = [
        (
            "top",
            sheet(
                &[("J1", 100, 290), ("J2", 100, 50), ("J3", 100, 280)],
                &top.concat(),
            ),
        ),
        (
            "cell",
            sheet(
                &[
                    ("R1", 100, 100),
                    ("R2", 100, 200),
                    ("R3", 100, 300),
                    ("R4", 50, 300),
                ],
                "18|Name=IN|Location.X=100|Location.Y=100|Width=10|IOType=2
                18|Name=EN|Location.X=100|Location.Y=200|Width=10
                25|Text=BIAS|Location.X=100|Location.Y=300
                25|Text=BIAS|Location.X=50|Location.Y=300",
            ),
        ),
        (
            "mem",
            sheet(
                &[("M1", 100, 100), ("M2", 100, 120)],
                "26|LocationCount=2|X1=150|Y1=50|X2=150|Y2=200
                18|Name=D[0..1]|Location.X=150|Location.Y=200|Width=20
                25|Text=D0|Location.X=100|Location.Y=100
                25|Text=D1|Location.X=100|Location.Y=120",
            ),
        ),
        (
            "io",
            sheet(
                &[("P1", 160, 290), ("P2", 160, 280)],
                "18|Name=BUS|Location.X=100|Location.Y=280|Width=-50|HarnessType=T
                215|Location.X=100|Location.Y=300|XSize=60|YSize=40|PrimaryConnectionPosition=20|HarnessType=T
                216|Name=CLK|DistanceFromTop=1
                216|Name=DAT|DistanceFromTop=2",
            ),
        ),
    ];
    let mut project = "[Design]\nHierarchyMode=2\n".to_owned();
    for (k, (name, text)) in files.iter().enumerate() {
        fs::write(at.join(format!("{name}.SchDoc")), text).unwrap();
        project += &format!("[Document{}]\nDocumentPath={name}.SchDoc\n", k + 1);
    }
    fs::write(at.join("sheets.PrjPcb"), project).unwrap();
}

#[test]
fn sheets_are_modules_with_the_nets_of_the_schematic() {
    let at = &Path::new(env!("CARGO_TARGET_TMPDIR")).join("altium_sheets");
    let _ = fs::remove_dir_all(at);
    fs::create_dir_all(at).unwrap();
    sheets(at);
    let (code, err) = import(at, &["sheets.PrjPcb", "--out", "out"]);
    assert_eq!(code, 0, "{err}");
    let read = |path: &str| fs::read_to_string(at.join("out/src").join(path)).unwrap();
    let main = read("main.zap");
    for line in [
        "let ch: [Cell; 2] = Cell() { en: net_j3_1, in_: [s1, s2] }",
        "net d: [Net; 2]",
        "let left = Mem() { d: d }",
        "let right = Mem() { d: d }",
        "let bus = T {}",
        "let io: [Io; 2] = Io()",
        "connect io[1].bus, bus",
    ] {
        assert!(main.contains(line), "{line}: {main}");
    }
    let cell = read("sheets/cell.zap");
    assert!(
        cell.contains("port in_: Net is Input") && cell.contains("  net bias\n"),
        "{cell}"
    );
    assert!(read("sheets/mem.zap").contains("port d: [Net; 2]"));
    assert!(read("sheets/io.zap").contains("port bus: T"));
    assert!(read("contexts.zap").contains("designate(ch[1].R1, \"R1_CH2\")"));

    let run = common::zap(&at.join("out"), &["build", "--netlist", "-"].map(str::to_owned));
    assert_eq!(run.code, 0, "{}", run.err);
    let nets: Vec<&str> = run.out.lines().collect();
    assert_eq!(
        nets,
        [
            "bus.clk: io[0].P1.p1, io[1].P1.p1",
            "bus.dat: io[0].P2.p1, io[1].P2.p1",
            "ch[0].bias: ch[0].R3.p1, ch[0].R4.p1",
            "ch[1].bias: ch[1].R3.p1, ch[1].R4.p1",
            "d[0]: left.M1.p1, right.M1.p1",
            "d[1]: left.M2.p1, right.M2.p1",
            "net_j3_1: J3.p1, ch[0].R2.p1, ch[1].R2.p1",
            "s1: J1.p1, ch[0].R1.p1",
            "s2: J2.p1, ch[1].R1.p1",
        ]
    );
}

#[test]
fn a_path_without_a_design_is_an_error_and_writes_nothing() {
    let at = &Path::new(env!("CARGO_TARGET_TMPDIR")).join("altium_import");
    let _ = fs::remove_dir_all(at);
    fs::create_dir_all(at.join("empty")).unwrap();
    fs::write(at.join("cut.PcbDoc"), b"not a compound file").unwrap();
    fs::write(at.join("lone.PrjPcb"), b"[Design]\nVersion=1.0\n").unwrap();
    fs::write(at.join("two.PrjPcb"), b"[Document1]\nDocumentPath=cut.PcbDoc\n").unwrap();

    for (args, says) in [
        (&["empty"][..], "There is no Altium project"),
        (&["lone.PrjPcb"][..], "There is no Altium project"),
        (&["cut.PcbDoc"][..], "could not be read"),
        (
            &["two.PrjPcb", "--board", "other.PcbDoc"][..],
            "no board of that name",
        ),
    ] {
        let (code, err) = import(at, args);
        assert_ne!(code, 0, "{args:?}");
        assert!(err.contains(says), "{args:?}: {err}");
    }
    assert!(!at.join("cut").exists() && !at.join("lone").exists());
}
