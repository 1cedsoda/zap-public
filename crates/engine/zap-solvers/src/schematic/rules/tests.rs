use super::{PASSIVES, turning};
use zap_model::schematic::{PassiveKind, SymbolKind};

#[test]
fn every_passive_kind_has_one_rule() {
    let kinds = [
        PassiveKind::Resistor,
        PassiveKind::Capacitor,
        PassiveKind::PolarizedCapacitor,
        PassiveKind::Inductor,
        PassiveKind::Ferrite,
        PassiveKind::Diode,
        PassiveKind::Zener,
        PassiveKind::Tvs,
        PassiveKind::Led,
        PassiveKind::Crystal,
    ];
    for kind in kinds {
        assert_eq!(PASSIVES.iter().filter(|(k, _)| *k == kind).count(), 1, "{kind:?}");
        assert!(turning(SymbolKind::Passive(kind)).free);
    }
    assert!(turning(SymbolKind::Passive(PassiveKind::Led)).polarized);
    assert!(!turning(SymbolKind::Passive(PassiveKind::Resistor)).polarized);
}

#[test]
fn boxes_keep_their_orientation() {
    assert!(!turning(SymbolKind::Part).free);
    assert!(!turning(SymbolKind::Block).free);
    assert!(!turning(SymbolKind::Part).hosted);
    assert!(turning(SymbolKind::Port).hosted);
}
