use std::collections::BTreeMap;

use zap_model::Value;

use super::value_label;
use zap_model::schematic::PassiveKind;

#[test]
fn value_labels() {
    let mut params = BTreeMap::new();
    assert_eq!(value_label(&params, Some(PassiveKind::Resistor)), None);
    params.insert("resistance".to_owned(), Value::Str("10k".to_owned()));
    assert_eq!(
        value_label(&params, Some(PassiveKind::Resistor)).as_deref(),
        Some("10k")
    );
    assert_eq!(value_label(&params, None), None);
    params.insert("value".to_owned(), Value::Int(470));
    assert_eq!(value_label(&params, None).as_deref(), Some("470"));
    let mut diode = BTreeMap::new();
    let mut fields = BTreeMap::new();
    fields.insert("mpn".to_owned(), Value::Str("ZHCS1000TA".to_owned()));
    fields.insert("manufacturer".to_owned(), Value::Str("Diodes".to_owned()));
    diode.insert(
        "part".to_owned(),
        Value::Struct {
            ty: "PartId".to_owned(),
            fields,
        },
    );
    assert_eq!(
        value_label(&diode, Some(PassiveKind::Schottky)).as_deref(),
        Some("ZHCS1000TA")
    );
    // A struct without a part number shows its type, never its whole record.
    let mut other = BTreeMap::new();
    other.insert(
        "datasheet".to_owned(),
        Value::Str("https://example.com/a.pdf".to_owned()),
    );
    let record = Value::Struct {
        ty: "Source".to_owned(),
        fields: other,
    };
    assert_eq!(super::short_text(&record).as_deref(), Some("Source"));
}
