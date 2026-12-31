//! JLCPCB's official Components API, with an application and a key of the user's own. It answers for the numbers of its
//! parts (`C2040`) and searches for nothing, so it is asked for the parts whose number an earlier snapshot of the project
//! has; the first one comes from another source or from `zap supply import`.
//!
//! The signature is that of the public documentation (<https://api.jlcpcb.com/docs/api-request-signature>). The path and the
//! fields of the answer are not in it: they are those of open clients of the API, and nobody has tried
//! this adapter with a key. The answer names no manufacturer and no preferred parts; the earlier offer does.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value as Json, json};
use sha2::Sha256;
use zap_distributors::{Request, count, list, price, text};
use zap_solvers::parts::PartId;
use zap_solvers::supply::{Offer, PriceBreak, SupplyError, SupplySource, mpn_matches};

use super::service::{Secret, Service, Transport, Waiting};

#[cfg(test)]
mod tests;

const DISTRIBUTOR: &str = "JLCPCB";
pub const NAME: &str = "jlcpcb-api";
pub const KEYS: [&str; 3] = ["JLCPCB_APP_ID", "JLCPCB_ACCESS_KEY", "JLCPCB_SECRET_KEY"];
const HOST: &str = "https://open.jlcpcb.com";
const DETAIL: &str = "/overseas/openapi/component/getComponentDetailByCode";
/// How many numbers one request asks for. Clients report a thousand; the documentation names no limit.
const BATCH: usize = 100;
/// The documentation names no limit of requests either, so this is a courtesy.
const PACE: Duration = Duration::from_millis(500);

pub struct JlcpcbApi<T: Transport> {
    service: Service<T>,
    keys: [Secret; 3],
    /// The offers of JLCPCB the project knows, by number.
    known: BTreeMap<String, Offer>,
    waiting: Waiting,
    answers: BTreeMap<String, Json>,
    /// Parts without a known number.
    unknown: BTreeSet<String>,
}

impl<T: Transport> std::fmt::Debug for JlcpcbApi<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JlcpcbApi")
    }
}

impl<T: Transport> JlcpcbApi<T> {
    /// `known`: earlier offers, of which the first of a number counts.
    pub fn new(transport: T, keys: [Secret; 3], known: impl IntoIterator<Item = Offer>) -> JlcpcbApi<T> {
        let mut by_number = BTreeMap::new();
        for offer in known {
            if offer.distributor == DISTRIBUTOR && is_number(&offer.sku) && !offer.mpn.is_empty() {
                by_number.entry(offer.sku.clone()).or_insert(offer);
            }
        }
        let [app, access, secret] = &keys;
        JlcpcbApi {
            service: Service::new(NAME, transport, PACE, &[app, access, secret]),
            keys,
            known: by_number,
            waiting: Waiting::default(),
            answers: BTreeMap::new(),
            unknown: BTreeSet::new(),
        }
    }

    fn numbers_of(&self, mpn: &str) -> Vec<String> {
        let of = self.known.iter().filter(|(_, o)| mpn_matches(mpn, &o.mpn));
        of.map(|(number, _)| number.clone()).collect()
    }

    fn fetch(&mut self, numbers: Vec<String>) -> Result<(), SupplyError> {
        let body = json!({ "componentCodes": numbers });
        let request = signed(
            &self.keys,
            DETAIL,
            &body,
            now(),
            &nonce().map_err(|e| self.service.error(&e))?,
        );
        let json = self.service.ask_json(&request)?;
        if json.get("code").and_then(Json::as_u64) != Some(200) {
            let said = [text(&json, "message"), text(&json, "msg")].concat();
            return Err(self
                .service
                .error(&format!("answer code {}: {said}", json["code"])));
        }
        let found = match json.pointer("/data/componentDetailResponseVOList") {
            Some(_) => list(&json, "/data/componentDetailResponseVOList"),
            None => list(&json, "/data"),
        };
        for item in found {
            self.answers.insert(text(item, "componentCode"), item.clone());
        }
        // What is not in the answer is no longer sold.
        for number in numbers {
            self.answers.entry(number).or_insert(Json::Null);
        }
        Ok(())
    }
}

impl<T: Transport> SupplySource for JlcpcbApi<T> {
    fn name(&self) -> &str {
        NAME
    }

    fn expect(&mut self, parts: &[&PartId]) {
        for part in parts {
            let numbers = self.numbers_of(&part.mpn);
            self.waiting.add(numbers);
        }
    }

    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        let numbers = self.numbers_of(&part.mpn);
        if numbers.is_empty() {
            self.unknown.insert(part.mpn.clone());
        }
        for some in numbers.chunks(BATCH) {
            let open: Vec<String> = some
                .iter()
                .filter(|n| !self.answers.contains_key(*n))
                .cloned()
                .collect();
            if !open.is_empty() {
                let ask = self.waiting.take_with(open, BATCH);
                self.fetch(ask)?;
            }
        }
        let offers = numbers.iter().filter_map(|number| {
            let item = self.answers.get(number).filter(|item| !item.is_null())?;
            Some(offer(item, self.known.get(number)?))
        });
        Ok(offers.collect())
    }

    fn notes(&self) -> Vec<String> {
        let mut out: Vec<String> = self.service.quota().into_iter().collect();
        if !self.unknown.is_empty() {
            out.push(format!(
                "{NAME}: no snapshot of the project has a JLCPCB number for {} parts, and this API does not search; \
                 `--source jlcpcb` finds them",
                self.unknown.len()
            ));
        }
        out
    }
}

fn is_number(sku: &str) -> bool {
    let digits = sku.strip_prefix('C').unwrap_or("");
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The offer that `item` states, with what only the `earlier` one says.
fn offer(item: &Json, earlier: &Offer) -> Offer {
    let breaks = list(item, "/priceRanges").iter().filter_map(|range| {
        Some(PriceBreak {
            quantity: count(range, "startQuantity").max(1),
            unit_price: price(range.get("unitPrice"))?,
        })
    });
    let mut attributes = earlier.attributes.clone();
    let library = match text(item, "libraryType").to_lowercase().as_str() {
        "basic" | "base" => "basic",
        // Nothing in the answer tells a preferred part from another extended one.
        "extended" | "expand" => match attributes.get("jlcpcb.library").map(String::as_str) {
            Some("preferred") => "preferred",
            _ => "extended",
        },
        _ => "",
    };
    if !library.is_empty() {
        attributes.insert("jlcpcb.library".to_owned(), library.to_owned());
    }
    Offer {
        stock: count(item, "stockCount"),
        moq: count(item, "minPurchaseNum").max(1),
        price_breaks: breaks.collect(),
        attributes,
        ..earlier.clone()
    }
}

/// A request with the header the documentation describes.
fn signed([app, access, secret]: &[Secret; 3], path: &str, body: &Json, time: u64, nonce: &str) -> Request {
    let request = Request::json(format!("{HOST}{path}"), body);
    let signature = signature(secret.reveal(), "POST", path, time, nonce, &request.body);
    let authorization = format!(
        "JOP appid=\"{}\",accesskey=\"{}\",nonce=\"{nonce}\",timestamp=\"{time}\",signature=\"{signature}\"",
        app.reveal(),
        access.reveal()
    );
    request.header("authorization", authorization)
}

fn signature(secret: &str, method: &str, path: &str, time: u64, nonce: &str, body: &str) -> String {
    // HMAC takes a key of any length, so there is no error to report.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(format!("{method}\n{path}\n{time}\n{nonce}\n{body}\n").as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

/// 32 letters and digits.
fn nonce() -> Result<String, String> {
    const SIGNS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let signs = bytes.iter().filter_map(|b| SIGNS.get(usize::from(b % 32)));
    Ok(signs.map(|s| char::from(*s)).collect())
}
