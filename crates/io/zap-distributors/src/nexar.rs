//! Nexar (Octopart), many distributors in one answer. Its limit counts the parts of the answers, not the requests. The query
//! is that of its public examples; `sku`, `moq` and the currency are from knowledge of the schema, and nobody has tried it
//! with a key.

use serde_json::{Value as Json, json};

use crate::{Listing, Refusal, Request, breaks, count, list, text, text_at};

pub const TOKEN: &str = "https://identity.nexar.com/connect/token";
pub const SCOPE: &str = "supply.domain";
const URL: &str = "https://api.nexar.com/graphql";
const QUERY: &str = "query Offers($q: String!, $limit: Int!) {
  supSearchMpn(q: $q, limit: $limit) {
    results { part {
      mpn
      manufacturer { name }
      sellers { company { name } offers { sku inventoryLevel moq prices { quantity price currency } } }
    } }
  }
}";

/// At most `limit` parts for a number.
pub fn by_number(number: &str, limit: u32, bearer: &str) -> Request {
    let body = json!({ "query": QUERY, "variables": { "q": number, "limit": limit } });
    Request::json(URL, &body).header("authorization", bearer)
}

/// The listings, and how many parts the answer has, which is what the plan counts.
pub fn found(answer: &Json) -> Result<(Vec<Listing>, usize), Refusal> {
    if let Some(error) = list(answer, "/errors").first() {
        let message = text(error, "message");
        return Err(Refusal {
            is_final: message.to_lowercase().contains("limit"),
            message,
        });
    }
    let results = list(answer, "/data/supSearchMpn/results");
    let parts = results.iter().filter_map(|r| r.get("part"));
    Ok((parts.flat_map(listings).collect(), results.len()))
}

fn listings(part: &Json) -> Vec<Listing> {
    let mut out = Vec::new();
    for seller in list(part, "/sellers") {
        let company = text_at(seller, "/company/name");
        for offer in list(seller, "/offers") {
            let sku = text(offer, "sku");
            if sku.is_empty() || company.is_empty() {
                continue;
            }
            // An offer has one price list for each currency; the first one counts.
            let prices = list(offer, "/prices");
            let currency = prices.first().map(|p| text(p, "currency")).unwrap_or_default();
            let mine: Vec<Json> = prices
                .iter()
                .filter(|p| text(p, "currency") == currency)
                .cloned()
                .collect();
            out.push(Listing {
                seller: company.clone(),
                sku,
                manufacturer: text_at(part, "/manufacturer/name"),
                mpn: text(part, "mpn"),
                stock: count(offer, "inventoryLevel"),
                moq: count(offer, "moq").max(1),
                currency,
                breaks: breaks(&mine, "quantity", "price"),
                ..Listing::default()
            });
        }
    }
    out
}
