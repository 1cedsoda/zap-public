//! The distributor connections on hand-written answers in the documented shape.

use crate::contract::check;
use crate::http::{Recorded, encode};
use crate::providers::distributor::configured;
use crate::providers::{digikey, element14, mouser, terms};
use crate::{Lifecycle, ListScope, Packaging, Provider, Tax};
use std::time::Duration;
use zs_model::Value;

const TOKEN: &str = "https://api.digikey.com/v1/oauth2/token";
const TOKEN_BODY: &str = "grant_type=client_credentials&client_id=id&client_secret=s%26cret";

fn settings(name: &str) -> Option<String> {
    let v = match name {
        "DIGIKEY_CLIENT_ID" => "id",
        "DIGIKEY_CLIENT_SECRET" => "s&cret",
        "MOUSER_API_KEY" => "mouser-key",
        "ELEMENT14_API_KEY" => "e14-key",
        _ => return None,
    };
    Some(v.to_owned())
}

fn scope() -> ListScope {
    ListScope {
        keywords: vec!["ZX100-3.3".into()],
        ..Default::default()
    }
}

fn digikey_recorded() -> digikey::DigiKey<Recorded> {
    let mut t = Recorded::default();
    let base = "https://api.digikey.com/products/v4/search";
    let pricing = include_str!("../tests/fixtures/distributors/digikey-pricing.json");
    let details = include_str!("../tests/fixtures/distributors/digikey-details.json");
    let token = include_str!("../tests/fixtures/distributors/digikey-token.json");
    t.answers
        .insert(Recorded::post_key(TOKEN, TOKEN_BODY), token.into());
    for n in ["ZX100-3.3", "1-ZX100-3.3TR-ND"] {
        t.answers
            .insert(format!("{base}/{n}/pricing?limit=10"), pricing.into());
        t.answers
            .insert(format!("{base}/{n}/productdetails"), details.into());
    }
    digikey::DigiKey::new(digikey::Config::read(&settings).unwrap(), t)
}

fn mouser_recorded(body: &str) -> mouser::Mouser<Recorded> {
    let mut t = Recorded::default();
    let url = "https://api.mouser.com/api/v1/search";
    let keyword = serde_json::json!({ "SearchByKeywordRequest": { "keyword": "ZX100-3.3", "records": 50 } });
    let number = serde_json::json!({ "SearchByPartRequest": {
        "mouserPartNumber": "999-ZX100-3.3", "partSearchOptions": "Exact" } });
    for (method, request) in [("keyword", keyword), ("partnumber", number)] {
        t.answers.insert(
            Recorded::post_key(&format!("{url}/{method}?apiKey=mouser-key"), &request.to_string()),
            body.into(),
        );
    }
    mouser::Mouser::new(mouser::Config::read(&settings).unwrap(), t)
}

const MOUSER: &str = include_str!("../tests/fixtures/distributors/mouser.json");

fn element14_recorded() -> element14::Element14<Recorded> {
    let mut t = Recorded::default();
    for term in ["manuPartNum:ZX100-3.3", "id:1234567"] {
        t.answers.insert(
            format!(
                "https://api.element14.com/catalog/products?versionNumber=1.5&term={}\
                 &storeInfo.id=uk.farnell.com&resultsSettings.offset=0\
                 &resultsSettings.numberOfResults=25&resultsSettings.responseGroup=large\
                 &callInfo.responseDataFormat=JSON&callInfo.apiKey=e14-key",
                encode(term)
            ),
            include_str!("../tests/fixtures/distributors/element14.json").into(),
        );
    }
    element14::Element14::new(element14::Config::read(&settings).unwrap(), t)
}

#[test]
fn every_distributor_passes_the_contract() {
    let none = Vec::<String>::new();
    assert_eq!(check(&mut digikey_recorded(), &scope()), none);
    assert_eq!(check(&mut mouser_recorded(MOUSER), &scope()), none);
    assert_eq!(check(&mut element14_recorded(), &scope()), none);
}

#[test]
fn without_credentials_a_distributor_is_absent() {
    let ids = |s: &dyn Fn(&str) -> Option<String>| -> Vec<String> {
        configured(s, Duration::from_secs(1))
            .iter()
            .map(|p| p.descriptor().id)
            .collect()
    };
    assert_eq!(ids(&|_| None), Vec::<String>::new());
    assert_eq!(ids(&settings), ["digikey", "mouser", "element14"]);
    // Half a DigiKey credential is none; an element14 store of unknown currency would misprice.
    assert_eq!(
        ids(&|n| match n {
            "DIGIKEY_CLIENT_ID" | "ELEMENT14_API_KEY" => Some("x".into()),
            "ELEMENT14_STORE" => Some("pl.farnell.com".into()),
            _ => None,
        }),
        Vec::<String>::new()
    );
}

#[test]
fn digikey_offers_state_packaging_and_the_currency_it_answered_in() {
    let mut p = digikey_recorded();
    let o = p.offers_for("zx100-3.3").err();
    assert!(o.is_some(), "only the recorded spelling is answered");
    let o = p.offers_for("ZX100-3.3").unwrap();
    assert_eq!(o.len(), 2);
    assert_eq!(o[0].packaging, [Packaging::Reel]);
    assert_eq!((o[0].moq, o[0].stock), (3000, 9000));
    assert_eq!(o[0].max_quantity, None);
    assert_eq!(o[1].packaging, [Packaging::CutTape]);
    // Asked for USD, answered in EUR.
    assert_eq!(o[1].currency, "EUR");
    assert_eq!(o[1].lead_time_days, Some(84));
    assert_eq!(o[1].order_multiple, None);
    let tokens = p.transport.calls.iter().filter(|c| c.contains("oauth2"));
    assert_eq!(tokens.count(), 1, "the token is reused");
    let sent = p.transport.headers.last().unwrap();
    assert!(sent.contains(&("authorization".into(), "Bearer test-token".into())));
}

#[test]
fn digikey_view_maps_listed_parameters_and_keeps_the_rest_as_its_own() {
    let r = digikey_recorded().view("1-ZX100-3.3TR-ND").unwrap().unwrap();
    let value = |p: &str| r.facts.iter().find(|f| f.property == p).map(|f| &f.value);
    assert_eq!(
        value("output_current.recommended"),
        Some(&Value::qty(0.6, zs_model::Unit::Ampere))
    );
    assert_eq!(
        value("attr.digikey.protection_features"),
        Some(&Value::text("Over Current"))
    );
    assert_eq!(value("tolerance.nominal"), None);
}

#[test]
fn mouser_reads_numbers_written_as_text() {
    let o = mouser_recorded(MOUSER).offers_for("ZX100-3.3").unwrap();
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].stock, 4200);
    assert_eq!(o[0].order_multiple, Some(1));
    assert_eq!(o[0].lead_time_days, Some(84));
    assert_eq!(o[0].lifecycle, Lifecycle::Unknown);
    assert_eq!(o[0].packaging, [Packaging::Reel, Packaging::CutTape]);
    let prices: Vec<f64> = o[0].price_breaks.iter().map(|b| b.unit_price).collect();
    assert_eq!(prices, [0.48, 0.15]);
}

#[test]
fn an_error_in_a_good_answer_is_an_error_and_shows_no_key() {
    let refused = r#"{ "Errors": [ { "Id": 0, "Code": "Invalid", "Message": "bad key mouser-key" } ],
                       "SearchResults": null }"#;
    let e = mouser_recorded(refused).offers_for("ZX100-3.3").unwrap_err();
    assert!(e.to_string().contains("Invalid"));
    assert!(!e.to_string().contains("mouser-key"));
    // The transport's own message names the URL, and with it the key.
    let e = mouser_recorded(MOUSER).offers_for("OTHER").unwrap_err();
    assert!(!e.to_string().contains("mouser-key"), "{e}");
}

#[test]
fn element14_reads_multiples_regions_and_net_prices() {
    let o = element14_recorded().offers_for("ZX100-3.3").unwrap();
    assert_eq!((o[0].moq, o[0].order_multiple), (5, Some(5)));
    assert_eq!((o[0].currency.as_str(), o[0].tax), ("GBP", Tax::Excluded));
    assert_eq!(o[0].warehouses.len(), 2);
    assert_eq!(o[0].lifecycle, Lifecycle::Active);
    // The documentation gives the lead time no unit.
    assert_eq!(o[0].lead_time_days, None);
}

#[test]
fn distributor_terms_forbid_storing() {
    for id in [digikey::ID, mouser::ID, element14::ID] {
        assert!(!terms(id).licence.may_store(), "{id}");
    }
    assert!(terms("jlcpcb").licence.may_store());
}
