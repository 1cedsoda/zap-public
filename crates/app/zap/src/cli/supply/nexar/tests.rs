//! The answers are made up in the shape of the query; none was recorded.

use super::super::service::tests::{answer, part, scripted};
use super::*;

const TOKEN: &str = r#"{"access_token":"abc","expires_in":86400}"#;

#[test]
fn every_seller_is_a_distributor() {
    let found = r#"{"data":{"supSearchMpn":{"results":[{"part":{"mpn":"LM1","manufacturer":{"name":"Maker"},"sellers":[
        {"company":{"name":"Mouser"},"offers":[{"sku":"600-LM1","inventoryLevel":12,"moq":1,"prices":[
          {"quantity":1,"price":0.5,"currency":"USD"},{"quantity":1,"price":0.45,"currency":"EUR"}]}]},
        {"company":{"name":"Shop"},"offers":[{"sku":"S1","inventoryLevel":0,"moq":null,"prices":[]}]}]}},
        {"part":{"mpn":"LM10","manufacturer":{"name":"Maker"},"sellers":[]}}]}}}"#;
    let transport = scripted([answer(200, &[], TOKEN), answer(200, &[], found)]);
    let mut nexar = Nexar::new(transport, ["id", "secret"].map(Secret::new));
    let offers = nexar.offers(&part("Maker", "LM1")).unwrap();
    let names: Vec<(&str, &str, u64)> = offers
        .iter()
        .map(|o| (o.distributor.as_str(), o.sku.as_str(), o.stock))
        .collect();
    assert_eq!(names, [("Mouser", "600-LM1", 12), ("Shop", "S1", 0)]);
    assert_eq!(
        (offers[0].price_breaks.len(), offers[0].currency.as_str()),
        (1, "USD")
    );
    assert!(nexar.notes()[0].contains("2 matched parts"));
    assert!(
        nexar.service.transport().asked[0]
            .2
            .ends_with("&scope=supply.domain")
    );
}

#[test]
fn a_reached_limit_ends_the_questions() {
    let over = r#"{"errors":[{"message":"You have exceeded your part limit of 100."}]}"#;
    let transport = scripted([answer(200, &[], TOKEN), answer(200, &[], over)]);
    let mut nexar = Nexar::new(transport, ["id", "secret"].map(Secret::new));
    nexar.offers(&part("Maker", "LM1")).unwrap_err();
    nexar.offers(&part("Maker", "LM2")).unwrap_err();
    assert_eq!(nexar.service.transport().asked.len(), 2);
}
