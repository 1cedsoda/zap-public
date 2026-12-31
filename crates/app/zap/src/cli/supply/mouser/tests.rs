//! The answers are made up in the shape of Mouser's Swagger file; none was recorded.

use super::super::service::tests::{answer, part, scripted};
use super::*;
use serde_json::Value as Json;
use zap_solvers::supply::Lifecycle;

const ANSWER: &str = r#"{"Errors":[],"SearchResults":{"NumberOfResult":3,"Parts":[
    {"MouserPartNumber":"600-LM1","ManufacturerPartNumber":"LM1","Manufacturer":"Maker","AvailabilityInStock":"1,200",
     "Min":"1","Mult":"1","LifecycleStatus":"Not Recommended for New Designs","IsDiscontinued":"false",
     "PriceBreaks":[{"Quantity":1,"Price":"0,52 €","Currency":"EUR"},{"Quantity":100,"Price":"0,31 €","Currency":"EUR"}]},
    {"MouserPartNumber":"N/A","ManufacturerPartNumber":"LM1","Manufacturer":"Maker","PriceBreaks":[]},
    {"MouserPartNumber":"600-LM2","ManufacturerPartNumber":"LM2","Manufacturer":"Maker","AvailabilityInStock":null,
     "Min":"3000","LifecycleStatus":null,
     "PriceBreaks":[{"Quantity":3000,"Price":"$0.10","RawPrice":0.105,"Currency":"USD"}]}]}}"#;

fn source(answers: &[&str]) -> Mouser<super::super::service::tests::Scripted> {
    let answers = answers.iter().map(|a| answer(200, &[], a));
    Mouser::new(scripted(answers), [Secret::new("my key")])
}

#[test]
fn one_request_asks_for_several_numbers() {
    let mut mouser = source(&[ANSWER]);
    let parts = [part("Maker", "LM1"), part("Maker", "LM2")];
    mouser.expect(&parts.iter().collect::<Vec<_>>());
    let first = mouser.offers(&parts[0]).unwrap();
    let [offer] = first.as_slice() else {
        panic!("{first:?}")
    };
    assert_eq!(
        (offer.sku.as_str(), offer.stock, offer.lifecycle),
        ("600-LM1", 1200, Lifecycle::Nrnd)
    );
    assert_eq!(
        (
            offer.unit_price(100).unwrap().to_string().as_str(),
            offer.currency.as_str()
        ),
        ("0.31", "EUR")
    );
    let second = &mouser.offers(&parts[1]).unwrap()[0];
    assert_eq!((second.stock, second.moq), (0, 3000));
    assert_eq!(second.unit_price(1).unwrap().to_string(), "0.105");

    let [(url, _, body)] = mouser.service.transport().asked.as_slice() else {
        panic!("one request")
    };
    assert_eq!(
        url,
        "https://api.mouser.com/api/v1/search/partnumber?apiKey=my%20key"
    );
    let body: Json = serde_json::from_str(body).unwrap();
    assert_eq!(body["SearchByPartRequest"]["mouserPartNumber"], "LM1|LM2");
}

#[test]
fn a_family_is_searched_by_its_text() {
    let mut mouser = source(&[ANSWER]);
    assert_eq!(mouser.offers(&part("Maker", "LM?")).unwrap().len(), 2);
    let (url, _, body) = &mouser.service.transport().asked[0];
    assert!(
        url.contains("/keyword?") && body.contains(r#""keyword":"LM""#),
        "{url} {body}"
    );
}

#[test]
fn an_invalid_key_is_asked_with_once() {
    let refused = r#"{"Errors":[{"Code":"Invalid","Message":"Invalid unique identifier.","PropertyName":"API Key"}],
        "SearchResults":null}"#;
    let mut mouser = source(&[refused]);
    mouser.offers(&part("Maker", "LM1")).unwrap_err();
    let error = mouser.offers(&part("Maker", "LM2")).unwrap_err().told();
    assert!(error.contains("Invalid unique identifier"), "{error}");
}
