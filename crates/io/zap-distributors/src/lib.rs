//! What the services of distributors are asked and what their answers mean. Pure: a request out, an answer in. Who sends a
//! request, waits, keeps a quota or records an answer is up to the two users: `zap supply` and the connections of the parts
//! side (`zs-connect`).
//!
//! ```text
//! digikey    token, search by text, prices by number, details    Product Information v4
//! mouser     by numbers, by text                                 Search API v1
//! element14  by number, by order code                            Product Search API
//! nexar      by number, many sellers in one answer               GraphQL
//! ```
//!
//! An answer becomes [`Listing`]s. Fields that a service leaves out or writes as `null` are empty there.

use std::fmt;

use serde_json::Value as Json;
use zap_base::num::Decimal;

pub mod digikey;
pub mod element14;
pub mod mouser;
pub mod nexar;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// One call. Its address, headers and body may hold a key, so it is never shown.
#[derive(Clone)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    pub fn get(url: impl Into<String>) -> Request {
        Request {
            method: Method::Get,
            url: url.into(),
            headers: Vec::new(),
            body: String::new(),
        }
    }

    pub fn post(url: impl Into<String>, content_type: &str, body: impl Into<String>) -> Request {
        Request {
            method: Method::Post,
            url: url.into(),
            headers: vec![("content-type".to_owned(), content_type.to_owned())],
            body: body.into(),
        }
    }

    pub fn json(url: impl Into<String>, body: &Json) -> Request {
        Request::post(url, "application/json", body.to_string())
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Request {
        self.headers.push((name.to_owned(), value.into()));
        self
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Request")
    }
}

/// Why nothing may be asked of this address, if so. Whoever sends a request checks it in front of the network, so that no
/// adapter can forget it.
///
/// JLCPCB's terms allow no commercial use of its website, and its `robots.txt` excludes the interface behind the parts search. `open.jlcpcb.com` is the official interface, `api.jlcpcb.com` its documentation.
pub fn paused(url: &str) -> Option<&'static str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default().to_lowercase();
    let is_under = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    let is_official = host == "open.jlcpcb.com" || host == "api.jlcpcb.com";
    (!is_official && (is_under("jlcpcb.com") || is_under("lcsc.com"))).then_some(SHOP_PAUSED)
}

const SHOP_PAUSED: &str = "the parts search of JLCPCB's website is not asked: its terms allow no commercial use and its \
                           robots.txt excludes it";

/// How far a part is from its end, as the distributor says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    Active,
    NotForNewDesigns,
    /// Last orders are taken or announced.
    EndOfLife,
    Obsolete,
    /// The service says nothing, or something that is no statement about the maker.
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Break {
    pub quantity: u64,
    pub unit_price: Decimal,
}

/// Something a distributor sells under an order code of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// Whose offer it is, where an answer has those of several; empty otherwise.
    pub seller: String,
    pub sku: String,
    pub manufacturer: String,
    pub mpn: String,
    pub stock: u64,
    /// At least 1.
    pub moq: u64,
    pub multiple: Option<u64>,
    /// The most that is sold at once.
    pub most: Option<u64>,
    /// Empty where the service names none.
    pub currency: String,
    /// The store whose price and stock it is.
    pub region: String,
    pub breaks: Vec<Break>,
    /// In the words of the distributor: `Cut Tape (CT)`.
    pub packaging: Vec<String>,
    pub package: String,
    pub lead_days: Option<u32>,
    pub status: Status,
    pub url: String,
    pub description: String,
    pub category: String,
    pub datasheet: String,
    pub parameters: Vec<(String, String)>,
    /// Stock by warehouse.
    pub warehouses: Vec<(String, u64)>,
    /// What only this distributor states, under a name of its own: `digikey.marketplace`.
    pub notes: Vec<(String, String)>,
}

/// What an answer says in place of listings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub message: String,
    /// Whether every other question would be refused too: a wrong key, a used up plan.
    pub is_final: bool,
}

impl Refusal {
    fn of_shape(what: &str) -> Refusal {
        Refusal {
            message: format!("the answer differs from the documented shape: no `{what}`"),
            is_final: false,
        }
    }
}

/// The form that OAuth's client credentials are exchanged with for a token.
pub fn token_request(url: &str, id: &str, secret: &str, scope: Option<&str>) -> Request {
    let mut body = format!(
        "grant_type=client_credentials&client_id={}&client_secret={}",
        encoded(id),
        encoded(secret)
    );
    if let Some(scope) = scope {
        body.push_str("&scope=");
        body.push_str(scope);
    }
    Request::post(url, "application/x-www-form-urlencoded", body)
}

/// The token of an answer and the seconds it lives.
pub fn token(answer: &Json) -> Option<(String, u64)> {
    let token = answer.get("access_token")?.as_str()?;
    let life = answer.get("expires_in").and_then(Json::as_u64).unwrap_or(600);
    Some((token.to_owned(), life))
}

/// `text` in an address or a form; part numbers contain `/`, `#` and `+`.
pub fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The text at `key`, empty without one.
pub fn text(item: &Json, key: &str) -> String {
    let found = item.get(key).and_then(Json::as_str);
    found.unwrap_or("").trim().to_owned()
}

fn text_at(item: &Json, pointer: &str) -> String {
    let found = item.pointer(pointer).and_then(Json::as_str);
    found.unwrap_or("").trim().to_owned()
}

/// A count that a service writes as a number or as text (`1,200`, `4200 In Stock`); `None` without one.
fn counted(item: &Json, key: &str) -> Option<u64> {
    match item.get(key)? {
        Json::Number(n) => n.as_u64(),
        Json::String(s) => {
            let first = s.split_whitespace().next()?;
            first.replace([',', '.'], "").parse().ok()
        }
        _ => None,
    }
}

/// As [`counted`], 0 without one.
pub fn count(item: &Json, key: &str) -> u64 {
    counted(item, key).unwrap_or(0)
}

/// A price as listed: the shortest text of a number, without an exponent, so that no rounding is added.
pub fn price(value: Option<&Json>) -> Option<Decimal> {
    match value? {
        Json::Number(n) => Decimal::parse(&n.as_f64()?.to_string()).ok(),
        Json::String(s) => Decimal::parse(s.trim()).ok(),
        _ => None,
    }
}

pub fn list<'j>(json: &'j Json, pointer: &str) -> &'j [Json] {
    json.pointer(pointer)
        .and_then(Json::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Price breaks from entries with a number and a price under these keys.
fn breaks(entries: &[Json], quantity: &str, unit_price: &str) -> Vec<Break> {
    let of = entries.iter().filter_map(|entry| {
        Some(Break {
            quantity: count(entry, quantity).max(1),
            unit_price: price(entry.get(unit_price))?,
        })
    });
    of.collect()
}
