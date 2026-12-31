//! Mouser's Search API, version 1 (Swagger file <https://api.mouser.com/api/docs/V1>, read 2026-12-26). Nobody has tried it
//! with a key. The key goes into the address, as documented; numbers arrive as text, and the currency is that of the account.

use serde_json::{Value as Json, json};
use zap_base::num::Decimal;

use crate::{Break, Listing, Refusal, Request, Status, count, counted, encoded, list, price, text};

const URL: &str = "https://api.mouser.com/api/v1/search";
/// The most numbers one request may ask for, by the Swagger file.
pub const BATCH: usize = 10;
/// The most parts one answer has.
pub const MOST: usize = 50;

fn asked(by: &str, key: &str, body: &Json) -> Request {
    Request::json(format!("{URL}/{by}?apiKey={}", encoded(key)), body)
}

/// Whether a request [`by_numbers`] takes this one, between others.
pub fn is_exact(number: &str) -> bool {
    (3..=40).contains(&number.chars().count()) && !number.contains(['?', '*', '|'])
}

/// Up to [`BATCH`] numbers at once. The method is documented for Mouser's own numbers.
pub fn by_numbers(numbers: &[&str], key: &str) -> Request {
    let body = json!({ "SearchByPartRequest": {
        "mouserPartNumber": numbers.join("|"), "partSearchOptions": "Exact",
    } });
    asked("partnumber", key, &body)
}

pub fn by_text(text: &str, key: &str) -> Request {
    let body = json!({ "SearchByKeywordRequest": { "keyword": text, "records": MOST } });
    asked("keyword", key, &body)
}

/// The listings of an answer, also those that Mouser shows and does not sell; [`is_sold`] tells them apart. A wrong key and
/// a used up quota come inside of a good answer.
pub fn found(answer: &Json) -> Result<Vec<Listing>, Refusal> {
    if let Some(error) = list(answer, "/Errors").first() {
        let about = text(error, "PropertyName").to_lowercase().replace(' ', "");
        return Err(Refusal {
            message: format!("{} {}", text(error, "Code"), text(error, "Message")),
            is_final: about.contains("apikey"),
        });
    }
    if answer.get("SearchResults").is_none() {
        return Err(Refusal::of_shape("SearchResults"));
    }
    Ok(list(answer, "/SearchResults/Parts").iter().map(listing).collect())
}

pub fn is_sold(listing: &Listing) -> bool {
    !listing.sku.is_empty() && listing.sku != "N/A"
}

fn listing(item: &Json) -> Listing {
    let mut currency = String::new();
    let mut breaks = Vec::new();
    for entry in list(item, "/PriceBreaks") {
        let raw = price(entry.get("RawPrice")).filter(|p| *p != Decimal::ZERO);
        if let Some(unit_price) = raw.or_else(|| written(&text(entry, "Price"))) {
            currency = text(entry, "Currency");
            breaks.push(Break {
                quantity: count(entry, "Quantity").max(1),
                unit_price,
            });
        }
    }
    let attributes: Vec<(String, String)> = list(item, "/ProductAttributes")
        .iter()
        .map(|a| (text(a, "AttributeName"), text(a, "AttributeValue")))
        .collect();
    let restriction = text(item, "RestrictionMessage");
    let restriction = Some(restriction).filter(|r| !r.is_empty());
    Listing {
        sku: text(item, "MouserPartNumber"),
        manufacturer: text(item, "Manufacturer"),
        mpn: text(item, "ManufacturerPartNumber"),
        stock: count(item, "AvailabilityInStock"),
        moq: count(item, "Min").max(1),
        multiple: counted(item, "Mult").filter(|m| *m > 0),
        most: counted(item, "SalesMaximumOrderQty").filter(|m| *m > 0),
        currency,
        breaks,
        packaging: attributes
            .iter()
            .filter(|(name, _)| name == "Packaging")
            .map(|(_, value)| value.clone())
            .collect(),
        lead_days: lead_days(&text(item, "LeadTime")),
        status: status(&text(item, "LifecycleStatus"), &text(item, "IsDiscontinued")),
        url: text(item, "ProductDetailUrl"),
        description: text(item, "Description"),
        category: text(item, "Category"),
        datasheet: text(item, "DataSheetUrl"),
        parameters: attributes,
        notes: restriction
            .map(|r| ("mouser.restriction".to_owned(), r))
            .into_iter()
            .collect(),
        ..Listing::default()
    }
}

/// `84 Days`, `12 Weeks`.
fn lead_days(text: &str) -> Option<u32> {
    let mut words = text.split_whitespace();
    let n: u32 = words.next()?.parse().ok()?;
    match words.next()?.to_lowercase().as_str() {
        "day" | "days" => Some(n),
        "week" | "weeks" => n.checked_mul(7),
        _ => None,
    }
}

fn status(said: &str, discontinued: &str) -> Status {
    let said = said.to_lowercase();
    let says = |part: &str| said.contains(part);
    if says("obsolete") || discontinued.eq_ignore_ascii_case("true") {
        Status::Obsolete
    } else if says("end of life") || says("last time") {
        Status::EndOfLife
    } else if says("not recommended") || says("not for new") || says("nrnd") {
        Status::NotForNewDesigns
    } else {
        // An empty status and `New Product` say nothing of the end.
        Status::Unknown
    }
}

/// A price in the writing of a country: `$1,234.50`, `0,10 €`. `None` for `1,234`, which is a thousand or a little more
/// than one.
fn written(text: &str) -> Option<Decimal> {
    let is_part = |c: &char| c.is_ascii_digit() || matches!(c, '.' | ',');
    let number: String = text.chars().filter(is_part).collect();
    let number = number.trim_matches(['.', ',']);
    let Some(at) = number.rfind(['.', ',']) else {
        return Decimal::parse(number).ok();
    };
    let (whole, fraction) = (&number[..at], &number[at + 1..]);
    let sign = number[at..].chars().next()?;
    let groups = whole.contains(['.', ',']);
    if whole.contains(sign) {
        // The sign comes twice, so it parts thousands.
        return Decimal::parse(&number.replace(['.', ','], "")).ok();
    }
    if fraction.len() == 3 && !groups && whole != "0" {
        return None;
    }
    Decimal::parse(&format!("{}.{fraction}", whole.replace(['.', ','], ""))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_are_read_as_countries_write_them() {
        let of = |text: &str| written(text).map(|p| p.to_string());
        assert_eq!(of("$0.10").as_deref(), Some("0.10"));
        assert_eq!(of("1.234,56 €").as_deref(), Some("1234.56"));
        assert_eq!(of("US$1,234.50").as_deref(), Some("1234.50"));
        assert_eq!(of("0,105 €").as_deref(), Some("0.105"));
        assert_eq!(of("1,234,567").as_deref(), Some("1234567"));
        assert_eq!(of("12").as_deref(), Some("12"));
        assert_eq!(of("1,234"), None, "a thousand or a little more than one");
        assert_eq!(of("on request"), None);
    }
}
