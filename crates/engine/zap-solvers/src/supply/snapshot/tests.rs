use std::collections::BTreeMap;

use zap_base::num::Decimal;

use super::{Lifecycle, Offer, PriceBreak, Snapshot, mpn_matches, same_manufacturer};

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

pub(crate) fn offer(
    distributor: &str,
    sku: &str,
    manufacturer: &str,
    mpn: &str,
    stock: u64,
    breaks: &[(u64, &str)],
) -> Offer {
    Offer {
        layer: String::new(),
        distributor: distributor.to_owned(),
        sku: sku.to_owned(),
        manufacturer: manufacturer.to_owned(),
        mpn: mpn.to_owned(),
        stock,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: breaks
            .iter()
            .map(|(q, p)| PriceBreak {
                quantity: *q,
                unit_price: d(p),
            })
            .collect(),
        lifecycle: Lifecycle::Active,
        package: String::new(),
        attributes: BTreeMap::new(),
    }
}

fn sample() -> Snapshot {
    let mut s = Snapshot::new("2026-12-16");
    s.add_source("fixture");
    s.insert(
        "RC0402FR-0710KL",
        vec![
            offer(
                "JLCPCB",
                "C60490",
                "YAGEO",
                "RC0402FR-0710KL",
                10_000,
                &[(1000, "0.0008"), (1, "0.0011")],
            ),
            offer("Another", "X1", "YAGEO", "RC0402FR-0710KL", 5, &[(1, "0.0020")]),
        ],
    );
    s
}

#[test]
fn json_is_canonical_and_roundtrips() {
    let s = sample();
    let text = s.to_json();
    assert!(text.ends_with('\n'));
    // Offers by distributor and SKU, breaks by quantity, prices as written.
    let another = text.find("\"Another\"").expect("Another");
    let jlc = text.find("\"JLCPCB\"").expect("JLCPCB");
    assert!(another < jlc);
    assert!(text.contains("\"unit_price\": \"0.0011\""));
    assert!(text.find("\"0.0011\"") < text.find("\"0.0008\""));
    let back = Snapshot::from_json(&text).expect("read back");
    assert_eq!(back, s);
    assert_eq!(back.to_json(), text);
    assert_eq!(back.checksum(), s.checksum());
}

#[test]
fn insertion_order_does_not_change_the_text() {
    let a = sample();
    let mut b = Snapshot::new("2026-12-16");
    b.insert(
        "RC0402FR-0710KL",
        a.offers("RC0402FR-0710KL").iter().rev().cloned().collect(),
    );
    b.add_source("fixture");
    b.add_source("fixture");
    assert_eq!(a.to_json(), b.to_json());
    let mut c = a.clone();
    c.insert(
        "RC0402FR-0710KL",
        vec![offer(
            "JLCPCB",
            "C60490",
            "YAGEO",
            "RC0402FR-0710KL",
            9_999,
            &[(1, "0.0011")],
        )],
    );
    assert_ne!(a.checksum(), c.checksum());
    assert_eq!(c.offers("RC0402FR-0710KL").len(), 2);
}

#[test]
fn rejects_another_version_and_bad_prices() {
    let text = sample().to_json().replacen("\"version\": 1", "\"version\": 9", 1);
    assert_eq!(
        Snapshot::from_json(&text)
            .map(|_| ())
            .expect_err("version")
            .code(),
        "supply.snapshot_version"
    );
    let text = sample().to_json().replace("\"0.0011\"", "\"cheap\"");
    assert_eq!(
        Snapshot::from_json(&text).map(|_| ()).expect_err("price").code(),
        "supply.snapshot_syntax"
    );
}

#[test]
fn price_breaks_moq_and_extended_price() {
    let mut o = offer(
        "JLCPCB",
        "C1",
        "YAGEO",
        "X",
        100,
        &[(1, "0.10"), (10, "0.08"), (100, "0.05")],
    );
    assert_eq!(o.unit_price(1), Some(d("0.10")));
    assert_eq!(o.unit_price(9), Some(d("0.10")));
    assert_eq!(o.unit_price(10), Some(d("0.08")));
    assert_eq!(o.unit_price(250), Some(d("0.05")));
    assert_eq!(o.extended_price(20), Some(d("1.60")));
    o.moq = 100;
    assert_eq!(o.order_quantity(5), 100);
    assert_eq!(o.extended_price(5), Some(d("5.00")));
    assert!(o.in_stock(100));
    assert!(!o.in_stock(101));
    o.price_breaks.retain(|b| b.quantity > 1000);
    assert_eq!(o.unit_price(5), None);
}

#[test]
fn part_numbers_match_exactly_or_by_family_pattern() {
    assert!(mpn_matches("RC0402FR-0710KL", "rc0402fr-0710kl"));
    assert!(!mpn_matches("AP2112K-3.3TRG1", "TPAP2112K-3.3TRG1"));
    assert!(!mpn_matches("AP2112K-3.3TRG1", "AP2112K-3.3TRG1(MS)"));
    assert!(mpn_matches("GRM155R71C104K?*", "GRM155R71C104KA88D"));
    assert!(!mpn_matches("GRM155R71C104K?*", "GRM155R71C104K"));
    assert!(mpn_matches("GRM155R71C104K?*", "GRM155R71C104KA"));
    assert!(!mpn_matches("GRM155R71C104K?*", "GRM155R61C104KA88D"));
}

#[test]
fn manufacturer_spellings() {
    assert!(same_manufacturer("Yageo", "YAGEO"));
    assert!(same_manufacturer("Murata", "Murata Electronics"));
    assert!(same_manufacturer("Diodes Incorporated", "Diodes Inc."));
    assert!(!same_manufacturer("Diodes Incorporated", "TECH PUBLIC"));
    assert!(!same_manufacturer("", ""));
    assert!(same_manufacturer("GCT", "Global Connector Technology"));
    assert!(!same_manufacturer("GT", "Global Connector Technology"));
}

#[test]
fn offers_for_leave_out_clones() {
    let mut s = Snapshot::new("2026-12-16");
    s.insert(
        "AP2112K-3.3TRG1",
        vec![
            offer(
                "JLCPCB",
                "C51118",
                "Diodes Incorporated",
                "AP2112K-3.3TRG1",
                0,
                &[(1, "0.166")],
            ),
            offer(
                "JLCPCB",
                "C23380830",
                "TECH PUBLIC",
                "AP2112K-3.3TRG1",
                93_375,
                &[(1, "0.1108")],
            ),
        ],
    );
    let skus: Vec<&str> = s
        .offers_for("Diodes Incorporated", "AP2112K-3.3TRG1")
        .map(|o| o.sku.as_str())
        .collect();
    assert_eq!(skus, ["C51118"]);
    assert_eq!(s.file_name(), "supply/2026-12-16.json");
}

#[test]
fn mpn_patterns_at_their_edges() {
    assert!(mpn_matches("", ""));
    assert!(!mpn_matches("", "A"));
    assert!(!mpn_matches("A", ""));
    assert!(mpn_matches("*", ""));
    assert!(mpn_matches("*", "ANYTHING"));
    assert!(mpn_matches("AB**", "AB"));
    assert!(mpn_matches("AB*", "ABCD"));
    assert!(!mpn_matches("A*B", "AXB"), "a star only ends a pattern");
    assert!(mpn_matches("A?C", "abc"));
    assert!(!mpn_matches("A?C", "AC"));
    assert!(!mpn_matches("AB?", "AB"));
    assert!(mpn_matches("ab", "  AB  "));
    assert!(!mpn_matches("ABC", "AB"));
    assert!(!mpn_matches("AB", "ABC"));
}

#[test]
fn manufacturers_by_first_word_or_initials() {
    assert!(same_manufacturer("Yageo", "YAGEO"));
    assert!(same_manufacturer("Murata", "Murata Electronics"));
    assert!(same_manufacturer("Uniroyal", "UNI-ROYAL(Uniroyal Elec)"));
    assert!(same_manufacturer("GCT", "Global Connector Technology"));
    assert!(same_manufacturer("Global Connector Technology", "GCT"));
    assert!(
        !same_manufacturer("G", "Global"),
        "one letter is no set of initials"
    );
    assert!(!same_manufacturer("GC", "Global Connector Technology"));
    assert!(!same_manufacturer("Yageo", "Murata"));
    assert!(!same_manufacturer("", "Yageo"));
    assert!(!same_manufacturer("Yageo", "  "));
    assert!(
        !same_manufacturer("GCT Inc", "Global Connector Technology"),
        "initials only of a single word"
    );
    // LCSC writes the usual name in brackets.
    assert!(same_manufacturer("Hirose", "HRS(Hirose)"));
    assert!(same_manufacturer("Hirose Electric", "HRS(Hirose)"));
    assert!(same_manufacturer("Jiangsu Qin Heng", "WCH(Jiangsu Qin Heng)"));
    assert!(
        !same_manufacturer("Jiangsu Changjing", "WCH(Jiangsu Qin Heng)"),
        "a place names many makers"
    );
}
