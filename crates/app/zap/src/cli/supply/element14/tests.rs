//! The answer is made up in the shape of element14's description; none was recorded.

use zap_solvers::supply::Lifecycle;

use super::super::service::tests::{answer, part, scripted};
use super::*;
use crate::cli::error::CliErrorKind;

const ANSWER: &str = r#"{"manufacturerPartNumberSearchReturn":{"numberOfResults":2,"products":[
    {"sku":"1234567","displayName":"LDO","brandName":"MAKER","translatedManufacturerPartNumber":"LM1",
     "translatedMinimumOrderQuality":5,"orderMultiples":"5","releaseStatusCode":4,"packageName":"Cut Tape",
     "prices":[{"to":24,"from":5,"cost":0.52},{"to":99,"from":25,"cost":0.31}],"stock":{"level":1200}},
    {"sku":"7654321","brandName":"MAKER","translatedManufacturerPartNumber":"LM10","prices":[],"stock":{"level":0}}]}}"#;

#[test]
fn a_store_gives_its_prices_in_its_currency() {
    let transport = scripted([answer(200, &[], ANSWER)]);
    let mut source = Element14::new(transport, [Secret::new("my key")], store(&|_| None).unwrap());
    let offers = source.offers(&part("Maker", "LM1")).unwrap();
    let [offer] = offers.as_slice() else {
        panic!("{offers:?}")
    };
    assert_eq!((offer.sku.as_str(), offer.stock, offer.moq), ("1234567", 1200, 5));
    assert_eq!(offer.distributor, "Farnell");
    assert_eq!(
        (offer.currency.as_str(), offer.lifecycle),
        ("GBP", Lifecycle::Active)
    );
    assert_eq!(offer.unit_price(25).unwrap().to_string(), "0.31");
    let (url, _, body) = &source.service.transport().asked[0];
    assert!(
        url.contains("term=manuPartNum%3ALM1&storeInfo.id=uk.farnell.com") && body.is_empty(),
        "{url}"
    );
}

#[test]
fn a_store_of_unknown_currency_is_refused() {
    let named = |name: &str| (name == STORE).then(|| "pl.farnell.com".to_owned());
    let error = store(&named).unwrap_err();
    assert!(
        matches!(error.kind(), CliErrorKind::SupplyKey { missing, .. } if missing == CURRENCY),
        "{error:?}"
    );
}
