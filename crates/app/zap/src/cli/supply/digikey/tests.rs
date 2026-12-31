//! The answers are made up in the shape of DigiKey's Swagger file; none was recorded.

use super::super::service::tests::{answer, part, scripted};
use super::*;
use zap_solvers::supply::Lifecycle;

const TOKEN: &str = r#"{"access_token":"abc","expires_in":600,"token_type":"Bearer"}"#;
const ANSWER: &str = r#"{"ProductsCount":1,"SearchLocaleUsed":{"Site":"US","Language":"en","Currency":"USD"},"ExactMatches":[],
    "Products":[{"ManufacturerProductNumber":"LM1","Manufacturer":{"Id":1,"Name":"Maker"},
      "ProductStatus":{"Id":0,"Status":"Active"},"EndOfLife":false,
      "Parameters":[{"ParameterText":"Package / Case","ValueText":"SOT-23-5"}],
      "ProductVariations":[
        {"DigiKeyProductNumber":"1-LM1TR-ND","PackageType":{"Id":1,"Name":"Tape & Reel (TR)"},"MarketPlace":false,
         "QuantityAvailableforPackageType":9000,"MinimumOrderQuantity":3000,
         "StandardPricing":[{"BreakQuantity":3000,"UnitPrice":0.1234,"TotalPrice":370.2}]},
        {"DigiKeyProductNumber":"1-LM1CT-ND","PackageType":{"Id":2,"Name":"Cut Tape (CT)"},"MarketPlace":true,
         "QuantityAvailableforPackageType":9400,"MinimumOrderQuantity":1,
         "StandardPricing":[{"BreakQuantity":1,"UnitPrice":0.42,"TotalPrice":0.42}]}]}]}"#;

#[test]
fn each_packing_is_an_offer_and_the_quota_is_told() {
    let left = [("x-ratelimit-limit", "1000"), ("x-ratelimit-remaining", "998")];
    let transport = scripted([answer(200, &[], TOKEN), answer(200, &left, ANSWER)]);
    let mut digikey = DigiKey::new(transport, ["id", "secret"].map(Secret::new));
    let offers = digikey.offers(&part("Maker", "LM1")).unwrap();
    let found: Vec<(&str, u64, u64)> = offers.iter().map(|o| (o.sku.as_str(), o.moq, o.stock)).collect();
    assert_eq!(found, [("1-LM1TR-ND", 3000, 9000), ("1-LM1CT-ND", 1, 9400)]);
    assert_eq!(
        (offers[0].lifecycle, offers[0].package.as_str()),
        (Lifecycle::Active, "SOT-23-5")
    );
    assert_eq!(offers[0].unit_price(1).unwrap().to_string(), "0.1234");
    assert_eq!(offers[1].attributes["digikey.marketplace"], "yes");

    let (_, headers, body) = &digikey.service.transport().asked[1];
    assert_eq!(
        (
            headers["authorization"].as_str(),
            headers["x-digikey-client-id"].as_str()
        ),
        ("Bearer abc", "id")
    );
    assert!(body.contains(r#""Keywords":"LM1""#), "{body}");
    assert_eq!(digikey.notes()[0], "digikey: 998 of 1000 requests left today");
}
