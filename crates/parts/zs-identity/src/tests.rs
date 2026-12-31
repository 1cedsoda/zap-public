use crate::*;
use std::collections::BTreeMap;

#[test]
fn manufacturer_aliases() {
    assert_eq!(manufacturer_slug("Diodes Incorporated"), "diodes");
    assert_eq!(manufacturer_slug("DIODES INC."), "diodes");
    assert_eq!(manufacturer_slug("HRS(Hirose)"), "hrs");
    assert_eq!(manufacturer_slug("TECH PUBLIC"), "tech-public");
    assert_eq!(manufacturer_slug("Some New Maker Co., Ltd."), "some-new-maker");
}

#[test]
fn series_grammar_expands_and_matches() {
    let mut vout = BTreeMap::new();
    vout.insert("1.8".to_owned(), serde_json::json!("1.8 V"));
    vout.insert("3.3".to_owned(), serde_json::json!("3.3 V"));
    let mut fields = BTreeMap::new();
    fields.insert("vout".to_owned(), vout);
    let g = Grammar {
        series: "AP2112".into(),
        pattern: "AP2112K-{vout}TRG1".into(),
        fields,
    };
    let b = g.matches("AP2112K-3.3TRG1").unwrap();
    assert_eq!(b["vout"], "3.3");
    assert!(g.matches("AP2112K-5.0TRG1").is_none());
    let all: Vec<String> = g.expand().into_iter().map(|(n, _)| n).collect();
    assert_eq!(all, vec!["AP2112K-1.8TRG1", "AP2112K-3.3TRG1"]);
    assert_eq!(g.meanings(&b)[0].1, serde_json::json!("3.3 V"));
}

#[test]
fn a_clone_is_a_candidate_not_a_merge() {
    use zs_model::*;
    use zs_store::{Event, Store};
    let s = Store::memory();
    let key = mpn_key("Diodes Incorporated", "AP2112K-3.3TRG1");
    s.append(vec![Event::IdentityCreated {
        identity: Identity {
            id: Id(String::new()),
            kind: EntityKind::Part,
            label: "AP2112K-3.3TRG1".into(),
            keys: vec![key.clone()],
            status: IdentityStatus::Active,
            parents: vec![],
        },
    }])
    .unwrap();
    assert_eq!(
        resolve(&s, std::slice::from_ref(&key)).unwrap(),
        Resolution::Known(Id::of_key(EntityKind::Part, &key))
    );
    let clone = mpn_key("TECH PUBLIC", "AP2112K-3.3TRG1");
    match resolve(&s, &[clone]).unwrap() {
        Resolution::New { candidates } => {
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].3, "review");
        }
        other => panic!("{other:?}"),
    }
}

fn rejections(own: &str, rows: &[(&str, &str)]) -> Vec<(String, Option<&'static str>)> {
    let rows: Vec<(String, String)> = rows
        .iter()
        .map(|(n, p)| ((*n).to_owned(), (*p).to_owned()))
        .collect();
    let r = sibling_rejections(own, &rows);
    rows.into_iter().map(|(n, _)| n).zip(r).collect()
}

fn rejected<'a>(r: &'a [(String, Option<&'static str>)]) -> Vec<&'a str> {
    r.iter()
        .filter(|(_, why)| why.is_some())
        .map(|(n, _)| n.as_str())
        .collect()
}

#[test]
fn ordering_rows_that_are_not_parts() {
    let r = rejections(
        "AT24C02C-SSHM-T",
        &[
            ("10mm", ""),
            ("1-Kbit", ""),
            ("2-Kbit", ""),
            ("Ver1.3", ""),
            ("BRD8011/D.", ""),
        ],
    );
    assert_eq!(rejected(&r).len(), 5, "{r:?}");
    let r = rejections(
        "XC6206P332MR-G",
        &[("USP-6B", ""), ("TO-92", ""), ("SOT-23-5", "")],
    );
    assert_eq!(rejected(&r).len(), 3, "{r:?}");
    let r = rejections(
        "CRCW04021K00FKED",
        &[
            ("D10/CRCW0402", ""),
            ("D11/CRCW0603", ""),
            ("CRCW1210", ""),
            ("CRCW2512", ""),
        ],
    );
    assert_eq!(rejected(&r).len(), 4, "{r:?}");
}

#[test]
fn series_stems_are_not_parts() {
    let r = rejections(
        "BC817-40,215",
        &[
            ("BC817", ""),
            ("BC817-16", ""),
            ("BC817-25", ""),
            ("BC817-40", ""),
        ],
    );
    assert_eq!(rejected(&r), ["BC817"]);
    let r = rejections(
        "CRCW040210K0FKED",
        &[("CRCW0402", ""), ("CRCW0603", ""), ("CRCW2512", "")],
    );
    assert_eq!(rejected(&r).len(), 3);
    let r = rejections(
        "LMK107BJ106MALTD",
        &[
            ("LMK042", ""),
            ("JMK063", ""),
            ("JMK063ABJ105MP-F", ""),
            ("UMK107", ""),
        ],
    );
    assert_eq!(rejected(&r), ["LMK042", "JMK063", "UMK107"]);
    let r = rejections(
        "BC807-40W,115",
        &[
            ("BC807W", ""),
            ("BC807-16W", ""),
            ("BC807-25W", ""),
            ("BC807-40W", ""),
        ],
    );
    assert_eq!(rejected(&r), ["BC807W"]);
    // The datasheet's own part shows it where the table has no other row.
    let r = rejections("BC817-40W,115", &[("BC817W", "SC-70-3")]);
    assert_eq!(rejected(&r), ["BC817W"]);
}

#[test]
fn full_numbers_beside_longer_ones_stay_parts() {
    // Packaging suffixes, a letter-final number, and a stem-like number in another package family.
    let r = rejections(
        "LMV321M5X/NOPB",
        &[
            ("LMV321M5", "SOT-23"),
            ("LMV321M5/NOPB", "SOT-23"),
            ("LMV321M5X", "SOT-23"),
        ],
    );
    assert!(rejected(&r).is_empty(), "{r:?}");
    let r = rejections(
        "NE555DR",
        &[("NE555P", ""), ("NE555PW", ""), ("NE555PWR", ""), ("SE555FK", "")],
    );
    assert!(rejected(&r).is_empty(), "{r:?}");
    let r = rejections(
        "XL358D",
        &[
            ("XL258-KR", "MSOP-8"),
            ("XL258", "SOIC-8"),
            ("XD258", ""),
            ("XL358D", "SOIC-8"),
        ],
    );
    assert!(rejected(&r).is_empty(), "{r:?}");
    let r = rejections(
        "AMS1117-3.3",
        &[
            ("AMS1117-1.2", "SOT-223"),
            ("AMS1117-1.2S", "SOT-89"),
            ("5962-8681601VEA", ""),
        ],
    );
    assert!(rejected(&r).is_empty(), "{r:?}");
}
