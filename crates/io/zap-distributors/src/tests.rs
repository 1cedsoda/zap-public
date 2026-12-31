use serde_json::{Value as Json, json};

use crate::element14::{self, Store};
use crate::{Request, count, mouser, paused, price};

#[test]
fn small_prices_keep_their_digits() {
    let of = |text: &str| price(Some(&serde_json::from_str(text).unwrap())).map(|p| p.to_string());
    assert_eq!(of("0.0011").as_deref(), Some("0.0011"));
    assert_eq!(of("0.00001").as_deref(), Some("0.00001"));
    assert_eq!(of("\"12.5\"").as_deref(), Some("12.5"));
    assert_eq!(of("null"), None);
}

#[test]
fn counts_come_as_numbers_and_as_text() {
    let item = json!({ "a": 7, "b": "1,200", "c": "4200 In Stock", "d": null, "e": "On Order" });
    let of = |key: &str| count(&item, key);
    assert_eq!(["a", "b", "c", "d", "e", "f"].map(of), [7, 1200, 4200, 0, 0, 0]);
}

#[test]
fn a_request_does_not_show_its_key() {
    let request = Request::get("https://shop.example/?key=secret").header("authorization", "secret");
    assert!(!format!("{request:?}").contains("secret"));
}

#[test]
fn the_shop_of_jlcpcb_is_not_asked_and_its_official_interface_is() {
    for url in [
        "https://jlcpcb.com/api/overseas-pcb-order/v1/shoppingCart/smtGood/selectSmtComponentList",
        "HTTPS://WWW.JLCPCB.COM:443/parts",
        "https://user@lcsc.com?x=1",
    ] {
        assert!(paused(url).is_some(), "{url}");
    }
    for url in [
        "https://open.jlcpcb.com/overseas/openapi/component/getComponentDetailByCode",
        "https://www.ti.com/lit/ds/symlink/ne555.pdf?from=lcsc.com",
        "https://notlcsc.com/a.pdf",
    ] {
        assert!(paused(url).is_none(), "{url}");
    }
}

#[test]
fn an_answer_of_another_shape_is_no_empty_answer() {
    let store = Store::of(None, None).unwrap();
    assert!(mouser::found(&json!({ "message": "moved" })).is_err());
    assert!(element14::found(&Json::Null, &store).is_err());
    let none = json!({ "manufacturerPartNumberSearchReturn": { "numberOfResults": 0 } });
    assert_eq!(element14::found(&none, &store), Ok(Vec::new()));
}

#[test]
fn a_store_of_unknown_currency_is_none() {
    let of = |name: &str, currency: Option<&str>| Store::of(Some(name.into()), currency.map(str::to_owned));
    assert!(of("pl.farnell.com", None).is_none());
    assert_eq!(of("pl.farnell.com", Some("PLN")).unwrap().currency, "PLN");
    assert_eq!(of("de.farnell.com", None).unwrap().currency, "EUR");
}
