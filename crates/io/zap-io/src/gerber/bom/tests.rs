use zap_base::diag::Span;
use zap_base::num::Interval;
use zap_base::units::{Dim, DisplayOptions};
use zap_model::{ComponentDef, Path, Range, Value};

use super::*;

fn ohm(lo: f64, hi: f64) -> Value {
    Value::quantity(Dim::RESISTANCE, Interval::new(lo, hi))
}

#[test]
fn parts_group_by_value_and_generic_values_show_their_range() {
    let mut d = crate::gerber::tests::design();
    let r3 = Path::parse("r3").expect("path");
    let range = Value::Range(Box::new(Range::Span {
        min: Some(ohm(330.0, 330.0)),
        max: Some(ohm(360.0, 360.0)),
        nominal: Some(ohm(340.0, 340.0)),
    }));
    d.record_param(&r3, "value", range).expect("value");
    // `j1` is a curated part: its `PartId` fills the manufacturer columns.
    let part_id = Value::Struct {
        ty: "PartId".to_owned(),
        fields: [
            ("manufacturer".to_owned(), Value::Str("Molex".to_owned())),
            ("mpn".to_owned(), Value::Str("22-23-2041".to_owned())),
        ]
        .into_iter()
        .collect(),
    };
    d.record_param(&Path::parse("j1").expect("path"), PART_PARAM, part_id)
        .expect("part");
    let lines = lines(&d, &crate::gerber::tests::footprints(), &DisplayOptions::ascii());
    let refs: Vec<Vec<&str>> = lines
        .iter()
        .map(|l| l.references.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(refs, [vec!["j1"], vec!["r1", "r2"], vec!["r3"]]);
    let generic = lines[2].value.as_ref().expect("value");
    assert_eq!(generic.nominal.as_deref(), Some("340Ohm"));
    assert_eq!(generic.min.as_deref(), Some("330Ohm"));
    assert_eq!(generic.max.as_deref(), Some("360Ohm"));
    assert!(lines[0].value.is_none());
    assert_eq!(lines[0].mpn.as_deref(), Some("22-23-2041"));
    assert_eq!(lines[1].manufacturer, None);
    let csv = write_csv(&lines);
    assert!(csv.starts_with(CSV_HEADER));
    assert!(csv.contains("2,2,\"r1 r2\",\"R\",\"\",\"\",\"10k\""), "{csv}");
    assert!(csv.contains("\"Molex\",\"22-23-2041\""), "{csv}");
    let json = write_json("demo", &lines);
    assert!(json.contains("\"references\": [\"r1\", \"r2\"]"), "{json}");
    assert!(json.contains("\"nominal\": \"340Ohm\""), "{json}");
    assert!(json.contains("\"mpn\": \"22-23-2041\""), "{json}");
}

/// Buys `j1` as another part than the design names, and `j2` as named.
#[derive(Debug)]
struct Second;

impl BomSupplier for Second {
    fn supply(&self, references: &[String]) -> Option<BomSupply> {
        let part = self.chosen(references.first()?)?.part;
        Some(BomSupply {
            alternates: vec![part.to_string(), "Molex 22-23-2042".to_owned()],
            manufacturer: part.manufacturer,
            mpn: part.mpn,
            distributor: "JLCPCB".to_owned(),
            sku: "C1".to_owned(),
            ordered: 1,
            currency: "USD".to_owned(),
            unit_price: None,
            extended_price: None,
        })
    }

    fn chosen(&self, reference: &str) -> Option<Chosen> {
        let (manufacturer, mpn) = match reference {
            "j1" => ("Clone", "KK-2"),
            "j2" => ("Molex", "22-23-2041"),
            _ => return None,
        };
        let (manufacturer, mpn) = (manufacturer.to_owned(), mpn.to_owned());
        Some(Chosen {
            part: PartName { manufacturer, mpn },
            named: None,
            source: String::new(),
        })
    }
}

/// Equal parts that are bought as different ones have a line each, and the named part is an alternate of the other.
#[test]
fn a_line_is_what_is_bought() {
    let name = |maker: &str, mpn: &str| Value::Struct {
        ty: "PartId".to_owned(),
        fields: BTreeMap::from([
            ("manufacturer".to_owned(), Value::Str(maker.to_owned())),
            ("mpn".to_owned(), Value::Str(mpn.to_owned())),
        ]),
    };
    let mut d = Design::new();
    d.define_component(ComponentDef::new("Header").part())
        .expect("def");
    d.define_component(ComponentDef::new("Board")).expect("def");
    d.instantiate(Path::root(), "Board", Span::DETACHED)
        .expect("root");
    for path in ["j1", "j2", "j3"] {
        let path = Path::parse(path).expect("path");
        d.instantiate(path.clone(), "Header", Span::DETACHED)
            .expect("part");
        d.record_param(&path, PART_PARAM, name("Molex", "22-23-2041"))
            .expect("param");
    }
    let lines = purchased(
        &d,
        &Footprints::default(),
        &DisplayOptions::default(),
        &[],
        Some(&Second),
    );
    let said = |l: &BomLine| {
        let alternates = l.supply.as_ref().map(|s| s.alternates.join("; "));
        (
            l.references.join(" "),
            l.mpn.clone().unwrap_or_default(),
            alternates,
        )
    };
    let said: Vec<_> = lines.iter().map(said).collect();
    let line = |reference: &str, mpn: &str, alternates: Option<&str>| {
        (
            reference.to_owned(),
            mpn.to_owned(),
            alternates.map(str::to_owned),
        )
    };
    assert_eq!(
        said,
        [
            line("j3", "22-23-2041", None),
            line("j1", "KK-2", Some("Molex 22-23-2042; Molex 22-23-2041")),
            line("j2", "22-23-2041", Some("Molex 22-23-2042")),
        ]
    );
}
