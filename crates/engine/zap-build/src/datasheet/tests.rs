use std::sync::Arc;

use zap_base::diag::{FileId, Severity};
use zap_base::world::{Date, MemoryWorld, Root, VPath, World};
use zap_lang::facts::release::Knowledge;
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;

use super::DATASHEET_UNCONFIRMED;
use super::check::{Document, Level, Report, Symbol, check};
use super::confirm::{Confirmations, record};
use super::facts::{Draft, Kind, drafts};
use super::page::{Column, Glyph, Page, Section, Unit};
use crate::{Build, BuildOptions, Checks};

const HASH: &str = "aa11";

/// Rows of cells, each with the place it begins at. Every letter is 5 wide, every row 20 below the last.
type Rows<'a> = &'a [&'a [(f32, &'a str)]];

fn page(number: u32, rows: Rows<'_>) -> Page {
    let mut glyphs = Vec::new();
    let mut y = 40.0;
    for row in rows {
        for (x, text) in *row {
            let mut x0 = *x;
            for char in text.chars() {
                glyphs.push(Glyph {
                    char,
                    x0,
                    x1: x0 + 5.0,
                    y,
                    size: 10.0,
                });
                x0 += 5.0;
            }
        }
        y += 20.0;
    }
    Page::of(number, 600.0, 800.0, glyphs)
}

struct Paper(Vec<Page>);

impl Document for Paper {
    fn hash(&self) -> &str {
        HASH
    }

    fn count(&self) -> u32 {
        u32::try_from(self.0.len()).unwrap()
    }

    fn page(&self, number: u32) -> Option<Page> {
        self.0.iter().find(|p| p.number == number).cloned()
    }
}

/// A regulator in two packages whose tables have the pins in another order, and its relative with 5 V.
fn paper() -> Paper {
    let first: Rows<'_> = &[
        &[(20.0, "Orderable"), (200.0, "R1-3.3TR"), (300.0, "SOT-23")],
        &[(20.0, "SOT-23"), (100.0, "SOT-89"), (200.0, "Name")],
        &[(35.0, "1"), (115.0, "1"), (200.0, "GND"), (300.0, "Ground")],
        &[(35.0, "2"), (115.0, "3"), (200.0, "VOUT"), (300.0, "Output")],
        &[(35.0, "3"), (115.0, "2"), (200.0, "VIN"), (300.0, "Input")],
    ];
    let second: Rows<'_> = &[
        &[(20.0, "Absolute Maximum Ratings")],
        &[(20.0, "Parameter"), (300.0, "Value"), (400.0, "Unit")],
        &[(20.0, "VIN Supply voltage"), (300.0, "6.5"), (400.0, "V")],
        &[(20.0, "VOUT Output voltage"), (300.0, "7"), (400.0, "V")],
        &[(20.0, "Recommended Operating Conditions")],
        &[
            (20.0, "Parameter"),
            (250.0, "Min"),
            (300.0, "Typ"),
            (350.0, "Max"),
            (400.0, "Unit"),
        ],
        &[
            (20.0, "VIN Input voltage"),
            (250.0, "2.5"),
            (350.0, "6"),
            (400.0, "V"),
        ],
        &[(20.0, "R1-3.3 Electrical Characteristics")],
        &[
            (20.0, "Quiescent current"),
            (300.0, "55"),
            (350.0, "80"),
            (400.0, "uA"),
        ],
        &[
            (20.0, "Dropout at 100mA"),
            (300.0, "125"),
            (350.0, "200"),
            (400.0, "mV"),
        ],
        &[
            (20.0, "Dropout at 300mA"),
            (300.0, "250"),
            (350.0, "400"),
            (400.0, "mV"),
        ],
        &[(20.0, "Low temperature"), (250.0, "-40"), (400.0, "°C")],
        &[(20.0, "Noise at the input"), (250.0, "±20"), (400.0, "mV")],
        &[(20.0, "Collector current"), (250.0, "-500"), (400.0, "mA")],
        &[(20.0, "Gate voltage"), (250.0, "±"), (257.0, "12"), (400.0, "V")],
    ];
    Paper(vec![page(1, first), page(2, second)])
}

const PADS: &str = "{gnd: 1, vout: 2, vin: 3}";
const RATED: &str =
    "  require(vin, voltage: <= 6.5V, level: abs_max, because: \"ds page 2: VIN Supply voltage\")\n";
const WORKS: &str = "  require(vin, voltage: 2.5V .. 6V, because: \"ds page 2: VIN Input voltage\")\n";
const OUTPUT: &str =
    "  require(vout, voltage: <= 7V, level: abs_max, because: \"ds page 2: VOUT Output voltage\")\n";
const QUIESCENT: &str = "  out i_q: Current = Range { min: 0A, nominal: 55µA, max: 80µA } because \"ds page 2: Quiescent current\"\n";

fn component() -> String {
    format!(
        "component R1(
  /// ds page 1: R1-3.3TR
  part: PartId = PartId {{ manufacturer: \"Maker\", mpn: \"R1-3.3TR\", source: Datasheet }},
  /// ds page 1: Orderable
  package: Package = Sot23(3),
  /// ds page 1: SOT-23 SOT-89
  pads: {{Pin: PadId}} = {PADS},
) {{
  provenance(source: \"datasheet\", id: \"R1-3.3\", url: \"https://maker.example/r1.pdf\", licence: \"maker\", fetched: 2026-12-28, hash: \"sha256:{HASH}\")
  port vin: Net is SupplyIn
  port vout: Net is Supply
  port gnd: Net is Return
{RATED}{WORKS}{OUTPUT}{QUIESCENT}}}
"
    )
}

fn draft(text: &str) -> Draft {
    drafts(FileId(0), text).into_iter().next().unwrap()
}

fn report(text: &str) -> Report {
    check(&draft(text), &paper(), None)
}

/// The checks that say something of the draft with `old` as `new`.
fn told(old: &str, new: &str) -> Vec<(Level, &'static str)> {
    let text = component();
    assert!(text.contains(old), "{old}");
    let found = report(&text.replace(old, new)).findings;
    let mut found: Vec<_> = found.into_iter().map(|f| (f.level, f.check)).collect();
    found.dedup();
    found
}

#[test]
fn a_draft_is_read_fact_by_fact() {
    let draft = draft(&component());
    assert_eq!((draft.component.as_str(), draft.hash.as_str()), ("R1", HASH));
    assert_eq!((draft.id.as_str(), draft.mpn.as_str()), ("R1-3.3", "R1-3.3TR"));
    let pins: Vec<_> = draft
        .pins
        .iter()
        .map(|p| (p.path.as_str(), p.pads.join(",")))
        .collect();
    let pads = ["1", "2", "3"].map(str::to_owned);
    let [one, two, three] = pads;
    assert_eq!(pins, [("gnd", one), ("vout", two), ("vin", three)]);
    let limits = draft
        .facts
        .iter()
        .filter(|f| matches!(f.kind, Kind::Require { .. }));
    let limits: Vec<_> = limits.map(|f| (f.claims.len(), f.references[0].page)).collect();
    assert_eq!(limits, [(1, 2), (2, 2), (1, 2)]);
    assert!(
        drafts(
            FileId(0),
            &component().replace("\"datasheet\", id", "\"kicad\", id")
        )
        .is_empty()
    );
}

#[test]
fn a_draft_that_says_what_the_pages_say_has_no_finding() {
    let report = report(&component());
    assert_eq!(report.findings, []);
    // Its places are what a person is shown.
    assert!(report.marks.iter().any(|m| m.page == 2));
}

#[test]
fn a_misread_value_contradicts_its_page() {
    use Level::{Error, Look};
    assert_eq!(told("<= 6.5V", "<= 6.6V"), [(Error, "value")]);
    assert_eq!(told("max: 80µA", "max: 80mA"), [(Error, "unit")]);
    assert_eq!(told("nominal: 55µA, max: 80µA", "max: 55µA"), [(Error, "column")]);
    assert_eq!(told("Quiescent current", "Idle current"), [(Error, "words")]);
    assert_eq!(
        told("ds page 2: Quiescent", "ds page 1: Quiescent"),
        [(Error, "words")]
    );
    assert_eq!(
        told("ds page 2: Quiescent", "ds page 9: Quiescent"),
        [(Error, "reference")]
    );
    assert_eq!(
        told(" because \"ds page 2: Quiescent current\"", ""),
        [(Error, "reference")]
    );
    assert_eq!(
        told(
            ", level: abs_max, because: \"ds page 2: VIN",
            ", because: \"ds page 2: VIN"
        ),
        [(Error, "section"), (Look, "limits")]
    );
}

#[test]
fn pins_on_the_pads_of_another_package_are_found() {
    let found = told(PADS, "{gnd: 1, vout: 3, vin: 2}");
    assert_eq!(found, [(Level::Error, "pins")]);
    let symbol = Symbol {
        from: "a library".to_owned(),
        pins: [("1", "GND"), ("2", "VIN"), ("3", "VOUT")]
            .map(|(pad, name)| (pad.to_owned(), name.to_owned()))
            .to_vec(),
    };
    let found = check(&draft(&component()), &paper(), Some(&symbol)).findings;
    let found: Vec<_> = found.iter().map(|f| (f.level, f.check)).collect();
    assert_eq!(found, [(Level::Error, "symbol"), (Level::Error, "symbol")]);
}

#[test]
fn a_limit_that_is_left_out_or_on_another_pin_is_told() {
    assert_eq!(told(RATED, ""), [(Level::Look, "limits")]);
    let said = report(&component().replace(OUTPUT, "")).findings;
    assert!(
        said[0].message.contains("page 2 has `VOUT Output voltage"),
        "{said:?}"
    );
    let found = told("require(vin, voltage: <= 6.5V", "require(vout, voltage: <= 6.5V");
    assert!(found.contains(&(Level::Error, "pins")), "{found:?}");
    let found = told("require(vin, voltage: <= 6.5V", "require(gnd, voltage: <= 6.5V");
    assert!(found.contains(&(Level::Error, "pins")), "{found:?}");
}

/// `±20` states both signs, and the typical voltage of an output has nothing to do with its largest current.
#[test]
fn signs_and_fields_are_read_apart() {
    let noise = |value: &str| {
        format!("{QUIESCENT}  out v_n: Voltage = {value} because \"ds page 2: Noise at the input\"\n")
    };
    assert_eq!(told(QUIESCENT, &noise("-20mV .. 20mV")), []);
    assert_eq!(
        told(QUIESCENT, &noise("-30mV .. 20mV")),
        [(Level::Error, "value")]
    );
    let output = "  provide(vout, voltage: Range { nominal: 6V }, current: <= 80µA, because: \"ds page 2: VIN Input voltage; ds page 2: Quiescent current\")\n";
    let found = told(QUIESCENT, &format!("{QUIESCENT}{output}"));
    assert!(!found.contains(&(Level::Error, "limits")), "{found:?}");
}

/// Another program reads the cells of a row in its own order and cuts a long quotation; the row is found all the same, and one of
/// other words is not. A rating with a minus is no other value, but a person looks.
#[test]
fn a_quotation_in_another_order_is_found() {
    let noise =
        |words: &str| format!("{QUIESCENT}  out v_n: Voltage = <= 20mV because \"ds page 2: {words}\"\n");
    assert_eq!(told(QUIESCENT, &noise("mV ±20 Noise at the input")), []);
    assert_eq!(told(QUIESCENT, &noise("mV Noise at the inp..")), []);
    assert_eq!(
        told(QUIESCENT, &noise("mV Ripple of the output")),
        [(Level::Error, "words")]
    );
    let current =
        format!("{QUIESCENT}  out i_c: Current = <= 500mA because \"ds page 2: Collector current\"\n");
    assert_eq!(told(QUIESCENT, &current), [(Level::Look, "sign")]);
    let gate = format!("{QUIESCENT}  out v_g: Voltage = -12V .. 12V because \"ds page 2: Gate voltage\"\n");
    assert_eq!(told(QUIESCENT, &gate), []);
}

/// What no check can know: the line exists, says this, and is about another condition than the one that is meant.
#[test]
fn a_line_about_another_condition_passes() {
    let dropout = |typ: u32, max: u32, at: u32| {
        format!(
            "{QUIESCENT}  out v_drop: Voltage = Range {{ min: 0V, nominal: {typ}mV, max: {max}mV }} because \"ds page 2: Dropout at {at}mA\"\n"
        )
    };
    assert_eq!(told(QUIESCENT, &dropout(250, 400, 300)), []);
    assert_eq!(told(QUIESCENT, &dropout(125, 200, 100)), []);
    assert_ne!(told(QUIESCENT, &dropout(125, 200, 300)), []);
}

#[test]
fn another_file_is_another_document() {
    let found = told("sha256:aa11", "sha256:bb22");
    assert_eq!(found, [(Level::Error, "document")]);
}

#[test]
fn a_page_knows_its_columns_units_and_sections() {
    let page = paper().page(2).unwrap();
    let line = |words: &str| page.find(words)[0].0;
    let numbers = page.lines[line("Quiescent current")].numbers();
    let columns: Vec<_> = numbers.iter().map(|n| page.column(n.at)).collect();
    assert_eq!(columns, [Some(Column::Typical), Some(Column::Max)]);
    assert_eq!(page.units(&numbers[0]), [Unit { scale: 1e-6, of: "A" }]);
    assert_eq!(page.section(line("VIN Supply")), Some(Section::AbsoluteMaximum));
    assert_eq!(page.section(line("VIN Input")), Some(Section::Operating));
    assert!((page.lines[line("Low temperature")].numbers()[0].value + 40.0).abs() < 1e-9);
}

#[test]
fn a_confirmation_holds_for_exactly_what_was_seen() {
    let draft_of = |text: &str| draft(text);
    let first = draft_of(&component());
    let mut confirmed = Confirmations::default();
    let day = Date::parse("2026-12-28").unwrap();
    for fact in &first.facts {
        confirmed.add(&first, fact, "Ada", day);
    }
    let confirmed = Confirmations::from_toml(&confirmed.to_toml()).unwrap();
    let open = |old: &str, new: &str| confirmed.open(&draft_of(&component().replace(old, new))).len();
    assert_eq!(open("", ""), 0);
    assert_eq!(open("<= 6.5V", "<= 6.6V"), 1, "another value");
    assert_eq!(
        open("page 2: VIN Supply", "page 1: VIN Supply"),
        1,
        "another page"
    );
    assert_eq!(
        open("sha256:aa11", "sha256:bb22"),
        first.facts.len(),
        "another PDF"
    );
    assert_eq!(
        open(
            "  require(vin, voltage: 2.5V",
            "  // Said twice.\n  require(vin, voltage: 2.5V"
        ),
        0
    );
    assert_eq!(record("src/parts/ldo.zap", "R1"), "datasheets/parts/ldo/R1.toml");
}

fn build(confirmed: Option<&str>, release: bool) -> Build {
    let main = format!(
        "use std::units::*
use std::electrical::*
use std::design::*
use std::package::{{Package, PadId}}
use std::parts::PartId

{}
module Main() {{
  net input is Supply
  net output is Supply
  net gnd is Return
  let u1 = R1() {{ vin: input, vout: output, gnd: gnd }}
  let u2 = R1() {{ vin: input, vout: output, gnd: gnd }}
}}
context Default {{
  root: Main()
  release: {release}
}}
",
        component()
    );
    let mut files = vec![
        ("zap.toml".to_owned(), b"[package]\nname = \"p\"\n".to_vec()),
        ("src/main.zap".to_owned(), main.into_bytes()),
    ];
    if let Some(text) = confirmed {
        files.push(("datasheets/main/R1.toml".to_owned(), text.as_bytes().to_vec()));
    }
    let world = Arc::new(ProjectWorld::new(
        MemoryWorld::from_files(files).unwrap(),
        stdlib::embedded(),
    ));
    let main = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    Build::new(world, main, BuildOptions::default())
}

/// The findings about what nobody confirmed or checked.
fn found(build: &Build) -> Vec<(Severity, String, String)> {
    let all = &build.analysis(Checks::Design).diagnostics;
    assert!(build.elaborated().elaborated, "{all:?}");

    let about = ["datasheet.unconfirmed", "limits.unknown", "release.unverified"];
    all.iter()
        .filter(|d| about.contains(&d.code.as_str()))
        .map(|d| (d.severity, d.code.as_str().to_owned(), d.message.clone()))
        .collect()
}

#[test]
fn a_draft_nobody_confirmed_is_told_once_and_stops_a_release() {
    let open = build(None, false);
    let said = found(&open);
    let [(Severity::Warning, code, message)] = said.as_slice() else {
        panic!("{said:?}");
    };
    assert_eq!(code, DATASHEET_UNCONFIRMED.as_str());
    assert!(message.starts_with("10 of 10 facts of `R1`"), "{message}");
    assert!(message.ends_with("`u1`, `u2`"), "{message}");
    let part = Path::parse("u1").unwrap();
    // It states limits, and `source: Datasheet` in its number.
    assert_eq!(open.part_limits(&part).unwrap().known, Knowledge::Unknown);
    assert!(found(&build(None, true)).iter().any(|(severity, code, _)| {
        *severity == Severity::Error && code == DATASHEET_UNCONFIRMED.as_str()
    }));
}

#[test]
fn a_draft_is_a_known_part_once_every_fact_is_confirmed() {
    let draft = draft(&component());
    let mut confirmed = Confirmations::default();
    let day = Date::parse("2026-12-28").unwrap();
    let (last, rest) = draft.facts.split_last().unwrap();
    for fact in rest {
        confirmed.add(&draft, fact, "Ada", day);
    }
    let said = found(&build(Some(&confirmed.to_toml()), false));
    assert!(said[0].2.starts_with("1 of 10 facts"), "{said:?}");
    confirmed.add(&draft, last, "Ada", day);
    let all = build(Some(&confirmed.to_toml()), true);
    assert_eq!(found(&all), []);
    let known = all.part_limits(&Path::parse("u1").unwrap()).unwrap().known;
    assert!(matches!(known, Knowledge::Datasheet(_)), "{known:?}");
    // A record that cannot be read confirms nothing.
    assert!(
        found(&build(Some("confirmed = 1"), false))[0]
            .2
            .starts_with("10 of 10")
    );
}
