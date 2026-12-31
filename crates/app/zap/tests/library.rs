// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap library` as a person runs it, with a folder of files in KiCad's format: a part becomes modules of a package in the
//! project that build, say where they come from, and stay out of a release until somebody checked them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Desk(PathBuf);

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("library").join(name);
        let _ = fs::remove_dir_all(&dir);
        let desk = Desk(dir);
        desk.write("shop/Reg.kicad_sym", SYMBOL);
        desk.write("shop/Pkg.pretty/SOT.kicad_mod", FOOTPRINT);
        desk.write("shop/LICENSE.md", "Share alike.\n");
        desk.write("board/zap.toml", "[package]\nname = \"board\"\n");
        desk.write("board/src/main.zap", MAIN);
        desk
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }

    /// The exit code and everything it said.
    fn zap(&self, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zap"));
        let command = command.args(args).current_dir(self.0.join("board"));
        let out = command
            .env("ZAP_PACKAGES", self.0.join("cache/packages"))
            .env("ZS_HOME", self.0.join("sourcing"))
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|t| String::from_utf8(t).unwrap());
        (out.status.code().unwrap(), said.concat())
    }

    fn add(&self, id: &str) -> String {
        let args = ["library", "add", id, "--from", "../shop", "--source", "snapmagic"];
        let (code, said) = self.zap(&args);
        assert_eq!(code, 0, "{said}");
        said
    }
}

const SYMBOL: &str = r#"(kicad_symbol_lib (version 20251024)
 (symbol "LDO-3.3"
  (property "Reference" "U") (property "Value" "LDO-3.3") (property "Footprint" "SOT")
  (property "Description" "A regulator") (property "ki_keywords" "ldo fixed")
  (symbol "LDO-3.3_0_1" (rectangle (start -5.08 5.08) (end 5.08 -5.08) (stroke (width 0.254)) (fill (type background))))
  (symbol "LDO-3.3_1_1"
   (pin power_in line (at -7.62 2.54 0) (length 2.54) (name "VIN") (number "1"))
   (pin power_in line (at 0 -7.62 90) (length 2.54) (name "GND") (number "2"))
   (pin power_out line (at 7.62 2.54 180) (length 2.54) (name "VOUT") (number "3"))))
 (symbol "Bridge"
  (pin_names (hide yes)) (property "Value" "Bridge")
  (symbol "Bridge_0_1"
   (polyline (pts (xy -2.54 0) (xy 0 2.54) (xy 2.54 0) (xy -2.54 0)) (stroke (width 0)) (fill (type outline)))
   (circle (center 0 0) (radius 3.81) (stroke (width 0.254)) (fill (type none)))
   (arc (start -3.81 0) (mid 0 3.81) (end 3.81 0) (stroke (width 0.254)) (fill (type none))))
  (symbol "Bridge_1_1"
   (pin passive line (at -5.08 0 0) (length 2.54) (name "A") (number "1"))
   (pin passive line (at 5.08 0 180) (length 2.54) (name "K") (number "2"))
   (pin passive line (at 0 5.08 270) (length 2.54) (name "G") (number "3")))))"#;

const FOOTPRINT: &str = r#"(footprint "SOT" (layer "F.Cu") (descr "Three pins")
 (fp_line (start -1 -1) (end 1 -1) (layer "F.SilkS") (stroke (width 0.12)))
 (fp_rect (start -2 -2) (end 2 2) (layer "F.CrtYd") (stroke (width 0.05)))
 (pad "1" smd roundrect (at -1 -0.95) (size 1.2 0.6) (layers "F.Cu" "F.Mask" "F.Paste") (roundrect_rratio 0.25))
 (pad "2" smd rect (at -1 0.95) (size 1.2 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
 (pad "3" smd oval (at 1 0 90) (size 1.2 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
 (pad "" np_thru_hole circle (at 0 0) (size 0.5 0.5) (drill 0.5) (layers "*.Cu" "*.Mask")))"#;

const MAIN: &str = "use std::electrical::*
use std::package::Package
use snapmagic::ldo_3_3::LDO_3_3
use snapmagic::bridge::Bridge
use snapmagic::sot_package::SOT_Package

module Main() {
  net vin is Supply
  net vout is Supply
  net gnd is Return
  let u = LDO_3_3() { vin: vin, gnd: gnd, vout: vout }
  let d = Bridge(package: Custom(SOT_Package())) { a: vin, k: vout, g: gnd }
}
context Default { root: Main() }
context Series {
  root: Main()
  release: true
}
";

#[test]
fn a_part_from_outside_builds_and_says_where_it_comes_from() {
    let desk = Desk::new("adds");
    let said = desk.add("LDO-3.3");
    assert!(
        said.contains("status checked") && said.contains("use snapmagic::ldo_3_3::LDO_3_3"),
        "{said}"
    );
    let said = desk.add("Bridge");
    assert!(said.contains("status imported"), "{said}");

    let manifest = desk.read("board/zap.toml");
    assert!(
        manifest.contains("snapmagic = { path = \"lib/snapmagic\" }"),
        "{manifest}"
    );
    assert_eq!(desk.read("board/lib/snapmagic/LICENSE.md"), "Share alike.\n");
    let part = desk.read("board/lib/snapmagic/src/ldo_3_3.zap");
    assert!(
        part.contains("  limits(unknown)\n") && part.contains("CC-BY-SA-4.0"),
        "{part}"
    );
    let lock = desk.read("board/zap.lock/packages.toml");
    assert!(lock.contains("lib/snapmagic"), "{lock}");

    let (code, said) = desk.zap(&["check"]);
    assert_eq!(code, 0, "{said}");
    for code in ["package.", "symbol.", "deps.", "project."] {
        assert!(!said.contains(code), "{said}");
    }
    let (code, said) = desk.zap(&["parts", "u"]);
    assert_eq!(code, 0, "{said}");
    for expected in [
        "from snapmagic Reg:LDO-3.3",
        "package from snapmagic Pkg:SOT",
        "pins and pads compared",
        "limits     unknown; nothing says what it bears at vin, vout",
    ] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
}

#[test]
fn a_release_takes_what_was_compared_and_refuses_what_was_only_taken_over() {
    let desk = Desk::new("release");
    desk.add("LDO-3.3");
    desk.add("Bridge");
    let (code, said) = desk.zap(&["check", "--context", "Series"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("release.unverified") && said.contains("`Bridge` is taken from snapmagic"),
        "{said}"
    );
    assert!(!said.contains("`LDO_3_3` is taken from"), "{said}");

    let path = "board/lib/snapmagic/src/bridge.zap";
    let verified = desk.read(path).replace(
        "status: imported",
        "status: verified { by: \"charlie\", on: 2026-12-28 }",
    );
    desk.write(path, &verified);
    let (_, said) = desk.zap(&["check", "--context", "Series"]);
    assert!(!said.contains("release.unverified"), "{said}");
    // It is another package than the locked one until somebody locks it, and no later import undoes it.
    assert!(said.contains("deps.changed"), "{said}");
    let said = desk.add("Bridge");
    assert!(said.contains("left as it is"), "{said}");
    assert_eq!(desk.read(path), verified);
}

/// The board of `tests/fixtures/regulator-board` around an imported regulator.
const SENSOR: &str = "use std::units::*
use std::electrical::*
use std::design::*
use std::iface::{ I2C, Power }
use std::connector::PinHeader
use std::parts::Tmp1075
use std::passive::{ Capacitor, Resistor }
use snapmagic::ldo_3_3::LDO_3_3

module Main() {
  net vbus is Supply
  net v3 is Supply
  net gnd is Return
  let usb = Power { vcc: vbus, gnd: gnd, voltage: 5V ± 5% }
  let rail = Power { vcc: v3, gnd: gnd }
  let bus = I2C { speed: 100kHz }
  let I2C { sda, scl, .. } = bus
  let ldo = LDO_3_3() { vin: vbus, vout: v3, gnd: gnd }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R) { a: vbus, b: gnd }
  purpose(c_in, Decoupling(ldo.vin))
  let sensor = Tmp1075() { pwr: rail, i2c: bus, a0: gnd, a1: gnd, a2: gnd, alert: nc }
  let c_sensor = Capacitor(value: 100nF ± 10%, v_rated: >= 10V, dielectric: X7R) { a: v3, b: gnd }
  purpose(c_sensor, Decoupling(sensor.pwr.vcc))
  let r_sda = Resistor(value: 4.7kΩ ± 5%) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let r_scl = Resistor(value: 4.7kΩ ± 5%) { a: v3, b: scl }
  purpose(r_scl, PullUp(scl))
  let j_out = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, v3, sda, scl] }
}
context Default { root: Main() }
context Series {
  root: Main()
  release: true
}
";

#[test]
fn a_part_without_limits_stops_a_release_and_with_them_the_faults_of_the_trial_are_found() {
    let desk = Desk::new("limits");
    desk.add("LDO-3.3");
    desk.write("board/src/main.zap", SENSOR);
    let found = |context: &str| {
        let (code, said) = desk.zap(&["check", "--context", context]);
        (code, said)
    };
    let (code, said) = found("Default");
    assert_eq!(code, 0, "{said}");
    assert_eq!(said.matches("warning[limits.unknown]").count(), 1, "{said}");
    let (code, said) = found("Series");
    assert_eq!(code, 1, "{said}");
    assert_eq!(said.matches("error[limits.unknown]").count(), 1, "{said}");
    let (code, said) = desk.zap(&["ready", "--context", "Default"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("limits.unknown") && said.contains("ds page 4"),
        "{said}"
    );
    let too_much = SENSOR.replace("voltage: 5V ± 5%", "voltage: 12V ± 5%");
    desk.write("board/src/main.zap", &too_much);
    let (_, said) = found("Default");
    assert!(!said.contains("erc.abs_max"), "nobody could know: {said}");

    // What a person reads in the datasheet.
    let path = "board/lib/snapmagic/src/ldo_3_3.zap";
    let limits = "require(vin, voltage: <= 6.5V, level: abs_max, because: \"ds page 4\")
  require(vin, voltage: 2.5V .. 6V, because: \"ds page 5\")
  provide(vout, voltage: 3.3V ± 1.5%, current: <= 600mA, because: \"ds page 5\")
  vout.voltage = 3.3V ± 1.5%
  limits(datasheet(\"ds pages 4 and 5\"))";
    let part = desk.read(path);
    let part = part.replacen("\n  limits(unknown)\n", &format!("\n  {limits}\n"), 1);
    let part = part.replacen(
        "use std::package::*\n",
        "use std::package::*\nuse std::units::*\n",
        1,
    );
    desk.write(path, &part);
    desk.write("board/src/main.zap", SENSOR);
    let (code, said) = found("Series");
    assert!(!said.contains("limits.unknown"), "{said}");
    assert_eq!(code, 0, "{said}");
    let (_, said) = desk.zap(&["parts", "ldo"]);
    assert!(
        said.contains("limits     datasheet: ds pages 4 and 5\n"),
        "{said}"
    );

    let pull_up =
        "  let r_scl = Resistor(value: 4.7kΩ ± 5%) { a: v3, b: scl }\n  purpose(r_scl, PullUp(scl))\n";
    for (from, to, code) in [
        (pull_up, "", "warning[erc.obligation]"),
        ("voltage: 5V ± 5%", "voltage: 12V ± 5%", "error[erc.abs_max]"),
        ("pwr: rail, i2c", "i2c", "error[connect.unmatched]"),
        ("vout: v3", "vout: vbus", "error[field.empty]"),
    ] {
        let faulty = SENSOR.replacen(from, to, 1);
        assert_ne!(faulty, SENSOR);
        assert!(!said.contains(code), "{code}: {said}");
        desk.write("board/src/main.zap", &faulty);
        let (_, said) = found("Default");
        assert!(said.contains(code), "{code}: {said}");
    }
}

#[test]
fn a_search_reads_a_folder_and_the_terms_are_told() {
    let desk = Desk::new("search");
    let (code, said) = desk.zap(&["library", "search", "ldo", "regulator", "--from", "../shop"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("Reg:LDO-3.3 (part)") && !said.contains("Bridge"),
        "{said}"
    );
    assert_eq!(
        desk.zap(&["library", "search", "nothing", "--from", "../shop"]).0,
        1
    );
    let (_, said) = desk.zap(&["library", "sources"]);
    assert!(
        said.contains("snapmagic") && said.contains("forbid programs"),
        "{said}"
    );
    let (code, said) = desk.zap(&["library", "add", "Bridg", "--from", "../shop"]);
    assert!(code == 1 && said.contains("did you mean Reg:Bridge"), "{said}");
    let (code, said) = desk.zap(&["library", "add", "Bridge", "--from", "../shop", "--source", "std"]);
    assert_ne!(code, 0, "{said}");
}

#[test]
fn a_download_of_one_part_needs_no_name() {
    let desk = Desk::new("download");
    desk.write("one/Pkg.kicad_mod", FOOTPRINT);
    let (code, said) = desk.zap(&["library", "add", "--from", "../one"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("use local::pkg_package::Pkg_Package"), "{said}");
    // One file does as well as its folder.
    let (code, said) = desk.zap(&["library", "add", "--from", "../one/Pkg.kicad_mod"]);
    assert_eq!(code, 0, "{said}");

    let (code, said) = desk.zap(&["library", "add", "--from", "../shop"]);
    assert!(
        code == 1 && said.contains("name one of Reg:LDO-3.3, Reg:Bridge"),
        "{said}"
    );
    desk.write("none/readme.txt", "Nothing.");
    let (code, said) = desk.zap(&["library", "add", "--from", "../none"]);
    assert!(code == 1 && said.contains("in a format that is read"), "{said}");
}

/// A part of ZapSourcing is Zap source already. Its limits come along, so that a rail it does not bear is an error.
#[test]
fn a_part_of_zapsourcing_brings_its_limits() {
    let desk = Desk::new("zapsourcing");
    let shelf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zapsourcing");
    let from = shelf.to_str().unwrap();
    let (code, said) = desk.zap(&["library", "search", "ap2112k", "--from", from]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("Diodes Incorporated:AP2112K-3.3TRG1"), "{said}");
    let (code, said) = desk.zap(&["library", "add", "AP2112K-3.3TRG1", "--from", from]);
    assert_eq!(code, 0, "{said}");
    let name = "AP2112K_3_3TRG1_Diodes_Incorporated";
    let module = "board/lib/zapsourcing/src/ap2112k_3_3trg1_diodes_incorporated.zap";
    assert!(said.contains(&format!("::{name}")), "{said}");
    assert!(desk.read(module).contains("limits(datasheet("));

    let main = |volts: &str| {
        format!(
            "use std::electrical::*\nuse std::units::*\nuse zapsourcing::ap2112k_3_3trg1_diodes_incorporated::{name}\n\n\
             module Main() {{\n  net rail is Supply\n  net gnd is Return\n  net out is Supply\n  provide(rail, voltage: {volts})\n  provide(gnd, voltage: 0V)\n  \
             let u1 = {name}() {{ vin: rail, en: rail, gnd: gnd, vout: out }}\n}}\ncontext Default {{ root: Main() }}\n"
        )
    };
    desk.write("board/src/main.zap", &main("12V"));
    let (code, said) = desk.zap(&["check"]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("erc.abs_max"), "{said}");
    desk.write("board/src/main.zap", &main("5V"));
    let (_, said) = desk.zap(&["check"]);
    assert!(
        !said.contains("erc.abs_max") && !said.contains("erc.range"),
        "{said}"
    );

    // What somebody changed stays, until an update is asked for.
    let written = desk.read(module);
    desk.write(module, &written.replace("6.5V", "7V"));
    let again = ["library", "add", "AP2112K-3.3TRG1", "--from", from];
    let (code, said) = desk.zap(&again);
    assert!(code == 0 && said.contains("left as it is"), "{said}");
    let (code, said) = desk.zap(&[&again[..], &["--update"]].concat());
    assert!(code == 0 && said.contains("replaced"), "{said}");
    assert_eq!(desk.read(module), written);
    // Another part under the name of this one is not passed off as it.
    desk.write(
        module,
        &written.replace("part_7qff9c872hcbngw8fv0tntsv8h", "part_other"),
    );
    let (code, said) = desk.zap(&again);
    assert!(
        code != 0 && said.contains("is the part `part_other` already"),
        "{said}"
    );
}

/// The maker's regulator is in std, read against its datasheet by a person: the library does not offer a second one.
#[test]
fn a_part_that_std_has_is_not_taken_from_zapsourcing() {
    let desk = Desk::new("in_std");
    let shelf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zapsourcing");
    for file in ["index.json", "src/ap2112k_3_3trg1_diodes_incorporated.zap"] {
        let text = fs::read_to_string(shelf.join(file)).unwrap();
        desk.write(&format!("sourcing/library/{file}"), &text);
    }
    let there = "use std::parts::Ap2112k33";
    let (code, said) = desk.zap(&["library", "search", "ap2112k", "--source", "zapsourcing"]);
    assert!(code == 0 && said.contains(there), "{said}");
    let (code, said) = desk.zap(&["library", "add", "AP2112K-3.3TRG1", "--source", "zapsourcing"]);
    assert!(code == 1 && said.contains(there), "{said}");
    assert!(!desk.0.join("board/lib").exists());
}
