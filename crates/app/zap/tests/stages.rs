// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Production stages and library layers on `examples/sensor-node`: the context `Pilot` divides the parts between
//! JLCPCB and a person, each with their own stock, and a part of the project stands for the one of std.

use crate::common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{Run, zap};
use zap_solvers::solver::PinFile;
use zap_solvers::supply::pinned::supply_of_result;
use zap_solvers::supply::{Lock, LockedOffer, LockedPart};

const BY_HAND: [&str; 3] = ["J1", "J2", "U5"];
const SELECT: &str = "zap.lock/select/Main.toml";

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if !path.is_dir() {
            fs::copy(&path, &target).unwrap();
        } else if path.file_name().unwrap() != "out" {
            copy(&path, &target);
        }
    }
}

fn sensor_node(name: &str) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy(&example, &dir);
    dir
}

fn run(dir: &Path, args: &[&str]) -> Run {
    zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

fn done(dir: &Path, args: &[&str]) -> Run {
    let run = run(dir, args);
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The parts pinned for `Pilot`.
fn locked(dir: &Path) -> Lock {
    let file = PinFile::from_text(&read(dir.join(SELECT))).unwrap();
    let claim = file.for_user("Pilot").unwrap();
    let pins = claim.read::<LockedPart>().unwrap();
    let mut lock = Lock::new(10);
    lock.layers = supply_of_result(&claim.from).1;
    let parts = pins.results().map(|(path, part)| (path.to_owned(), part.clone()));
    lock.parts = parts.collect();
    lock
}
/// The references in the column `name` of a parts list or placement file.
fn references(csv: &str, name: &str) -> Vec<String> {
    let row = |line: &str| -> Vec<String> {
        let mut quoted = false;
        let split = line.split(|c| {
            quoted ^= c == '"';
            c == ',' && !quoted
        });
        split.map(|cell| cell.trim_matches('"').to_owned()).collect()
    };
    let mut lines = csv.lines();
    let at = row(lines.next().unwrap()).iter().position(|c| c == name).unwrap();
    let cells = lines.map(|l| row(l)[at].clone());
    cells
        .flat_map(|cell| cell.split([' ', ',']).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

#[test]
fn the_parts_are_divided_between_jlcpcb_and_a_person() {
    let dir = sensor_node("stages-pilot");
    done(&dir, &["lock", "--context", "Pilot"]);
    let out = dir.join("out/Pilot");
    done(&dir, &["export", "--context", "Pilot", "--fab"]);
    let all = references(&read(out.join("fab/sensor-node-bom.csv")), "References");
    let smt = references(&read(out.join("smt/bom.csv")), "Designator");
    let hand = references(&read(out.join("hand/bom.csv")), "References");
    assert_eq!(
        hand.iter().collect::<BTreeSet<_>>(),
        BY_HAND.map(str::to_owned).iter().collect()
    );
    // Every part once: the union is the parts list, and nobody has a part of the other.
    let mut union = [smt.clone(), hand].concat();
    let mut all = all;
    union.sort();
    all.sort();
    assert_eq!(union, all);
    let mut placed = references(&read(out.join("smt/cpl.csv")), "Designator");
    let mut listed = smt;
    placed.sort();
    listed.sort();
    assert_eq!(placed, listed);

    // What the PDF says is text in it, drawn as Helvetica.
    let sheet = String::from_utf8_lossy(&fs::read(out.join("hand/sheet.pdf")).unwrap()).into_owned();
    for text in [
        "J1",
        "J2",
        "U5",
        "GCT USB4105-GF-A-120",
        "TMP1075DR",
        "shelf/lab-berlin",
    ] {
        assert!(
            sheet.contains(&format!("({text}")) || sheet.contains(text),
            "no {text}"
        );
    }
    assert!(!sheet.contains("RP2040"));

    // Without the stage by hand its files go away.
    done(&dir, &["lock", "--context", "UsbOnly"]);
    done(&dir, &["export", "--context", "UsbOnly", "--fab"]);
    assert!(dir.join("out/UsbOnly/smt/bom.csv").is_file());
    assert!(!dir.join("out/UsbOnly/hand").exists());
}

#[test]
fn each_stage_buys_from_its_own_stock() {
    let dir = sensor_node("stages-stock");
    done(&dir, &["lock", "--context", "Pilot", "--update"]);
    let lock = locked(&dir);
    let layers: Vec<&String> = lock.layers.keys().collect();
    assert_eq!(
        layers,
        ["jlcpcb", "jlcpcb_private/account-main", "shelf/lab-berlin"]
    );
    let offer = |part: &str, of: fn(&LockedOffer) -> String| lock.parts[part].offer.as_ref().map(of);
    let layer = |part: &str| offer(part, |o| o.layer.clone());
    let price = |part: &str| offer(part, |o| o.unit_price.to_string());
    // The account has enough of these, at the price paid.
    assert_eq!(layer("ldo").as_deref(), Some("jlcpcb_private/account-main"));
    assert_eq!(price("ldo").as_deref(), Some("0.0912"));
    assert_eq!(price("mcu").as_deref(), Some("0.8"));
    // Of this one it has 6, and ten boards need more.
    assert_eq!(layer("c_mcu").as_deref(), Some("jlcpcb"));
    // The person has them on the shelf and buys none.
    for part in ["j_usb", "sensor"] {
        assert_eq!(layer(part), None, "{part}");
        assert_eq!(
            lock.parts[part].shelves,
            [("shelf/lab-berlin".to_owned(), 10)].into()
        );
    }
    let why = done(
        &dir,
        &["select", "--context", "Pilot", "--update", "--explain", "ldo"],
    )
    .out;
    assert!(
        why.contains("0.0912 USD each for 10 at JLCPCB (jlcpcb_private/account-main)"),
        "{why}"
    );
    done(&dir, &["check", "--context", "Pilot"]);
    let priced = done(&dir, &["supply", "price", "--context", "Pilot"]).out;
    assert!(priced.contains("on hand"), "{priced}");
}

#[test]
fn an_account_csv_becomes_a_layer_that_selection_uses() {
    let dir = sensor_node("stages-account");
    fs::remove_dir_all(dir.join("supply/jlcpcb_private")).unwrap();
    let missing = run(&dir, &["lock", "--context", "Pilot"]);
    assert_eq!(missing.code, 1, "{}", missing.err);
    let said = format!("{}{}", missing.out, missing.err);
    assert!(
        said.contains("supply.missing") && said.contains("account-main"),
        "{said}"
    );
    let checked = run(&dir, &["check", "--context", "Pilot"]);
    assert_ne!(checked.code, 0);

    let import = ["supply", "import", "supply/lists/account-main.csv"];
    let to = ["--layer", "jlcpcb_private/account-main", "--date", "2026-12-18"];
    done(&dir, &[&import[..], &to].concat());
    done(&dir, &["lock", "--context", "Pilot", "--update"]);
    let lock = read(dir.join(SELECT));
    assert!(lock.contains("layer = \"jlcpcb_private/account-main\""), "{lock}");
    let refused = run(&dir, &[&import[..], &["--layer", "jlcpcb"]].concat());
    assert_ne!(refused.code, 0);
}

const OWN_PARTS: &str = "use std::electrical::*
use std::package::*
use std::iface::{Power, I2C}
use std::parts::PartId

/// Our own drawing of the sensor, with two address pins the wrong way round.
component OwnSensor(
  part: PartId = PartId { manufacturer: \"Texas Instruments\", mpn: \"TMP1075DR\" },
  package: Package = Soic(8),
  pads: {Pin: PadId} = {i2c.sda: 1, i2c.scl: 2, alert: 3, pwr.gnd: 4, a2: 5, a1: 7, a0: 6, pwr.vcc: 8},
) {
  port pwr: Power
  port i2c: I2C
  port alert: Net
  port a0: Net
  port a1: Net
  port a2: Net
}
";

#[test]
fn a_part_of_the_project_stands_for_the_one_of_std() {
    let dir = sensor_node("stages-library");
    fs::write(dir.join("src/parts.zap"), OWN_PARTS).unwrap();
    let main = dir.join("src/main.zap");
    fs::write(&main, format!("{}\nuse ./parts::OwnSensor\n", read(main.clone()))).unwrap();
    done(&dir, &["lock", "--context", "Pilot"]);
    let checked = run(&dir, &["check", "--context", "Pilot"]);
    let said = format!("{}{}", checked.out, checked.err);
    assert!(said.contains("warning[library.pins]"), "{said}");
    assert!(said.contains("`a0` is on pad 6, there on pad 7"), "{said}");
    assert_eq!(locked(&dir).parts["sensor"].def, "OwnSensor");

    // Std first: then the part of the project is one nobody uses.
    let contexts = dir.join("src/contexts.zap");
    let text = read(contexts.clone()).replace(
        "quantity: 10 | 30",
        "quantity: 10 | 30\n  libraries: [generic, project]",
    );
    fs::write(&contexts, text).unwrap();
    done(&dir, &["lock", "--context", "Pilot"]);
    assert_eq!(locked(&dir).parts["sensor"].def, "Tmp1075");
}

#[test]
fn stages_that_share_a_shelf_divide_it() {
    let dir = sensor_node("stages-shelf");
    // One pull-up by hand from the shelf alone, the other one by JLCPCB, which gets what we have and buys the rest.
    let contexts = dir.join("src/contexts.zap");
    let text = read(contexts.clone())
        .replace(
            "parts: all - [j_usb, j_uart, sensor])",
            "parts: all - [j_usb, j_uart, sensor, r_sda], stock: consigned)",
        )
        .replace(
            "parts: [j_usb, j_uart, sensor],",
            "parts: [j_usb, j_uart, sensor, r_sda],",
        );
    assert_eq!(text.matches("r_sda").count(), 2);
    fs::write(&contexts, text).unwrap();
    let list = dir.join("shelf.csv");
    let had = read(dir.join("supply/lists/lab-berlin.csv"));
    fs::write(&list, format!("{}\n0402WGF4701TCE,14,Uniroyal\n", had.trim_end())).unwrap();
    let to = ["--layer", "shelf/lab-berlin", "--date", "2026-12-19"];
    done(&dir, &[&["supply", "import", "shelf.csv"][..], &to].concat());

    done(&dir, &["lock", "--context", "Pilot", "--update"]);
    let lock = locked(&dir);
    let has = |part: &str| lock.parts[part].shelves.get("shelf/lab-berlin").copied();
    assert_eq!((has("r_sda"), has("r_scl")), (Some(10), Some(4)));
    assert!(lock.parts["r_sda"].offer.is_none());
    let bought = lock.parts["r_scl"].offer.as_ref().unwrap();
    assert_eq!(bought.layer, "jlcpcb");
    let checked = done(&dir, &["check", "--context", "Pilot"]);
    assert!(!checked.err.contains("lock.stale"), "{}", checked.err);

    // A lock again moves no piece.
    done(&dir, &["lock", "--context", "Pilot"]);
    assert_eq!(locked(&dir).parts, lock.parts);
}
