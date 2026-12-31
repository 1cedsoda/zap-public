//! Every field a connection's fixtures hold is declared in the connection's table (`zs-schema`): mapped to
//! a property, declared free or declared no statement about the part.

use serde_json::Value as Json;
use std::path::{Path, PathBuf};
use zs_connect::providers::{jlcparts::Jlcparts, jlcpcb, kicad::Kicad, librepcb::LibrePcb};
use zs_connect::{ListScope, Provider, Record, contract};
use zs_model::{EntityKind, Unit, Value};
use zs_schema::{DIGIKEY, ELEMENT14, JLCPARTS, JLCPCB, KICAD, LIBREPCB, MOUSER, Source};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(fixtures().join(rel)).expect(rel)
}

fn assert_declared<'a>(source: &Source, names: impl IntoIterator<Item = &'a str>) {
    let mut n = 0;
    for name in names {
        n += 1;
        assert!(
            source.field(name).is_some(),
            "{}: field {name:?} is neither mapped nor declared free",
            source.connection
        );
    }
    assert!(n > 0, "{}: the fixture has no fields", source.connection);
}

fn passes_with(p: &mut dyn Provider) -> Vec<Record> {
    let scope = ListScope {
        mpns: vec!["AP2112K-3.3TRG1".into(), "BC807-40LT1G".into()],
        packages: vec!["SOT-23-5".into(), "SOT-23-3".into()],
        ..ListScope::default()
    };
    assert_eq!(contract::check(p, &scope), Vec::<String>::new());
    p.list(&scope).unwrap()
}

fn fact(records: &[Record], property: &str) -> Value {
    records
        .iter()
        .flat_map(|r| &r.facts)
        .find(|f| f.property == property)
        .unwrap_or_else(|| panic!("{property} missing"))
        .value
        .clone()
}

#[test]
fn jlcpcb_fields_are_declared() {
    let answer: Json = serde_json::from_str(&read("jlcpcb-ap2112.json")).unwrap();
    let items = answer["data"]["componentPageInfo"]["list"].as_array().unwrap();
    assert_declared(
        &JLCPCB,
        items
            .iter()
            .filter_map(|i| i["attributes"].as_array())
            .flatten()
            .map(|a| a["attribute_name_en"].as_str().unwrap()),
    );
    // JLCPCB's `Voltage - Supply: 6V` of the AP2112K is the upper end of its operating range.
    let records: Vec<Record> = items.iter().filter_map(jlcpcb::record).collect();
    assert_eq!(
        fact(&records, "supply_voltage.recommended"),
        Value::Range {
            min: None,
            max: Some(6.0),
            unit: Unit::Volt
        }
    );
}

#[test]
fn jlcparts_fields_are_declared() {
    let lut: Vec<Json> = serde_json::from_str(&read("jlcparts/attributes-lut.json")).unwrap();
    assert_declared(&JLCPARTS, lut.iter().map(|e| e[0].as_str().unwrap()));
    let records = passes_with(&mut Jlcparts::dir(&fixtures().join("jlcparts")));
    assert_eq!(fact(&records, "package_text"), Value::text("SOT-25-5"));
    assert_eq!(
        fact(&records, "attr.jlcparts.basic_extended"),
        Value::text("Extended")
    );
}

/// The names in these fixtures are written by hand; the walk keeps fixture and table in step until a
/// live answer replaces them.
#[test]
fn distributor_fields_are_declared() {
    for (source, file, list, field) in [
        (
            &DIGIKEY,
            "distributors/digikey-details.json",
            "/Product/Parameters",
            "ParameterText",
        ),
        (
            &MOUSER,
            "distributors/mouser.json",
            "/SearchResults/Parts/0/ProductAttributes",
            "AttributeName",
        ),
        (
            &ELEMENT14,
            "distributors/element14.json",
            "/manufacturerPartNumberSearchReturn/products/0/attributes",
            "attributeLabel",
        ),
    ] {
        let answer: Json = serde_json::from_str(&read(file)).unwrap();
        let items = answer.pointer(list).and_then(Json::as_array).unwrap();
        assert_declared(source, items.iter().map(|i| i[field].as_str().unwrap()));
    }
}

#[test]
fn kicad_fields_are_declared() {
    let base = "kicad/kicad-symbols/Regulator_Linear.kicad_symdir/AP2112K-3.3.kicad_sym";
    let symbols = zs_sexpr::parse(&read(base)).unwrap();
    let footprint = zs_sexpr::parse(&read(
        "kicad/kicad-footprints/Package_TO_SOT_SMD.pretty/SOT-23-5.kicad_mod",
    ))
    .unwrap();
    let symbol = symbols.all("symbol").next().unwrap();
    assert_declared(
        &KICAD,
        symbol
            .all("property")
            .chain(footprint.all("property"))
            .filter_map(|p| p.arg(0))
            .chain(["descr", "tags"]),
    );
    let records = passes_with(&mut Kicad::checkout(&fixtures().join("kicad")));
    assert_eq!(fact(&records, "keywords"), Value::text("ldo"));
}

#[test]
fn a_catalogue_of_kicad_has_the_part_with_its_package_and_datasheet() {
    let mut kicad = Kicad::checkout(&fixtures().join("kicad"));
    let list = |kicad: &mut Kicad, mpns: &[&str], catalogue: bool| {
        let mpns = mpns.iter().map(|m| (*m).to_owned()).collect();
        let scope = ListScope {
            mpns,
            catalogue,
            ..ListScope::default()
        };
        let records = kicad.list(&scope).unwrap();
        records
            .into_iter()
            .filter(|r| r.entity == EntityKind::Part)
            .collect::<Vec<_>>()
    };
    let parts = list(&mut kicad, &[], true);
    assert_eq!(parts.len(), 1);
    assert_eq!(
        parts[0].keys,
        [zs_identity::mpn_key("Diodes Incorporated", "AP2112K-3.3")]
    );
    assert_eq!(parts[0].links[0].label, "SOT-23-5");
    assert!(
        parts[0].files[0]
            .locator
            .as_ref()
            .unwrap()
            .starts_with("https://www.diodes.com/")
    );
    // Known by its own number it stays listed; known by a longer one it is that part.
    assert_eq!(list(&mut kicad, &["AP2112K-3.3"], true).len(), 1);
    assert!(list(&mut kicad, &["AP2112K-3.3TRG1"], true).is_empty());
    assert!(list(&mut kicad, &["AP2112K-3.3"], false).is_empty());
}

#[test]
fn librepcb_fields_are_declared() {
    let base = "librepcb/LibrePCB_Base.lplib/dev/00000000-0000-0000-0000-000000000001/device.lp";
    let device = zs_sexpr::parse(&read(base)).unwrap();
    let part = device.all("part").next().unwrap();
    assert_declared(&LIBREPCB, part.all("attribute").filter_map(|a| a.arg(0)));
    let records = passes_with(&mut LibrePcb::checkout(&fixtures().join("librepcb")));
    // A PNP's limits are magnitudes; an attribute left empty states nothing.
    assert_eq!(
        fact(&records, "collector_emitter_voltage.abs_max"),
        Value::qty(45.0, Unit::Volt)
    );
    assert_eq!(fact(&records, "frequency.nominal"), Value::qty(8e6, Unit::Hertz));
    assert!(
        !records
            .iter()
            .flat_map(|r| &r.facts)
            .any(|f| f.property == "reverse_voltage.abs_max")
    );
}
