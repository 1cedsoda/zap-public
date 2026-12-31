use axum::http::{HeaderMap, HeaderValue, header};

use super::{Access, given, split_authority};

fn bearer(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    headers
}

fn owner(access: &Access, headers: &HeaderMap, query: Option<&str>) -> bool {
    access.is_owner(&given(headers, query))
}
#[test]
fn local_accepts_loopback_names_only() {
    let access = Access::local();
    for host in [
        "localhost",
        "localhost:7461",
        "127.0.0.1:1",
        "[::1]:7461",
        "LOCALHOST",
    ] {
        assert!(access.host_allowed(Some(host)), "{host}");
    }
    for host in [
        "evil.example",
        "evil.example:7461",
        "127.0.0.2",
        "localhost.evil.example",
        "",
    ] {
        assert!(!access.host_allowed(Some(host)), "{host}");
    }
    assert!(access.host_allowed(None));
}

#[test]
fn configured_hosts_with_and_without_port() {
    let access = Access {
        allowed_hosts: vec!["box.lan".to_owned(), "pc.lan:9000".to_owned()],
        token: None,
    };
    assert!(access.host_allowed(Some("box.lan:7461")));
    assert!(access.host_allowed(Some("pc.lan:9000")));
    assert!(!access.host_allowed(Some("pc.lan:9001")));
    assert!(!access.host_allowed(Some("pc.lan")));
    assert!(!access.host_allowed(Some("other.lan")));
    assert_eq!(
        access.mcp_hosts(),
        vec!["localhost", "127.0.0.1", "::1", "box.lan", "pc.lan:9000"]
    );
}

#[test]
fn a_token_opens_every_host_unless_hosts_are_named() {
    let token = Access {
        allowed_hosts: Vec::new(),
        token: Some("s3cret".to_owned()),
    };
    assert!(token.host_allowed(Some("anything.example:1")));
    assert!(token.mcp_hosts().is_empty());
    let both = Access {
        allowed_hosts: vec!["box.lan".to_owned()],
        token: Some("s3cret".to_owned()),
    };
    assert!(!both.host_allowed(Some("anything.example")));
    assert!(both.host_allowed(Some("box.lan")));
}

#[test]
fn token_by_header_or_query() {
    let access = Access {
        allowed_hosts: Vec::new(),
        token: Some("s3cret".to_owned()),
    };
    assert!(owner(&access, &bearer("s3cret"), None));
    assert!(!owner(&access, &bearer("s3cre"), None));
    assert!(!owner(&access, &bearer("s3cretx"), None));
    assert!(!owner(&access, &HeaderMap::new(), None));
    assert!(owner(&access, &HeaderMap::new(), Some("a=1&token=s3cret")));
    assert!(!owner(&access, &HeaderMap::new(), Some("token=wrong")));
    assert!(!owner(&access, &HeaderMap::new(), Some("tokenx=s3cret&token")));
    let mut basic = HeaderMap::new();
    basic.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic czNjcmV0"));
    assert!(!owner(&access, &basic, None));
}

#[test]
fn authorities_split() {
    assert_eq!(
        split_authority("Host.Example:80"),
        ("host.example".to_owned(), Some(80))
    );
    assert_eq!(split_authority("[::1]:7461"), ("::1".to_owned(), Some(7461)));
    assert_eq!(split_authority("::1"), ("::1".to_owned(), None));
    assert_eq!(split_authority("[::1"), ("::1".to_owned(), None));
    assert_eq!(split_authority("a:notaport"), ("a".to_owned(), None));
}

#[test]
fn the_token_is_not_in_debug_output() {
    let access = Access {
        allowed_hosts: Vec::new(),
        token: Some("s3cret".to_owned()),
    };
    assert!(!format!("{access:?}").contains("s3cret"));
}

#[test]
fn an_origin_must_be_the_page_of_this_server() {
    let allowed = |origin: &str, host: &str, more: &[(&'static str, &'static str)]| {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, HeaderValue::from_str(origin).unwrap());
        for (name, value) in more {
            headers.insert(*name, HeaderValue::from_static(value));
        }
        Access::local().origin_allowed(&headers, Some(host))
    };
    assert!(Access::local().origin_allowed(&HeaderMap::new(), Some("127.0.0.1:7461")));
    assert!(allowed("http://127.0.0.1:7461", "127.0.0.1:7461", &[]));
    assert!(allowed("http://box.lan", "box.lan", &[]));
    for origin in [
        "http://127.0.0.1:7462",
        "http://127.0.0.1",
        "http://localhost:7461",
        "http://evil.example",
        "null",
        "file://",
        "chrome-extension://127.0.0.1:7461",
    ] {
        assert!(!allowed(origin, "127.0.0.1:7461", &[]), "{origin}");
    }
    // Behind a TLS proxy that keeps `Host`, and behind one that rewrites it.
    let https = ("x-forwarded-proto", "https");
    assert!(allowed("https://box.ts.net", "box.ts.net", &[https]));
    assert!(!allowed("http://box.ts.net", "box.ts.net", &[https]));
    let host = ("x-forwarded-host", "box.ts.net");
    assert!(allowed("https://box.ts.net", "127.0.0.1:7461", &[https, host]));
    assert!(!allowed("https://evil.example", "127.0.0.1:7461", &[https, host]));
    assert!(!allowed("https://box.ts.net", "127.0.0.1:7461", &[https]));
}
