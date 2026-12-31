//! The answers here are made up in the documented shapes; none was recorded from a service.

use super::*;
use crate::cli::error::CliErrorKind;

/// Gives its answers in turn and keeps what it was asked.
#[derive(Default)]
pub struct Scripted {
    pub answers: Vec<Result<Answer, String>>,
    pub asked: Vec<(String, BTreeMap<String, String>, String)>,
    pub paused: Vec<u64>,
}

impl Transport for Scripted {
    fn send(&mut self, request: &Request) -> Result<Answer, String> {
        let headers = request.headers.iter().map(|(n, v)| (n.clone(), v.clone()));
        self.asked
            .push((request.url.clone(), headers.collect(), request.body.clone()));
        assert!(!self.answers.is_empty(), "one request too many: {}", request.body);
        self.answers.remove(0)
    }

    fn pause(&mut self, time: Duration) {
        self.paused.push(time.as_secs());
    }
}

pub fn answer(status: u16, headers: &[(&str, &str)], body: &str) -> Result<Answer, String> {
    let headers = headers.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned()));
    Ok(Answer {
        status,
        headers: headers.collect(),
        body: body.to_owned(),
    })
}

pub fn scripted(answers: impl IntoIterator<Item = Result<Answer, String>>) -> Scripted {
    Scripted {
        answers: answers.into_iter().collect(),
        ..Scripted::default()
    }
}

pub fn part(manufacturer: &str, mpn: &str) -> PartId {
    PartId {
        manufacturer: manufacturer.to_owned(),
        mpn: mpn.to_owned(),
        datasheet: String::new(),
        source: Source::Unverified,
    }
}

use zap_solvers::parts::{PartId, Source};

fn service(answers: impl IntoIterator<Item = Result<Answer, String>>) -> Service<Scripted> {
    let secret = Secret::new("top/secret");
    Service::new("shop", scripted(answers), Duration::ZERO, &[&secret])
}

fn question() -> Request {
    Request::json("https://shop.example/?key=top%2Fsecret", &serde_json::json!({}))
}

#[test]
fn a_refused_key_ends_the_questions_and_is_never_shown() {
    let said = r#"{"message":"top/secret is no key, nor is top%2Fsecret"}"#;
    let mut shop = service([answer(401, &[], said)]);
    let first = shop.ask(&question()).unwrap_err().told();
    assert!(first.contains("*** is no key, nor is ***"), "{first}");
    assert_eq!(shop.ask(&question()).unwrap_err().told(), first);
    assert_eq!(shop.transport().asked.len(), 1);
    assert!(!format!("{:?} {shop:?}", question()).contains("secret"));
}

#[test]
fn a_short_wait_is_waited_for_and_a_used_up_day_is_not() {
    let mut shop = service([answer(429, &[("retry-after", "20")], ""), answer(200, &[], "yes")]);
    assert_eq!(shop.ask(&question()).unwrap(), "yes");
    assert_eq!(shop.transport().paused, [20]);

    let spent = r#"{"ErrorMessage":"Daily Ratelimit exceeded"}"#;
    let mut shop = service([answer(429, &[("retry-after", "7200")], spent)]);
    let error = shop.ask(&question()).unwrap_err().told();
    assert!(
        error.contains("again in 120 min") && error.contains("Daily Ratelimit"),
        "{error}"
    );
    shop.ask(&question()).unwrap_err();
    assert_eq!(
        (shop.transport().asked.len(), shop.transport().paused.len()),
        (1, 0)
    );
}

#[test]
fn the_last_request_of_the_day_is_the_last() {
    let left = |n: &str| {
        answer(
            200,
            &[("x-ratelimit-limit", "1000"), ("x-ratelimit-remaining", n)],
            "{}",
        )
    };
    let mut shop = service([left("1"), left("0")]);
    shop.ask(&question()).unwrap();
    assert_eq!(
        shop.quota().as_deref(),
        Some("shop: 1 of 1000 requests left today")
    );
    shop.ask(&question()).unwrap();
    shop.ask(&question()).unwrap_err();
    assert_eq!(shop.transport().asked.len(), 2);
}

#[test]
fn a_failure_is_tried_once_more() {
    let mut shop = service([Err("no line".to_owned()), answer(200, &[], "yes")]);
    assert_eq!(shop.ask(&question()).unwrap(), "yes");
    let mut shop = service([
        answer(503, &[], ""),
        answer(503, &[], ""),
        answer(200, &[], "yes"),
    ]);
    shop.ask(&question()).unwrap_err();
    assert_eq!(shop.ask(&question()).unwrap(), "yes");
}

#[test]
fn a_token_is_asked_for_once() {
    let client = [Secret::new("id"), Secret::new("a&b")];
    let mut token = Token::new("https://shop.example/token", Some("supply"), client);
    let mut shop = service([answer(200, &[], r#"{"access_token":"abc","expires_in":600}"#)]);
    assert_eq!(token.bearer(&mut shop).unwrap(), "Bearer abc");
    assert_eq!(token.bearer(&mut shop).unwrap(), "Bearer abc");
    let body = "grant_type=client_credentials&client_id=id&client_secret=a%26b&scope=supply";
    assert_eq!(shop.transport().asked[0].2, body);
    assert!(!format!("{token:?}").contains("abc"));
}

#[test]
fn missing_keys_are_named() {
    let lookup = |name: &str| (name == "SHOP_ID").then(|| "7".to_owned());
    let error = keys("shop", ["SHOP_ID", "SHOP_KEY"], &lookup).unwrap_err();
    assert!(
        matches!(error.kind(), CliErrorKind::SupplyKey { missing, .. } if missing == "SHOP_KEY"),
        "{error:?}"
    );
    assert_eq!(keys("shop", ["SHOP_ID"], &lookup).unwrap()[0].reveal(), "7");
}

#[test]
fn family_numbers_search_their_longest_stretch() {
    assert_eq!(keyword("GRM155R71C104K?*"), "GRM155R71C104K");
    assert_eq!(keyword("RP2040"), "RP2040");
    assert_eq!(keyword("GRM21?R61A106K*"), "R61A106K");
}
