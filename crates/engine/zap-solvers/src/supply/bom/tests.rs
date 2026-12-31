use zap_base::num::Decimal;

use super::{priced, priced_csv, supply_of, totals};
use crate::supply::layers::Supply;
use crate::supply::lock::{Lock, LockedOffer, LockedPart, PartOrigin};
use crate::supply::snapshot::Snapshot;
use crate::supply::snapshot::tests::offer;

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

fn entry(mpn: &str, sku: Option<&str>) -> LockedPart {
    LockedPart {
        def: "std::passive::Resistor".to_owned(),
        inputs: String::new(),
        origin: PartOrigin::Family,
        manufacturer: "Yageo".to_owned(),
        mpn: mpn.to_owned(),
        family: "Yageo RC".to_owned(),
        component: String::new(),
        package: "Chip(I0402)".to_owned(),
        footprint: String::new(),
        reason: String::new(),
        values: Default::default(),
        alternates: Vec::new(),
        breaks: Vec::new(),
        shelves: Default::default(),
        offer: sku.map(|sku| LockedOffer {
            layer: String::new(),
            distributor: "JLCPCB".to_owned(),
            sku: sku.to_owned(),
            currency: "USD".to_owned(),
            unit_price: d("0.0011"),
        }),
    }
}

fn fixture() -> (Lock, Supply) {
    let mut lock = Lock::new(1);
    lock.parts
        .insert("r1".to_owned(), entry("RC0402FR-0710KL", Some("C60490")));
    lock.parts
        .insert("r2".to_owned(), entry("RC0402FR-0710KL", Some("C60490")));
    lock.parts.insert("r3".to_owned(), entry("RC0402FR-074K7L", None));
    let mut open = entry("", None);
    open.origin = PartOrigin::Open;
    lock.parts.insert("x".to_owned(), open);
    let mut snapshot = Snapshot::new("2026-12-16");
    let mut o = offer(
        "JLCPCB",
        "C60490",
        "YAGEO",
        "RC0402FR-0710KL",
        10_000,
        &[(1, "0.0011"), (1000, "0.0008")],
    );
    o.moq = 20;
    snapshot.insert("RC0402FR-0710KL", vec![o]);
    let file = "supply/2026-12-16.json".to_owned();
    (lock, Supply::flat(Some((file, snapshot))))
}

#[test]
fn lines_group_by_part_and_offer_and_price_at_quantity() {
    let (lock, snapshot) = fixture();
    let lines = priced(&lock, &snapshot, 5);
    assert_eq!(lines.len(), 2);
    let r = &lines[0];
    assert_eq!((r.mpn.as_str(), r.sku.as_str()), ("RC0402FR-0710KL", "C60490"));
    assert_eq!(r.references, ["r1", "r2"]);
    assert_eq!((r.needed, r.ordered), (10, 20));
    assert_eq!(r.extended_price, Some(d("0.0220")));
    assert_eq!(r.in_stock, Some(true));
    let big = priced(&lock, &snapshot, 500);
    assert_eq!((big[0].needed, big[0].unit_price), (1000, Some(d("0.0008"))));
    assert!(lines[1].unit_price.is_none());
    assert_eq!(totals(&lines).get("USD"), Some(&d("0.0220")));
    let csv = priced_csv(&lines);
    assert!(
        csv.lines().nth(1).is_some_and(
            |l| l.starts_with("Yageo,RC0402FR-0710KL,JLCPCB,C60490,r1 r2,10,20,USD,0.0011,0.0220,yes")
        ),
        "{csv}"
    );
}

#[test]
fn a_bom_line_gets_its_supply_only_when_its_parts_agree() {
    let (lock, snapshot) = fixture();
    let line = supply_of(&lock, &snapshot, &["r1".to_owned(), "r2".to_owned()], 1).expect("line");
    assert_eq!(line.sku, "C60490");
    assert!(supply_of(&lock, &snapshot, &["r1".to_owned(), "r3".to_owned()], 1).is_none());
    assert!(supply_of(&lock, &snapshot, &["x".to_owned()], 1).is_none());
    // Without the snapshot the locked price is used.
    let line = supply_of(&lock, &Supply::default(), &["r1".to_owned()], 3).expect("line");
    assert_eq!(line.extended_price, Some(d("0.0033")));
}

#[test]
fn pieces_of_a_shelf_are_counted_once() {
    use crate::supply::layers::{Layer, LayerName};
    let shelf = |pieces: u64| -> LockedPart {
        LockedPart {
            shelves: [("shelf/lab".to_owned(), pieces)].into(),
            ..entry("RC0402FR-0710KL", None)
        }
    };
    let mut lock = Lock::new(10);
    lock.parts.insert("r1".to_owned(), shelf(2));
    lock.parts.insert("r2".to_owned(), shelf(10));
    let supply = |stock: u64| {
        let mut snapshot = Snapshot::new("2026-12-16");
        snapshot.insert(
            "RC0402FR-0710KL",
            vec![offer("shelf", "", "Yageo", "RC0402FR-0710KL", stock, &[])],
        );
        Supply::layered(vec![Layer {
            name: LayerName::parse("shelf/lab"),
            only: Vec::new(),
            file: String::new(),
            snapshot,
        }])
    };
    // Different shares are still one line.
    let lines = priced(&lock, &supply(12), 10);
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].needed, lines[0].on_hand), (20, 12));
    let own = |path: &str, boards: u64| {
        let line = supply_of(&lock, &supply(12), &[path.to_owned()], boards).expect("line");
        line.on_hand
    };
    assert_eq!((own("r1", 10), own("r2", 10)), (2, 10));
    // For fewer boards what `r2` leaves goes to `r1`.
    assert_eq!((own("r1", 6), own("r2", 6)), (6, 6));

    let claims = |stock: u64| supply(stock).overclaimed(lock.parts.iter().map(|(k, p)| (k.as_str(), p)));
    assert_eq!(claims(12), []);
    let over = claims(11);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].0, "r2");
    assert_eq!(Supply::default().overclaimed([("r2", &shelf(10))]), []);

    // Two contexts that are ordered together: 4 boards, then 6.
    let part = shelf(5);
    let of = |skip, boards| part.shelves_of(skip, boards).values().sum::<u64>();
    assert_eq!((of(0, 4), of(4, 6), of(5, 1)), (4, 1, 0));
}
