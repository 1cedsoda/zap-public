use std::collections::BTreeMap;

use zap_model::Value;

use super::{PartId, Source};

fn part(source: Option<&str>) -> Value {
    let mut fields = BTreeMap::from([
        ("manufacturer".to_owned(), Value::Str("Diodes".to_owned())),
        ("mpn".to_owned(), Value::Str("AP2112K-3.3TRG1".to_owned())),
        (
            "datasheet".to_owned(),
            Value::Str("https://example.com/ap2112.pdf".to_owned()),
        ),
    ]);
    if let Some(source) = source {
        fields.insert("source".to_owned(), Value::variant("Source", source));
    }
    Value::Struct {
        ty: "PartId".to_owned(),
        fields,
    }
}

#[test]
fn reads_a_part_id_struct() {
    let id = PartId::from_value(&part(Some("Datasheet"))).expect("part");
    assert_eq!(id.to_string(), "Diodes AP2112K-3.3TRG1");
    assert_eq!(id.source, Source::Datasheet);
    assert!(id.orderable());
    assert_eq!(
        PartId::from_value(&part(None)).map(|p| p.source),
        Some(Source::Unverified)
    );
    assert_eq!(PartId::from_value(&part(Some("Rumour"))), None);
    assert_eq!(PartId::from_value(&Value::Str("x".to_owned())), None);
}
