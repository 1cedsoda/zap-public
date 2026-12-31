use crate::*;
use std::collections::BTreeMap;
use zs_connect::{Offer, PriceBreak};

fn part(mpn: &str, manufacturer: &str) -> Candidate {
    Candidate {
        part: format!("{manufacturer}/{mpn}"),
        mpn: mpn.into(),
        manufacturer: manufacturer.into(),
    }
}

#[derive(Default)]
struct World {
    parts: Vec<Candidate>,
    skus: Vec<(&'static str, &'static str, Candidate)>,
    offers: BTreeMap<String, Vec<Offer>>,
}

impl Catalogue for World {
    fn by_number(&self, _: &str) -> Vec<Candidate> {
        self.parts.clone()
    }
    fn by_sku(&self, connection: &str, sku: &str) -> Option<Candidate> {
        let found = self.skus.iter().find(|(c, s, _)| *c == connection && *s == sku)?;
        Some(found.2.clone())
    }
}

impl Offers for World {
    fn offers(&self, part: &Candidate) -> Vec<Offer> {
        self.offers.get(&part.mpn).cloned().unwrap_or_default()
    }
}

struct Models;

impl CadModels for Models {
    fn state(&self, part: &Candidate, kind: CadKind) -> CadState {
        match (part.mpn.as_str(), kind) {
            (_, CadKind::Symbol) => CadState::Available,
            ("A1", _) => CadState::Missing,
            _ => CadState::Impossible {
                reason: "no drawing".into(),
            },
        }
    }
}

fn offer(connection: &str, moq: u64, stock: u64, price: f64) -> Offer {
    let mut o = Offer::new(connection, &format!("{connection}-sku"), "acme", "x");
    o.moq = moq;
    o.stock = stock;
    o.currency = "EUR".into();
    o.price_breaks = vec![PriceBreak {
        quantity: 1,
        unit_price: price,
    }];
    o
}

fn wanted(mpn: &str, quantity: u64) -> (BomLine, Match) {
    let line = BomLine {
        quantity,
        mpn: Some(mpn.into()),
        ..Default::default()
    };
    let m = Match::Exact {
        part: part(mpn, "acme"),
    };
    (line, m)
}

fn options(orders: &[(&str, f64, f64)]) -> Options<'static> {
    Options {
        boards: 10,
        currency: "EUR",
        rates: None,
        orders: orders
            .iter()
            .map(|(c, shipping, minimum)| {
                let rule = OrderRule {
                    shipping: *shipping,
                    minimum: *minimum,
                };
                ((*c).to_owned(), rule)
            })
            .collect(),
        include_probable: false,
    }
}

fn sellers(s: &Split) -> Vec<&str> {
    s.buys.iter().map(|b| b.connection.as_str()).collect()
}

#[test]
fn kicad_export() {
    let p = parse(concat!(
        "\"Reference\",\"Value\",\"Footprint\",\"Qty\",\"DNP\",\"MPN\"\n",
        "\"C1,C2,C3\",\"100n\",\"Capacitor_SMD:C_0402\",\"3\",\"\",\"CL05B104\"\n",
        "\"R1-R3\",\"10k\",\"Resistor_SMD:R_0402\",\"4\",\"\",\"~\"\n",
        "\"U1\",\"NE555\",\"SO-8\",\"1\",\"DNP\",\"NE555DR\"\n",
    ));
    assert_eq!(p.source, Source::Table { delimiter: ',' });
    assert_eq!(p.lines.len(), 3);
    assert_eq!(p.lines[0].designators, ["C1", "C2", "C3"]);
    assert_eq!(p.lines[0].mpn.as_deref(), Some("CL05B104"));
    assert_eq!(p.lines[1].designators, ["R1", "R2", "R3"]);
    assert_eq!(p.lines[1].mpn, None);
    assert_eq!(
        p.lines[1].warnings,
        [Warning::QuantityMismatch {
            stated: 4,
            designators: 3
        }]
    );
    assert!(p.lines[2].dnp && !p.lines[0].dnp);
}

#[test]
fn altium_export_with_preamble_tabs_and_utf16() {
    let text = "Bill of Materials\n\nComment\tDescription\tDesignator\tFootprint\tQuantity\t\
                Manufacturer 1\tManufacturer Part Number 1\n\
                LDO\tRegulator, 3.3V\tU1, U2\tSOT-25\t2\tDiodes\tAP2112K-3.3TRG1\n\
                \t\tMP1\t\t1\t\t\n";
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    let p = parse(&decode(&bytes));
    assert_eq!(p.source, Source::Table { delimiter: '\t' });
    assert_eq!(p.lines.len(), 1);
    let l = &p.lines[0];
    assert_eq!((l.row, l.quantity), (4, 2));
    assert_eq!(l.manufacturer.as_deref(), Some("Diodes"));
    assert_eq!(l.mpn.as_deref(), Some("AP2112K-3.3TRG1"));
    // The row without a part is reported, not lost.
    assert_eq!(p.skipped.len(), 1);
}

#[test]
fn semicolons_and_quantities() {
    let p = parse("Designator;Quantity;LCSC Part #;Comment\nR1;1,000;C1;a\nR2;1.000;C2;b\nR3;2.0;C3;c\n");
    assert_eq!(p.source, Source::Table { delimiter: ';' });
    let q: Vec<u64> = p.lines.iter().map(|l| l.quantity).collect();
    assert_eq!(q, [1000, 1, 2]);
    // `1.000` is a thousand in one country and one in another.
    assert_eq!(
        p.lines[1].warnings,
        [Warning::QuantityUnreadable { text: "1.000".into() }]
    );
    assert_eq!(p.lines[0].skus, [("jlcpcb".into(), "C1".into())]);
}

#[test]
fn pasted_text_in_any_order() {
    let p = parse("AP2112K-3.3TRG1 10\n10x NE555DR\n\n0430450400\t5\nU1 U2 LM358\nthanks!\n");
    assert_eq!(p.source, Source::Text);
    let got: Vec<(&str, u64)> = p
        .lines
        .iter()
        .map(|l| (l.mpn.as_deref().unwrap(), l.quantity))
        .collect();
    assert_eq!(
        got,
        [
            ("AP2112K-3.3TRG1", 10),
            ("NE555DR", 10),
            ("0430450400", 5),
            ("LM358", 2)
        ]
    );
    assert_eq!(p.skipped, [(6, "thanks!".into())]);
    assert_eq!(parse("").lines, vec![]);
}

#[test]
fn matching_says_why_it_doubts() {
    let line = |mpn: Option<&str>, maker: Option<&str>, value: Option<&str>| BomLine {
        mpn: mpn.map(str::to_owned),
        manufacturer: maker.map(str::to_owned),
        value: value.map(str::to_owned),
        ..Default::default()
    };
    let w = World {
        parts: vec![part("X100", "acme"), part("X100", "zeta"), part("Y200", "acme")],
        skus: vec![("jlcpcb", "C7", part("X100", "zeta"))],
        ..Default::default()
    };
    let doubt = |l: &BomLine| match match_line(l, &w) {
        Match::Probable { doubt, .. } => Some(doubt),
        _ => None,
    };
    let exact = |l: &BomLine| match match_line(l, &w) {
        Match::Exact { part } => Some(part.part),
        _ => None,
    };
    assert_eq!(
        exact(&line(Some("x100"), Some("Acme"), None)).as_deref(),
        Some("acme/X100")
    );
    assert_eq!(
        exact(&line(Some("Y200"), None, None)).as_deref(),
        Some("acme/Y200")
    );
    assert_eq!(
        doubt(&line(Some("X100"), None, None)),
        Some(Doubt::SeveralManufacturers)
    );
    assert_eq!(
        doubt(&line(Some("Y200"), Some("zeta"), None)),
        Some(Doubt::OtherManufacturer)
    );
    assert_eq!(
        doubt(&line(Some("Y200-TR"), None, None)),
        Some(Doubt::PackagingSuffix)
    );
    assert_eq!(doubt(&line(None, None, Some("Y200"))), Some(Doubt::FromValue));
    assert_eq!(match_line(&line(Some("Q1"), None, None), &w), Match::None);
    // The distributor number settles which manufacturer is meant, or contradicts the number.
    let mut l = line(Some("X100"), None, None);
    l.skus = vec![("jlcpcb".into(), "C7".into())];
    assert_eq!(exact(&l).as_deref(), Some("zeta/X100"));
    l.mpn = Some("Y200".into());
    assert_eq!(doubt(&l), Some(Doubt::SkuDisagrees));
}

#[test]
fn shipping_decides_whether_a_split_pays() {
    let mut w = World::default();
    w.offers.insert(
        "A1".into(),
        vec![offer("one", 1, 999, 1.0), offer("two", 1, 999, 0.8)],
    );
    w.offers.insert(
        "B1".into(),
        vec![offer("one", 1, 999, 1.0), offer("two", 1, 999, 2.0)],
    );
    let lines = || vec![wanted("A1", 1), wanted("B1", 1)];
    // Free shipping: each part where it is cheapest, 8 + 10.
    let r = price(lines(), &w, &Models, &options(&[]));
    assert_eq!(sellers(&r.best), ["two", "one"]);
    assert!((r.best.total - 18.0).abs() < 1e-9);
    assert!((r.one_order.unwrap().total - 20.0).abs() < 1e-9);
    // The second parcel costs more than the 2 it saves.
    let r = price(
        lines(),
        &w,
        &Models,
        &options(&[("one", 5.0, 0.0), ("two", 5.0, 0.0)]),
    );
    assert_eq!(sellers(&r.best), ["one", "one"]);
    assert!((r.best.total - 25.0).abs() < 1e-9);
    // A minimum order value makes the small order at `two` pointless.
    let r = price(lines(), &w, &Models, &options(&[("two", 0.0, 50.0)]));
    assert_eq!(sellers(&r.best), ["one", "one"]);
}

#[test]
fn shortages_single_sources_and_cad_per_line() {
    let mut w = World::default();
    w.offers.insert(
        "A1".into(),
        vec![offer("one", 1, 60, 1.0), offer("two", 1, 30, 1.0)],
    );
    w.offers.insert("B1".into(), vec![offer("one", 1, 999, 1.0)]);
    let mut dnp = wanted("B1", 1);
    dnp.0.dnp = true;
    let lines = vec![wanted("A1", 4), wanted("B1", 1), wanted("A1", 6), dnp];
    let r = price(lines, &w, &Models, &options(&[]));
    // Both A1 lines are one demand of 100 pieces; 90 exist.
    assert_eq!(r.best.shortages.len(), 1);
    let s = &r.best.shortages[0];
    assert_eq!((s.line, s.needed, s.missing), (0, 100, 10));
    assert_eq!(sellers(&r.best), ["one", "two", "one"]);
    let single: Vec<bool> = r.lines.iter().map(|l| l.single_source).collect();
    assert_eq!(single, [false, true, false, false]);
    assert_eq!(r.lines[3].status, Status::NotPopulated);
    let states = |i: usize| -> Vec<CadState> { r.lines[i].cad.iter().map(|c| c.state.clone()).collect() };
    assert_eq!(
        states(0),
        [CadState::Available, CadState::Missing, CadState::Missing]
    );
    assert!(matches!(states(1)[2], CadState::Impossible { .. }));
}

#[test]
fn a_line_without_offers_is_short_and_a_probable_one_waits() {
    let mut probable = wanted("B1", 1);
    probable.1 = Match::Probable {
        parts: vec![part("B1", "acme")],
        doubt: Doubt::FromValue,
    };
    let r = price(
        vec![wanted("A1", 1), probable.clone()],
        &World::default(),
        &Models,
        &options(&[]),
    );
    assert_eq!(r.best.shortages[0].missing, 10);
    assert_eq!(r.lines[1].status, Status::NeedsConfirmation);
    // Its models are shown all the same.
    assert_eq!(r.lines[1].cad.len(), 3);
    assert_eq!(r.one_order, None);
    let all = Options {
        include_probable: true,
        ..options(&[])
    };
    let r = price(vec![probable], &World::default(), &Models, &all);
    assert_eq!(r.lines[0].status, Status::Wanted);
}

#[test]
fn many_distributors_still_find_a_cheap_order() {
    let names: Vec<String> = (0..15).map(|i| format!("d{i:02}")).collect();
    let mut w = World::default();
    let all = |price: f64| names.iter().map(|n| offer(n, 1, 999, price)).collect();
    w.offers.insert("A1".into(), all(1.0));
    w.offers.insert("B1".into(), all(1.0));
    let rules: Vec<(&str, f64, f64)> = names.iter().map(|n| (n.as_str(), 5.0, 0.0)).collect();
    let r = price(
        vec![wanted("A1", 1), wanted("B1", 1)],
        &w,
        &Models,
        &options(&rules),
    );
    assert_eq!(r.best.orders.len(), 1);
    assert!((r.best.total - 25.0).abs() < 1e-9);
}
