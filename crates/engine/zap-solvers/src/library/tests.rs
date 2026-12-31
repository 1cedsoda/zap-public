use super::{Access, Entry, Kind, SOURCES, Terms, fits, named, search};
use zap_base::world::Date;

fn entry(kind: Kind, id: &str, keywords: &str, description: &str) -> Entry {
    Entry {
        kind,
        id: id.to_owned(),
        description: description.to_owned(),
        keywords: keywords.to_owned(),
        package: String::new(),
        value: String::new(),
        pins: 0,
    }
}

fn entries() -> Vec<Entry> {
    vec![
        entry(
            Kind::Part,
            "Regulator_Linear:AP2112K-1.8",
            "ldo fixed",
            "600mA regulator, 1.8V",
        ),
        entry(
            Kind::Part,
            "Regulator_Linear:AP2112K-3.3",
            "ldo fixed",
            "600mA regulator, 3.3V",
        ),
        entry(Kind::Part, "Amplifier:LM358", "dual opamp", "low power"),
        entry(Kind::Part, "Other:LM358", "dual", "another"),
        entry(
            Kind::Package,
            "Package_TO_SOT_SMD:SOT-23-5",
            "SOT",
            "5 pins, for an ldo",
        ),
    ]
}

fn ids(query: &str) -> Vec<String> {
    let entries = entries();
    search(&entries, query, 10).iter().map(|e| e.id.clone()).collect()
}

#[test]
fn a_search_has_every_word_and_names_come_first() {
    assert_eq!(ids("ap2112k 3.3V"), ["Regulator_Linear:AP2112K-3.3"]);
    assert_eq!(
        ids("LDO"),
        [
            "Regulator_Linear:AP2112K-1.8",
            "Regulator_Linear:AP2112K-3.3",
            "Package_TO_SOT_SMD:SOT-23-5"
        ]
    );
    assert_eq!(ids("sot-23-5").len(), 1);
    assert!(ids("ldo opamp").is_empty() && ids(" ").is_empty());
}

#[test]
fn a_part_is_found_by_its_value_and_by_the_number_it_is_bought_as() {
    let of = Entry {
        value: "10k".to_owned(),
        ..entry(Kind::Part, "Device:R_Pack04", "array", "four resistors")
    };
    assert!(fits(&of, "", "10K array").is_some());
    assert!(fits(&of, "CAY16-103J4LF", "cay16").is_some() && fits(&of, "", "cay16").is_none());
    assert!(fits(&of, "", "r_pack04") > fits(&of, "", "array"));
    assert_eq!(fits(&of, "", ""), Some(0));
}

#[test]
fn a_part_is_named_whole_or_by_a_name_that_only_one_has() {
    let entries = entries();
    let id = |name: &str| named(&entries, name).map(|e| e.id.clone());
    assert_eq!(id("ap2112k-3.3").unwrap(), "Regulator_Linear:AP2112K-3.3");
    assert_eq!(id("Other:LM358").unwrap(), "Other:LM358");
    assert!(id("LM358").is_err() && id("nothing").is_err());
}

#[test]
fn every_source_has_terms_with_a_day_and_a_program_fetches_only_from_kicad_and_our_own() {
    for terms in SOURCES {
        assert!(Date::parse(terms.checked).is_ok(), "{terms:?}");
        assert!(terms.url.starts_with("https://") && !terms.licence.is_empty());
        assert_eq!(Terms::of(terms.source), Some(terms));
        let is_open = matches!(terms.source, "kicad" | "zapsourcing");
        assert_eq!(terms.access == Access::Allowed, is_open);
    }
}
