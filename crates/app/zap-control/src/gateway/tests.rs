use super::*;

const ID: &str = "abcdefghijklmnopqrst";

fn id() -> SessionId {
    SessionId::parse(ID).unwrap()
}

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    pairs
        .iter()
        .map(|(n, v)| (HeaderName::from_static(n), HeaderValue::from_str(v).unwrap()))
        .collect()
}

use axum::http::HeaderName;

#[test]
fn a_host_names_the_gateway_or_a_session() {
    let hosted = Address::parse("https://zap.example", Some("zap.example"), false).unwrap();
    assert_eq!(hosted.place("zap.example"), Some(Place::Main));
    assert_eq!(
        hosted.place(&format!("{ID}.zap.example")),
        Some(Place::Session(id()))
    );
    for other in [
        "evil.example",
        "x.zap.example",
        "127.0.0.1",
        "",
        "abcdefghijklmnopqrstzap.example",
    ] {
        assert_eq!(hosted.place(other), None, "{other}");
    }
    let local = Address::parse("http://127.0.0.1:8080", None, true).unwrap();
    for own in ["127.0.0.1:8080", "localhost:8080", "[::1]:8080"] {
        assert_eq!(local.place(own), Some(Place::Main), "{own}");
    }
    assert_eq!(local.place("rebound.example:8080"), None);
}

#[test]
fn pages_of_other_origins_are_refused() {
    let own = "https://a.zap.example";
    let ask = |method: Method, pairs: &[(&'static str, &str)]| from_own_page(&method, &headers(pairs), own);
    assert!(ask(Method::GET, &[]));
    assert!(ask(
        Method::POST,
        &[("origin", own), ("sec-fetch-site", "same-origin")]
    ));
    // A link in a mail.
    let link = [
        ("sec-fetch-site", "cross-site"),
        ("sec-fetch-mode", "navigate"),
        ("sec-fetch-dest", "document"),
    ];
    assert!(ask(Method::GET, &link));
    assert!(!ask(Method::POST, &link));
    // The page of another session, which is the same site: its cookies would come along.
    assert!(!ask(Method::GET, &[("origin", "https://b.zap.example")]));
    assert!(!ask(
        Method::GET,
        &[("sec-fetch-site", "same-site"), ("sec-fetch-mode", "no-cors")]
    ));
    let frame = [
        ("sec-fetch-site", "same-site"),
        ("sec-fetch-mode", "navigate"),
        ("sec-fetch-dest", "iframe"),
    ];
    assert!(!ask(Method::GET, &frame));
    assert!(!ask(Method::POST, &[("origin", "null")]));
    assert!(!ask(
        Method::GET,
        &[("sec-fetch-site", "same-origin"), ("service-worker", "script")]
    ));
}

#[test]
fn tokens_in_the_address_do_not_reach_the_editor() {
    assert_eq!(target("/", Some("token=x&view=board&t=y")), "/?view=board");
    assert_eq!(target("/session", Some("token=x")), "/session");
    assert_eq!(
        at_path(&format!("/s/{ID}/api/project")),
        Some((id(), Some("/api/project".to_owned())))
    );
    assert_eq!(at_path(&format!("/s/{ID}")), Some((id(), None)));
    assert_eq!(at_path("/s/../x"), None);
}

fn holder(name: &str) -> Holder {
    Holder {
        name: name.to_owned(),
        token: Hash::of(name),
    }
}

/// The cookie as a browser sends it back.
fn sent(cookie: &str) -> HeaderMap {
    headers(&[("cookie", cookie.split(';').next().unwrap())])
}

#[test]
fn a_ticket_works_once_for_its_session_in_its_browser() {
    let logins = Logins::default();
    let other = SessionId::parse("bbbbbbbbbbbbbbbbbbbb").unwrap();
    let (asking, browser) = people::asking_cookie(&HeaderMap::new(), true).unwrap();
    let mine = sent(&asking);
    // Asked again, a browser stays the same: it may have two windows on their way.
    assert_eq!(people::asking_cookie(&mine, true).unwrap().1, browser);
    let ticket = logins.ticket(&holder("ada"), browser, &id()).unwrap();
    assert_eq!(logins.redeem(&ticket, &mine, &other, true).unwrap(), None);
    // The browser of somebody who was sent the link.
    let (stranger, _) = people::asking_cookie(&HeaderMap::new(), true).unwrap();
    for headers in [HeaderMap::new(), sent(&stranger)] {
        assert_eq!(logins.redeem(&ticket, &headers, &id(), true).unwrap(), None);
    }
    let cookie = logins.redeem(&ticket, &mine, &id(), true).unwrap().unwrap();
    assert!(
        cookie.starts_with("__Host-") && cookie.contains("; Secure") && cookie.contains("HttpOnly"),
        "{cookie}"
    );
    assert_eq!(logins.redeem(&ticket, &mine, &id(), true).unwrap(), None);
    let sent = sent(&cookie);
    assert_eq!(logins.of(&sent, Some(&id()), true), Some(holder("ada")));
    // Neither another session nor the main host takes it.
    assert_eq!(logins.of(&sent, Some(&other), true), None);
    assert_eq!(logins.of(&sent, None, true), None);
    logins.close("ada", true);
    assert_eq!(logins.of(&sent, Some(&id()), true), None);
}

#[test]
fn nobody_pushes_out_the_logins_of_others() {
    let logins = Logins::default();
    let ada = sent(&logins.open(&holder("ada"), true).unwrap());
    let first = sent(&logins.open(&holder("eve"), true).unwrap());
    for _ in 0..200 {
        logins.open(&holder("eve"), true).unwrap();
    }
    assert_eq!(logins.of(&ada, None, true), Some(holder("ada")));
    assert_eq!(logins.of(&first, None, true), None);
}
