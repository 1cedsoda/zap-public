use super::*;

fn asked(stated: &[SupplyLayer], layer: Option<LayerKind>, keys: &[&str]) -> Option<Vec<String>> {
    let lookup = |name: &str| keys.contains(&name).then(|| "key".to_owned());
    let layer = layer.map(|kind| LayerName::new(kind, ""));
    default_sources(stated, layer.as_ref(), &lookup).ok()
}

const JLCPCB: [&str; 3] = jlcpcb_api::KEYS;
const MOUSER: &str = "MOUSER_API_KEY";

#[test]
fn who_has_a_key_is_asked_for_the_layer_its_offers_belong_to() {
    let all = [JLCPCB[0], JLCPCB[1], JLCPCB[2], MOUSER];
    let sellers = SupplyLayer::Distributors(vec!["Mouser".to_owned()]);
    let names = |names: &[&str]| Some(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>());
    assert_eq!(asked(&[], None, &all), names(&["mouser", "jlcpcb-api"]));
    assert_eq!(
        asked(&[SupplyLayer::Jlcpcb, sellers.clone()], None, &all),
        names(&["jlcpcb-api"])
    );
    assert_eq!(
        asked(&[SupplyLayer::Jlcpcb, sellers.clone()], None, &[MOUSER]),
        names(&["mouser"])
    );
    assert_eq!(
        asked(&[sellers], Some(LayerKind::Distributors), &all),
        names(&["mouser"])
    );
    // Offers of Mouser would take the order numbers of the parts JLCPCB assembles.
    assert_eq!(asked(&[SupplyLayer::Jlcpcb], None, &[MOUSER]), None);
    // Half a key is none.
    assert_eq!(asked(&[], None, &JLCPCB[..2]), None);
}
