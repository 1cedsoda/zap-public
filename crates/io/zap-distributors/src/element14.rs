//! Farnell, Newark and element14 through the Product Search API (REST description on <https://partner.element14.com>, read
//! 2026-12-26). Nobody has tried it with a key. Each store has prices and stock of its own.

use serde_json::Value as Json;

use crate::{Listing, Refusal, Request, Status, breaks, count, counted, encoded, list, text};

const URL: &str = "https://api.element14.com/catalog/products";

/// The API states no currency. These stores sell in their country's only currency; for any other store somebody has to say
/// which one it is.
pub const STORES: [(&str, &str); 5] = [
    ("uk.farnell.com", "GBP"),
    ("de.farnell.com", "EUR"),
    ("fr.farnell.com", "EUR"),
    ("at.farnell.com", "EUR"),
    ("www.newark.com", "USD"),
];

/// A store and the currency of its prices.
#[derive(Clone, Debug)]
pub struct Store {
    pub name: String,
    pub currency: String,
}

impl Store {
    /// The store `name`, by default the British one. `None` where nobody states the currency.
    pub fn of(name: Option<String>, currency: Option<String>) -> Option<Store> {
        let name = name.unwrap_or_else(|| STORES[0].0.to_owned());
        let known = || {
            STORES
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, c)| (*c).to_owned())
        };
        let currency = currency.or_else(known)?;
        Some(Store { name, currency })
    }

    /// Under which name the store sells.
    pub fn seller(&self) -> &'static str {
        if self.name.contains("farnell") {
            "Farnell"
        } else if self.name.contains("newark") {
            "Newark"
        } else {
            "element14"
        }
    }
}

fn asked(term: &str, store: &Store, key: &str) -> Request {
    Request::get(format!(
        "{URL}?versionNumber=1.5&term={}&storeInfo.id={}&resultsSettings.offset=0\
         &resultsSettings.numberOfResults=25&resultsSettings.responseGroup=large\
         &callInfo.responseDataFormat=JSON&callInfo.apiKey={}",
        encoded(term),
        encoded(&store.name),
        encoded(key)
    ))
}

/// The products with this number of their maker.
pub fn by_number(number: &str, store: &Store, key: &str) -> Request {
    asked(&format!("manuPartNum:{number}"), store, key)
}

/// Products that say `text` anywhere.
pub fn by_text(text: &str, store: &Store, key: &str) -> Request {
    asked(&format!("any:{text}"), store, key)
}
/// The product with this order code.
pub fn by_code(sku: &str, store: &Store, key: &str) -> Request {
    asked(&format!("id:{sku}"), store, key)
}

pub fn found(answer: &Json, store: &Store) -> Result<Vec<Listing>, Refusal> {
    // The wrapper is named after the kind of search (`keywordSearchReturn`, ..). One without products has found nothing.
    let Some(kinds) = answer.as_object().filter(|o| !o.is_empty()) else {
        return Err(Refusal::of_shape("..SearchReturn"));
    };
    let products = kinds.values().find_map(|v| v.get("products"));
    let products = products.and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
    Ok(products.iter().map(|p| listing(p, store)).collect())
}

fn listing(product: &Json, store: &Store) -> Listing {
    let stock = product.get("stock").unwrap_or(&Json::Null);
    let mut notes = Vec::new();
    if let Some(lead) = counted(stock, "leastLeadTime").filter(|lead| *lead > 0) {
        // The documentation gives this number no unit, so it is shown as the service wrote it.
        notes.push(("element14.least_lead_time".to_owned(), lead.to_string()));
    }
    let parameters = list(product, "/attributes").iter().map(|a| {
        let value = format!("{}{}", text(a, "attributeValue"), text(a, "attributeUnit"));
        (text(a, "attributeLabel"), value)
    });
    Listing {
        sku: text(product, "sku"),
        manufacturer: text(product, "brandName"),
        mpn: text(product, "translatedManufacturerPartNumber"),
        stock: count(stock, "level"),
        // Spelled like this in the API.
        moq: count(product, "translatedMinimumOrderQuality").max(1),
        multiple: counted(product, "orderMultiples").filter(|m| *m > 0),
        currency: store.currency.clone(),
        region: store.name.clone(),
        // The price with tax is a field of its own (`costIncTax`).
        breaks: breaks(list(product, "/prices"), "from", "cost"),
        packaging: Some(text(product, "packageName"))
            .filter(|p| !p.is_empty())
            .into_iter()
            .collect(),
        status: status(product),
        url: text(product, "productURL"),
        description: text(product, "displayName"),
        datasheet: list(product, "/datasheets")
            .first()
            .map(|d| text(d, "url"))
            .unwrap_or_default(),
        parameters: parameters.collect(),
        warehouses: list(stock, "/regionalBreakdown")
            .iter()
            .map(|r| (text(r, "warehouse"), count(r, "level")))
            .collect(),
        notes,
        ..Listing::default()
    }
}

fn status(product: &Json) -> Status {
    let code = product.get("releaseStatusCode").and_then(Json::as_i64);
    match (text(product, "productStatus").as_str(), code) {
        ("NO_LONGER_MANUFACTURED", _) | (_, Some(7)) => Status::Obsolete,
        (_, Some(6)) => Status::EndOfLife,
        (_, Some(4)) => Status::Active,
        _ => Status::Unknown,
    }
}
