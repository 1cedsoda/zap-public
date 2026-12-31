//! DigiKey's Product Information API, version 4 (OpenAPI file of its developer portal, read 2026-12-26), with OAuth client
//! credentials. Nobody has tried it with a key. By DigiKey, stock and prices of a search may be a day old.

use serde_json::{Value as Json, json};

use crate::{Listing, Refusal, Request, Status, breaks, count, counted, encoded, list, text, text_at};

pub const TOKEN: &str = "https://api.digikey.com/v1/oauth2/token";
const URL: &str = "https://api.digikey.com/products/v4/search";
/// The most products one answer of a search has.
pub const PAGE: u64 = 50;

/// Whose prices are asked for.
#[derive(Clone, Debug)]
pub struct Locale {
    pub site: String,
    pub language: String,
    pub currency: String,
    /// The customer whose own prices count.
    pub account: Option<String>,
}

impl Default for Locale {
    /// The site for the United States in US dollars.
    fn default() -> Locale {
        Locale {
            site: "US".to_owned(),
            language: "en".to_owned(),
            currency: "USD".to_owned(),
            account: None,
        }
    }
}

fn asked(request: Request, bearer: &str, id: &str, locale: &Locale) -> Request {
    let request = request
        .header("authorization", bearer)
        .header("x-digikey-client-id", id)
        .header("x-digikey-locale-site", &locale.site)
        .header("x-digikey-locale-language", &locale.language)
        .header("x-digikey-locale-currency", &locale.currency);
    match &locale.account {
        Some(account) => request.header("x-digikey-account-id", account),
        None => request,
    }
}

/// Products whose number or text has `keywords`; `page` counts from 0.
pub fn search(keywords: &str, page: u64, bearer: &str, id: &str, locale: &Locale) -> Request {
    let body = json!({ "Keywords": keywords, "Limit": PAGE, "Offset": page * PAGE });
    asked(Request::json(format!("{URL}/keyword"), &body), bearer, id, locale)
}

/// Prices of a number, of its maker or of DigiKey. The service matches parts of numbers too, and every maker that has it.
pub fn prices(number: &str, bearer: &str, id: &str, locale: &Locale) -> Request {
    let request = Request::get(format!("{URL}/{}/pricing?limit=10", encoded(number)));
    asked(request, bearer, id, locale)
}

pub fn details(number: &str, bearer: &str, id: &str, locale: &Locale) -> Request {
    let request = Request::get(format!("{URL}/{}/productdetails", encoded(number)));
    asked(request, bearer, id, locale)
}

/// The listings of a [`search`] and how many products it has on all pages.
pub fn found(answer: &Json) -> (Vec<Listing>, u64) {
    let currency = match text_at(answer, "/SearchLocaleUsed/Currency") {
        none if none.is_empty() => "USD".to_owned(),
        used => used,
    };
    let site = text_at(answer, "/SearchLocaleUsed/Site");
    let products = list(answer, "/ExactMatches")
        .iter()
        .chain(list(answer, "/Products"));
    let mut out: Vec<Listing> = Vec::new();
    for product in products {
        let is_over = product.get("EndOfLife").and_then(Json::as_bool) == Some(true);
        let status = status(&text_at(product, "/ProductStatus/Status"), is_over);
        for listing in variations(product, &currency, &site, status) {
            if !out.iter().any(|o| o.sku == listing.sku) {
                out.push(listing);
            }
        }
    }
    (out, count(answer, "ProductsCount"))
}

/// The listings of an answer to [`prices`]. DigiKey says which locale it used, which is another one than was asked for where
/// that is not allowed.
pub fn priced(answer: &Json, asked: &Locale) -> Result<Vec<Listing>, Refusal> {
    if answer.get("ProductPricings").is_none() {
        return Err(Refusal::of_shape("ProductPricings"));
    }
    let used = |name: &str, asked: &str| match text_at(answer, &format!("/SettingsUsed/SearchLocale/{name}"))
    {
        none if none.is_empty() => asked.to_owned(),
        used => used,
    };
    let (currency, site) = (used("Currency", &asked.currency), used("Site", &asked.site));
    let of = list(answer, "/ProductPricings").iter().flat_map(|product| {
        let is = |name: &str| product.get(name).and_then(Json::as_bool) == Some(true);
        let status = if is("IsObsolete") || is("IsDiscontinued") {
            Status::Obsolete
        } else if is("IsEndOfLife") {
            Status::EndOfLife
        } else {
            Status::Active
        };
        variations(product, &currency, &site, status)
    });
    Ok(of.collect())
}

/// The product of an answer to [`details`], without prices and stock.
pub fn detailed(answer: &Json) -> Option<Listing> {
    let product = answer.get("Product").filter(|p| p.is_object())?;
    Some(described(product))
}

fn described(product: &Json) -> Listing {
    let parameters = list(product, "/Parameters")
        .iter()
        .map(|p| (text(p, "ParameterText"), text(p, "ValueText")));
    let parameters: Vec<(String, String)> = parameters.filter(|(name, _)| !name.is_empty()).collect();
    let named = |name: &str| parameters.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
    let package = named("Supplier Device Package").or_else(|| named("Package / Case"));
    let lead = text(product, "ManufacturerLeadWeeks");
    let weeks = lead.split_whitespace().next().and_then(|w| w.parse::<u32>().ok());
    Listing {
        manufacturer: text_at(product, "/Manufacturer/Name"),
        mpn: text(product, "ManufacturerProductNumber"),
        moq: 1,
        package: package.unwrap_or_default(),
        lead_days: weeks.and_then(|w| w.checked_mul(7)),
        url: text(product, "ProductUrl"),
        description: text_at(product, "/Description/ProductDescription"),
        category: text_at(product, "/Category/Name"),
        datasheet: text(product, "DatasheetUrl"),
        parameters,
        ..Listing::default()
    }
}

/// One listing for each way the product is packed: a cut tape, a reel.
fn variations(product: &Json, currency: &str, site: &str, status: Status) -> Vec<Listing> {
    let common = described(product);
    let of = list(product, "/ProductVariations").iter().map(|of| {
        // The prices of the account count where it has any.
        let own = list(of, "/MyPricing");
        let entries = match own.is_empty() {
            true => list(of, "/StandardPricing"),
            false => own,
        };
        let mut notes = Vec::new();
        if !own.is_empty() {
            notes.push(("digikey.price".to_owned(), "account".to_owned()));
        }
        // Another company ships it and may ask for shipping of its own.
        if of.get("MarketPlace").and_then(Json::as_bool) == Some(true) {
            notes.push(("digikey.marketplace".to_owned(), "yes".to_owned()));
        }
        let packing = text_at(of, "/PackageType/Name");
        Listing {
            sku: text(of, "DigiKeyProductNumber"),
            stock: count(of, "QuantityAvailableforPackageType"),
            moq: count(of, "MinimumOrderQuantity").max(1),
            most: counted(of, "MaxQuantityForDistribution").filter(|most| *most > 0),
            currency: currency.to_owned(),
            region: site.to_owned(),
            breaks: breaks(entries, "BreakQuantity", "UnitPrice"),
            packaging: Some(packing).filter(|p| !p.is_empty()).into_iter().collect(),
            status,
            notes,
            ..common.clone()
        }
    });
    of.filter(|listing| !listing.sku.is_empty()).collect()
}

/// `Discontinued at DigiKey` says nothing of the maker.
fn status(said: &str, is_over: bool) -> Status {
    match said.to_lowercase().as_str() {
        "obsolete" => Status::Obsolete,
        "last time buy" => Status::EndOfLife,
        // The search marks with it what no order is taken for any more.
        _ if is_over => Status::Obsolete,
        "not for new designs" => Status::NotForNewDesigns,
        "active" => Status::Active,
        _ => Status::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_at_the_distributor_is_not_the_end_of_the_part() {
        assert_eq!(status("Discontinued at DigiKey", false), Status::Unknown);
        assert_eq!(status("Not For New Designs", false), Status::NotForNewDesigns);
        assert_eq!(status("Last Time Buy", true), Status::EndOfLife);
        assert_eq!(status("Active", true), Status::Obsolete);
    }
}
