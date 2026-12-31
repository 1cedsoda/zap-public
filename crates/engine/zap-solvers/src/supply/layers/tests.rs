use super::{Draw, Layer, LayerKind, LayerName, OfferId, Supply, Taken, Tier, draw};
use crate::supply::snapshot::tests::offer;
use crate::supply::snapshot::{Offer, Snapshot};

const RC: &str = "RC0402FR-0710KL";

fn name(text: &str) -> LayerName {
    LayerName::parse(text).expect("layer")
}

fn layer(of: &str, offers: Vec<Offer>) -> Layer {
    let mut snapshot = Snapshot::new("2026-12-16");
    for o in offers {
        snapshot.insert(&o.mpn.clone(), vec![o]);
    }
    let name = name(of);
    Layer {
        file: format!("{}/{}", name.dir(), snapshot.date),
        name: Some(name),
        only: Vec::new(),
        snapshot,
    }
}

/// 3 on a shelf, 20 in the account, plenty in the public library.
fn supply() -> Supply {
    Supply::layered(vec![
        layer("shelf/lab", vec![offer("shelf", "", "Yageo", RC, 3, &[])]),
        layer(
            "jlcpcb_private/acme",
            vec![offer("JLCPCB", "C60490", "", RC, 20, &[(1, "0.0004")])],
        ),
        layer(
            "jlcpcb",
            vec![offer("JLCPCB", "C60490", "YAGEO", RC, 90_000, &[(1, "0.0011")])],
        ),
    ])
}

fn tiers(supply: &Supply, layers: &[&str]) -> Vec<Tier> {
    let of = Draw {
        by: "Jlcpcb".to_owned(),
        layers: layers.iter().map(|l| name(l)).collect(),
    };
    let mut found = supply.orderable(Some(&of), "Yageo", RC);
    assert_eq!(found.len(), 1);
    found.remove(0).tiers
}

#[test]
fn names_are_directories() {
    for text in [
        "shelf/lab-berlin",
        "jlcpcb_private/acme",
        "jlcpcb",
        "distributors",
    ] {
        assert_eq!(name(text).to_string(), text);
    }
    assert_eq!(name("shelf/lab").dir(), "supply/shelf/lab");
    for text in [
        "",
        "shelf",
        "shelf/",
        "jlcpcb/x",
        "shelf/..",
        "shelf/a/b",
        "bin/x",
    ] {
        assert_eq!(LayerName::parse(text), None, "{text}");
    }
    assert!(!LayerName::new(LayerKind::Shelf, "../x").is_directory());
}

#[test]
fn a_shelf_is_used_up_and_the_first_layer_that_can_deliver_hides_the_rest() {
    let supply = supply();
    let all = ["shelf/lab", "jlcpcb_private/acme", "jlcpcb"];
    let few = draw(&tiers(&supply, &all), 10, None);
    let shelf = Taken {
        layer: "shelf/lab".to_owned(),
        quantity: 3,
    };
    assert_eq!((few.taken, few.buy, few.tier), (vec![shelf], 7, Some(1)));
    // The account has too few for this one.
    assert_eq!(draw(&tiers(&supply, &all), 100, None).tier, Some(2));
    assert_eq!(draw(&tiers(&supply, &all), 2, None).buy, 0);
    // Where nobody has enough, the first that has the part.
    let short = draw(&tiers(&supply, &["jlcpcb_private/acme"]), 100, None);
    assert_eq!((short.buy, short.tier), (100, Some(0)));
}

#[test]
fn a_locked_offer_is_bought_again() {
    let supply = supply();
    let public = OfferId {
        layer: "jlcpcb".to_owned(),
        distributor: "JLCPCB".to_owned(),
        sku: "C60490".to_owned(),
    };
    let tiers = tiers(&supply, &["jlcpcb_private/acme", "jlcpcb"]);
    assert_eq!(draw(&tiers, 5, Some(&public)).tier, Some(1));
    let price = |layer: &str| {
        let id = OfferId {
            layer: layer.to_owned(),
            ..public.clone()
        };
        supply
            .find(&id)
            .and_then(|o| o.unit_price(1))
            .map(|p| p.to_string())
    };
    assert_eq!(price("jlcpcb").as_deref(), Some("0.0011"));
    assert_eq!(price("jlcpcb_private/acme").as_deref(), Some("0.0004"));
    assert_eq!(price("shelf/other"), None);
}

#[test]
fn an_account_learns_the_maker_from_the_public_library() {
    let supply = supply();
    let account = &supply.layers()[1].snapshot;
    assert_eq!(account.offers(RC)[0].manufacturer, "YAGEO");
    let draw = Draw {
        by: String::new(),
        layers: vec![name("jlcpcb_private/acme")],
    };
    assert!(supply.orderable(Some(&draw), "Vishay", RC).is_empty());
}

#[test]
fn the_checksum_follows_order_and_contents() {
    let one = supply();
    assert_eq!(one.checksum(), supply().checksum());
    let mut layers = one.layers().to_vec();
    layers.swap(1, 2);
    assert_ne!(Supply::layered(layers).checksum(), one.checksum());
    let mut layers = one.layers().to_vec();
    layers[0] = layer("shelf/lab", vec![offer("shelf", "", "Yageo", RC, 4, &[])]);
    assert_ne!(Supply::layered(layers).checksum(), one.checksum());
}
