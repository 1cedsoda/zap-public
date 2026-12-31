use axum::body::to_bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};

use super::{KEEP, Logins};

fn logins(address: &str, hosts: &[&str]) -> Logins {
    let hosts: Vec<String> = hosts.iter().map(|h| (*h).to_owned()).collect();
    Logins::new(address.parse().unwrap(), &hosts)
}

fn token(link: &str) -> &str {
    link.split_once("?t=").unwrap().1
}

fn cookies(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, HeaderValue::from_str(value).unwrap());
    headers
}

/// The bases of the links, without their tokens.
fn bases(address: &str, hosts: &[&str]) -> Vec<String> {
    let links = logins(address, hosts).links().unwrap();
    links
        .iter()
        .map(|l| l.split_once('?').unwrap().0.to_owned())
        .collect()
}

#[test]
fn links_name_every_address_the_editor_is_reached_at() {
    assert_eq!(bases("127.0.0.1:7461", &[]), ["http://127.0.0.1:7461/"]);
    assert_eq!(bases("0.0.0.0:7461", &[]), ["http://127.0.0.1:7461/"]);
    assert_eq!(bases("[::1]:7461", &[]), ["http://[::1]:7461/"]);
    // On loopback another name means a TLS proxy on this machine.
    assert_eq!(
        bases(
            "127.0.0.1:7461",
            &["box.example.ts.net", "box.lan:8443", "localhost"]
        ),
        [
            "http://127.0.0.1:7461/",
            "https://box.example.ts.net/",
            "https://box.lan:8443/"
        ]
    );
    assert_eq!(
        bases("0.0.0.0:7461", &["box.lan", "pc.lan:9000"]),
        [
            "http://127.0.0.1:7461/",
            "http://box.lan:7461/",
            "http://pc.lan:9000/"
        ]
    );
}

#[tokio::test]
async fn a_link_works_once_and_leaves_no_token_in_the_page() {
    let logins = logins("127.0.0.1:7461", &[]);
    let link = logins.links().unwrap().remove(0);
    let query = format!("view=board&t={}&open=a\"<b>", token(&link));
    let response = logins.open(token(&link), &HeaderMap::new(), Some(&query));
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(cookie.starts_with("zap-7461="), "{cookie}");
    assert!(cookie.ends_with("; HttpOnly; SameSite=Strict"), "{cookie}");
    let page = to_bytes(response.into_body(), 10_000).await.unwrap();
    let page = String::from_utf8(page.to_vec()).unwrap();
    assert!(!page.contains(token(&link)), "{page}");
    assert!(
        page.contains("content=\"0;url=./?view=board&amp;open=a&quot;&lt;b&gt;\""),
        "{page}"
    );

    // Spent for everyone but the browser that has the cookie.
    let again = logins.open(token(&link), &HeaderMap::new(), None);
    assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
    assert!(again.headers().get(header::SET_COOKIE).is_none());
    let pair = cookie.split(';').next().unwrap();
    let headers = cookies(&format!("other=1; {pair}"));
    assert!(logins.logged_in(&headers));
    assert_eq!(logins.open(token(&link), &headers, None).status(), StatusCode::OK);
}

#[test]
fn only_this_servers_cookie_logs_in() {
    let logins = logins("127.0.0.1:7461", &[]);
    let link = logins.links().unwrap().remove(0);
    for value in ["zap-7461=", "zap-7461=x", "zap-7461", "x"] {
        assert!(!logins.logged_in(&cookies(value)), "{value}");
    }
    // An unused link is no cookie.
    assert!(!logins.logged_in(&cookies(&format!("zap-7461={}", token(&link)))));
    assert!(!logins.logged_in(&HeaderMap::new()));
}

#[test]
fn behind_https_the_cookie_is_secure() {
    let logins = logins("127.0.0.1:7461", &[]);
    let link = logins.links().unwrap().remove(0);
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    let response = logins.open(token(&link), &headers, None);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(
        cookie.ends_with("; HttpOnly; SameSite=Strict; Secure"),
        "{cookie}"
    );
}

#[test]
fn unused_links_do_not_pile_up() {
    let logins = logins("127.0.0.1:7461", &[]);
    let first = logins.links().unwrap().remove(0);
    for _ in 0..KEEP {
        logins.links().unwrap();
    }
    let response = logins.open(token(&first), &HeaderMap::new(), None);
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn secrets_are_not_in_debug_output() {
    let logins = logins("127.0.0.1:7461", &[]);
    let link = logins.links().unwrap().remove(0);
    assert!(!format!("{logins:?}").contains(token(&link)));
}
