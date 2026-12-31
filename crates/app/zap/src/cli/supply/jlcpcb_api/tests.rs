//! The signature is checked against the example of JLCPCB's documentation. The answers are made up in the shape that open
//! clients of the API describe; none was recorded.

use zap_solvers::supply::{Lifecycle, SupplySource};

use super::super::service::tests::{Scripted, answer, part, scripted};
use super::*;

fn keys() -> [Secret; 3] {
    ["app", "access", "secret"].map(Secret::new)
}

fn earlier(sku: &str, mpn: &str, library: &str) -> Offer {
    Offer {
        distributor: DISTRIBUTOR.to_owned(),
        layer: String::new(),
        sku: sku.to_owned(),
        manufacturer: "Maker".to_owned(),
        mpn: mpn.to_owned(),
        stock: 1,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: Vec::new(),
        lifecycle: Lifecycle::Unknown,
        package: "0402".to_owned(),
        attributes: [("jlcpcb.library".to_owned(), library.to_owned())].into(),
    }
}

const TWO: &str = r#"{"code":200,"message":"ok","data":[
    {"componentCode":"C11","componentModel":"R-1K","libraryType":"Extended","stockCount":5000,"minPurchaseNum":20,
     "priceRanges":[{"startQuantity":1,"endQuantity":99,"unitPrice":0.0012},{"startQuantity":100,"unitPrice":0.0009}]},
    {"componentCode":"C22","componentModel":"R-2K","libraryType":"basic","stockCount":0,"priceRanges":[]}]}"#;

fn source(answers: impl IntoIterator<Item = &'static str>) -> JlcpcbApi<Scripted> {
    let transport = scripted(answers.into_iter().map(|a| answer(200, &[], a)));
    let known = [
        earlier("C11", "R-1K", "preferred"),
        earlier("C22", "R-2K", "extended"),
        earlier("C33", "R-3K", "basic"),
    ];
    JlcpcbApi::new(transport, keys(), known)
}

/// <https://api.jlcpcb.com/docs/api-request-signature>, with its published example key.
#[test]
fn the_signature_is_that_of_the_documentation() {
    let body = r#"{"goodsId":100,"quantity":52,"createdTime":"2024-03-21 10:03:20"}"#;
    let nonce = "IZHEJYNIHYZIE8S0LLC0VWTPJVRRTO50";
    let signed = signature(
        "z0BWlikshimuyiwBsH1i2qwnzMb3j3kA",
        "POST",
        "/order/v1/createOrder",
        1_625_208_260,
        nonce,
        body,
    );
    assert_eq!(signed, "sygwKhKBkLwHVv0c7D+a/A7JTEJjGH/kLugFKh16918=");
}

#[test]
fn one_request_refreshes_all_known_parts() {
    let mut api = source([TWO]);
    let parts = [
        part("Maker", "R-1K"),
        part("Maker", "R-2K"),
        part("Maker", "R-3K"),
    ];
    api.expect(&parts.iter().collect::<Vec<_>>());
    let first = api.offers(&parts[0]).unwrap();
    let [offer] = first.as_slice() else {
        panic!("{first:?}")
    };
    assert_eq!((offer.sku.as_str(), offer.stock, offer.moq), ("C11", 5000, 20));
    assert_eq!(
        (offer.manufacturer.as_str(), offer.package.as_str()),
        ("Maker", "0402")
    );
    assert_eq!(offer.unit_price(100).unwrap().to_string(), "0.0009");
    // The answer calls a preferred part extended.
    assert_eq!(offer.attributes["jlcpcb.library"], "preferred");
    let second = api.offers(&parts[1]).unwrap();
    assert_eq!(
        (second[0].stock, second[0].attributes["jlcpcb.library"].as_str()),
        (0, "basic")
    );
    assert_eq!(api.offers(&parts[2]).unwrap(), [], "no longer sold");

    let [(url, headers, body)] = api.service.transport().asked.as_slice() else {
        panic!("one request")
    };
    assert_eq!(
        url,
        "https://open.jlcpcb.com/overseas/openapi/component/getComponentDetailByCode"
    );
    assert_eq!(body, r#"{"componentCodes":["C11","C22","C33"]}"#);
    let authorization = &headers["authorization"];
    assert!(
        authorization.starts_with("JOP appid=\"app\",accesskey=\"access\",nonce=\""),
        "{authorization}"
    );
    assert!(!authorization.contains("secret"));
}

#[test]
fn a_part_without_a_number_is_said_and_not_asked_for() {
    let mut api = source([]);
    assert_eq!(api.offers(&part("Maker", "R-9K")).unwrap(), []);
    let notes = api.notes();
    assert!(
        notes[0].contains("1 parts") && notes[0].contains("--source jlcpcb"),
        "{notes:?}"
    );
}

#[test]
fn a_business_error_is_an_error() {
    let mut api = source([r#"{"code":500,"message":"no permission"}"#]);
    let error = api.offers(&part("Maker", "R-1K")).unwrap_err().told();
    assert!(error.contains("no permission"), "{error}");
}

#[test]
fn a_nonce_has_32_letters_and_digits() {
    let nonce = nonce().unwrap();
    assert!(nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_alphanumeric()));
}
