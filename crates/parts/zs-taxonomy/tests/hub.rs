//! The hub on small parts written here: no cache, no network.

use std::collections::{BTreeMap, BTreeSet};
use zs_taxonomy::ask::{questions, questions_of_class};
use zs_taxonomy::axes::{Basis, Position};
use zs_taxonomy::facet::facets;
use zs_taxonomy::mapping::{Mapping, Units};
use zs_taxonomy::part::{Finding, Part};
use zs_taxonomy::schema::{Schema, SetAside};
use zs_taxonomy::traits::Library;
use zs_taxonomy::view::{Cell, classes_against, view};
use zs_taxonomy::{data_dir, etim};

fn lib() -> Library {
    Library::load(&data_dir().join("traits")).unwrap()
}

fn schema(lib: &Library, id: &str) -> (Schema, Mapping) {
    let s = Schema::load(&data_dir().join(format!("schemas/{id}.toml"))).unwrap();
    let m = Mapping::load(lib, &s, &data_dir().join(format!("mappings/{id}.toml"))).unwrap();
    (s, m)
}

const LDO: &str = r#"
id = "ldo"
title = "A linear regulator"
terminals = [["1", "VIN", "power_input"], ["2", "GND", "power_input"], ["3", "VOUT", "power_output"]]
[[class]]
schema = "zs"
class = "regulator_linear"
source = "test"
[[node]]
id = "part"
level = "part"
traits = { outline = {} }
[[node]]
id = "reg"
level = "unit"
traits = { linear_regulator = { input = ["1"], output = ["3"], ground = ["2"] } }
[[statement]]
on = "reg"
is = "linear_regulator.input_voltage"
basis = "recommended"
min = 4.5
max = 16.0
[[statement]]
on = "reg"
is = "linear_regulator.input_voltage"
basis = "abs_max"
max = 18.0
[[statement]]
on = "reg"
is = "regulator.output_voltage"
basis = "nominal"
nominal = 3.3
tolerance = { plus = 2.0, minus = 2.0, relative = true }
[[statement]]
on = "reg"
is = "linear_regulator.dropout"
basis = "typical"
typ = 0.25
when = { output_current = 0.6 }
[[open]]
name = "Start-up time"
text = "50 µs"
"#;

const SCREW: &str = r#"
id = "screw"
title = "A screw"
[[node]]
id = "part"
level = "part"
traits = { outline = {}, material = {} }
[[node]]
id = "shaft"
level = "feature"
traits = { thread = {} }
[[statement]]
on = "part"
is = "outline.length"
basis = "by_design"
nominal = 0.01
[[statement]]
on = "part"
is = "material.material"
words = ["Steel"]
[[statement]]
on = "shaft"
is = "thread.designation"
words = ["M3"]
"#;

#[test]
fn all_data_in_the_repository_is_consistent() {
    let lib = lib();
    assert!(lib.len() > 60);
    for id in ["zs", "customer"] {
        schema(&lib, id);
    }
    assert_eq!(SetAside::load().unwrap().category.len(), 10);
}

#[test]
fn two_bases_on_one_quantity_are_no_conflict_and_two_values_on_one_basis_are() {
    let lib = lib();
    let ldo = Part::parse(&lib, LDO).unwrap();
    assert_eq!(ldo.check(&lib), []);
    let second =
        "[[statement]]\non = \"reg\"\nis = \"regulator.input_voltage\"\nbasis = \"abs_max\"\nmax = 20.0\n";
    let ldo = Part::parse(&lib, &LDO.replace("[[open]]", &format!("{second}[[open]]"))).unwrap();
    assert!(matches!(ldo.check(&lib).as_slice(), [Finding::Conflict(_)]));
}

#[test]
fn roles_are_checked_against_the_terminals() {
    let lib = lib();
    let open = Part::parse(&lib, &LDO.replace("output = [\"3\"], ", "")).unwrap();
    assert!(
        open.check(&lib)
            .iter()
            .any(|f| matches!(f, Finding::Incomplete(t) if t.contains("output")))
    );
    let nc = Part::parse(&lib, &LDO.replace("power_output", "not_connected")).unwrap();
    assert!(
        nc.check(&lib)
            .iter()
            .any(|f| matches!(f, Finding::Conflict(t) if t.contains("not_connected")))
    );
    let doubt = Part::parse(&lib, &LDO.replace("when = { output_current = 0.6 }\n", "")).unwrap();
    assert!(matches!(doubt.check(&lib).as_slice(), [Finding::Doubt(t)] if t.contains("output_current")));
}

#[test]
fn a_role_of_a_general_trait_has_a_name_in_the_special_one() {
    let lib = lib();
    let text = r#"
id = "d"
title = "A diode"
terminals = [["1", "K", "passive"], ["2", "A", "passive"]]
[[node]]
id = "part"
level = "part"
traits = { diode = { anode = ["2"], cathode = ["1"] } }
"#;
    let d = Part::parse(&lib, text).unwrap();
    assert_eq!(d.check(&lib), []);
    assert!(!lib.roles("diode").contains_key("end_a"));
    let bad = text.replace(
        "diode = { anode = [\"2\"], cathode = [\"1\"] }",
        "diode = { anode = [\"2\"], cathode = [\"1\"] }, resistor = { end_a = [\"1\"], end_b = [\"2\"] }",
    );
    let d = Part::parse(&lib, &bad).unwrap();
    assert!(
        d.check(&lib)
            .iter()
            .any(|f| matches!(f, Finding::Conflict(t) if t.contains("exclude")))
    );
}

#[test]
fn limits_come_down_from_part_and_group_until_a_terminal_says_otherwise() {
    let lib = lib();
    let part = Part::parse(
        &lib,
        r#"
id = "mcu"
title = "Pins with limits"
terminals = [["1", "PA0", "bidirectional"], ["2", "PA1", "bidirectional"], ["3", "PA2", "bidirectional"]]
[[node]]
id = "part"
level = "part"
[[node]]
id = "tolerant"
level = "group"
traits = { terminal_group = { member = ["1", "2"] } }
[[statement]]
on = "part"
is = "terminal.voltage"
basis = "abs_max"
min = -0.3
max = 4.0
[[statement]]
on = "tolerant"
is = "terminal.voltage"
basis = "abs_max"
max = 5.5
[[statement]]
on = "2"
is = "terminal.voltage"
basis = "abs_max"
max = 3.6
"#,
    )
    .unwrap();
    let max = |node: &str| {
        let (limits, conflicts) = part.limits(node, "terminal.voltage");
        assert!(conflicts.is_empty());
        let of = |p| {
            let l = limits
                .iter()
                .find(|l| l.position == p && l.basis == Some(Basis::AbsMax))
                .unwrap();
            (l.value, l.stated_on.clone())
        };
        assert_eq!(of(Position::Min), (-0.3, "part".into()));
        of(Position::Max)
    };
    assert_eq!(max("1"), (5.5, "tolerant".into()));
    assert_eq!(max("2"), (3.6, "2".into()));
    assert_eq!(max("3"), (4.0, "part".into()));
}

#[test]
fn the_general_is_asked_of_all_and_the_special_only_of_its_kind() {
    let lib = lib();
    let asked =
        |t: &str| -> BTreeSet<String> { questions(&lib, [t]).params.into_iter().map(|a| a.param).collect() };
    let (linear, switching) = (asked("linear_regulator"), asked("switching_regulator"));
    assert!(linear.contains("regulator.output_voltage") && switching.contains("regulator.output_voltage"));
    assert!(linear.contains("linear_regulator.dropout") && !switching.contains("linear_regulator.dropout"));
    let (_, zs) = schema(&lib, "zs");
    let q = questions_of_class(&lib, zs.class("amplifier_comparator_reference").unwrap());
    assert_eq!(q.which[0], ["amplifier", "comparator", "voltage_reference"]);
}

#[test]
fn filters_come_from_what_the_parts_have_in_common() {
    let lib = lib();
    let ldo = Part::parse(&lib, LDO).unwrap();
    let screw = Part::parse(&lib, SCREW).unwrap();
    let names =
        |parts: &[&Part]| -> Vec<String> { facets(&lib, parts).into_iter().map(|f| f.param).collect() };
    assert!(names(&[&ldo]).contains(&"regulator.output_voltage".to_owned()));
    assert!(names(&[&screw]).contains(&"thread.designation".to_owned()));
    assert_eq!(names(&[&ldo, &screw]), ["outline.length"]);
}

#[test]
fn a_view_in_a_customers_schema_names_what_it_lost() {
    let lib = lib();
    let units = Units::load().unwrap();
    let (s, m) = schema(&lib, "customer");
    let ldo = Part::parse(&lib, LDO).unwrap();
    let v = view(&lib, &units, &ldo, &s, &m, "SPANNUNGSREGLER").unwrap();
    let cells: BTreeMap<&str, &Cell> = v.rows.iter().map(|r| (r.feature.as_str(), &r.cell)).collect();
    assert_eq!(cells["VAUS"], &Cell::Number(3.3));
    assert_eq!(cells["VDO"], &Cell::Number(250.0));
    assert_eq!(v.unmapped, ["Lagerplatz"]);
    let lost = |of: &str| {
        v.lost
            .iter()
            .filter(|l| l.statement.contains(of))
            .map(|l| l.what.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(lost("output_voltage"), ["tolerance"]);
    assert_eq!(lost("dropout"), ["basis, conditions"]);
    assert_eq!(lost("Start-up"), ["already open in ours"]);
}

#[test]
fn classes_whose_traits_exclude_each_other_are_a_conflict() {
    let lib = lib();
    let (_, zs) = schema(&lib, "zs");
    let class =
        "[[class]]\nschema = \"zs\"\nclass = \"module_dcdc_acdc\"\nsource = \"a distributor\"\n[[node]]";
    let ldo = Part::parse(&lib, &LDO.replacen("[[node]]", class, 1)).unwrap();
    let found = classes_against(&lib, &ldo, &|_, c| zs.class(c).cloned());
    assert!(
        found.iter().any(|f| f.contains("exclude each other")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|f| f.contains("has no switching_regulator")),
        "{found:?}"
    );
}

#[test]
fn a_mapping_for_another_release_is_refused() {
    let lib = lib();
    let (mut s, _) = schema(&lib, "customer");
    s.version = "2027".into();
    assert!(Mapping::load(&lib, &s, &data_dir().join("mappings/customer.toml")).is_err());
}

/// Reads the owners' files where they are; the hashes are checked by the loader.
#[test]
fn etim_loads_unchanged_and_the_classes_set_aside_stay_out_of_sight() {
    if !etim::dir().join("ETIMARTCLASS.csv").exists() {
        eprintln!("no ETIM files, skipped");
        return;
    }
    let s = etim::load(&data_dir().join("schemas/etim.toml"), &etim::dir()).unwrap();
    assert_eq!((s.classes.len(), s.features.len()), (5737, 18083));
    let pairs: usize = s.classes.values().map(|c| c.slots.len()).sum();
    assert_eq!(pairs, 80332);
    let aside = SetAside::load().unwrap().of("etim");
    assert!(aside.iter().all(|id| s.classes.contains_key(id)));
    let left = s.without(&aside);
    assert_eq!(left.classes.len(), 5732);
}

#[test]
fn six_real_sheets_are_held_and_what_is_wrong_in_them_is_found() {
    let lib = lib();
    let dir = zs_taxonomy::data_dir().join("examples");
    let mut found = BTreeMap::new();
    for f in std::fs::read_dir(dir).unwrap() {
        let part = Part::load(&lib, &f.unwrap().path()).unwrap();
        found.insert(part.id.clone(), part.check(&lib));
    }
    assert_eq!(found.len(), 6);
    // The text guarantees 200 mV of dropout, the table calls 550 mV typical.
    assert!(matches!(
        found["ldo-aic1702h-33"].as_slice(),
        [Finding::Doubt(t)] if t.contains("dropout")
    ));
    assert!(
        found
            .values()
            .flatten()
            .all(|f| !matches!(f, Finding::Conflict(_)))
    );
}
