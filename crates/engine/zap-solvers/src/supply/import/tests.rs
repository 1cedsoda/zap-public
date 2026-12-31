use super::{jlcpcb_private, shelf};
use crate::supply::snapshot::Offer;

/// Made up, with the columns jBOM 7.3.2 reads; not an export of an account.
const ACCOUNT: &str = "\u{feff}JLCPCB Part #,MFR Part #,Category,Description,Footprint,JLCPCB Parts Qty,\
Global Sourcing Parts Qty,Consigned Parts Qty,Unit Price($),Total Price($)\r\n\
C60490,RC0402FR-0710KL,Resistors,\"Chip Resistor, 10k \"\"1%\"\"\",0402,\"1,200\",0,0,0.0004,0.48\r\n\
C51118,AP2112K-3.3TRG1,Power,LDO,SOT-23-5,20,5,1,,\r\n\
,LOST,,,,1,0,0,1,1\r\n";

fn offers(text: &str) -> Vec<Offer> {
    let imported = jlcpcb_private(text, "2026-12-20").expect("account");
    imported.snapshot.parts.into_values().flatten().collect()
}

#[test]
fn an_account_becomes_offers_with_its_own_prices() {
    let imported = jlcpcb_private(ACCOUNT, "2026-12-20").expect("account");
    assert_eq!(imported.snapshot.date, "2026-12-20");
    let r = &imported.snapshot.offers("RC0402FR-0710KL")[0];
    assert_eq!((r.sku.as_str(), r.stock), ("C60490", 1200));
    assert_eq!(
        r.unit_price(100).map(|p| p.to_string()).as_deref(),
        Some("0.0004")
    );
    assert_eq!(r.attributes["jlcpcb.library"], "private");
    let ldo = &imported.snapshot.offers("AP2112K-3.3TRG1")[0];
    assert_eq!(ldo.stock, 26);
    assert_eq!(imported.notes.len(), 2, "{:?}", imported.notes);
    assert!(imported.notes[0].contains("no price"));
    assert!(imported.notes[1].starts_with("line 4"));
}

#[test]
fn columns_are_found_by_name() {
    let text = "note\nMFR Part #,JLC Part #,Consigned Parts Qty\nX1,C1,4\nX1,C1,3\n";
    let found = offers(text);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].sku.as_str(), found[0].stock), ("C1", 7));
}

#[test]
fn what_is_no_account_is_an_error() {
    for text in [
        "",
        "mpn,quantity\nX1,3\n",
        "JLCPCB Part #,JLCPCB Parts Qty\nC1,3\n",
        "JLCPCB Part #,MFR Part #\nC1,X1\n",
        "JLCPCB Part #,MFR Part #,JLCPCB Parts Qty\nC1,X1,many\n",
        "JLCPCB Part #,MFR Part #,JLCPCB Parts Qty,Unit Price($)\nC1,X1,1,cheap\n",
    ] {
        let error = jlcpcb_private(text, "2026-12-20").expect_err(text);
        assert_eq!(error.code(), "supply.account_syntax", "{text}");
    }
}

#[test]
fn a_shelf_keeps_two_makers_of_one_number_apart() {
    let text = "mpn,quantity,manufacturer\nLM358,3,TI\nLM358,5,ST\n";
    let snapshot = shelf(text, "2026-12-20").expect("shelf").snapshot;
    let found: Vec<(&str, u64)> = snapshot
        .offers("LM358")
        .iter()
        .map(|o| (o.manufacturer.as_str(), o.stock))
        .collect();
    assert_eq!(found, [("ST", 5), ("TI", 3)]);
}
