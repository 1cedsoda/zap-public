//! JLCPCB/LCSC in the format of its web shop's parts search, for answers that were recorded. The shop itself is never
//! asked, because its terms forbid it: `http::paused` refuses the address. Keyword search pages are the `list`; a part code is the `fetch`; the same answer
//! carries price breaks and stock for `offers`.

use crate::http::{Https, Transport};
use crate::packages::text_parent;
use crate::record::{Fact, FileRef, Link, ListScope, Offer, Parent, PriceBreak, Record, Target};
use crate::{Capability, ConnectError, Descriptor, Latency, Provider, Result, units};
use serde_json::Value as Json;
use zs_identity::{manufacturer_slug, mpn_key};
use zs_model::{ArtifactKind, EntityKind, Key, Value};
use zs_schema::JLCPCB;

pub const URL: &str =
    "https://jlcpcb.com/api/overseas-pcb-order/v1/shoppingCart/smtGood/selectSmtComponentList";
pub const ID: &str = "jlcpcb";

pub struct Jlcpcb<T: Transport = Https> {
    pub transport: T,
}

impl Jlcpcb<Https> {
    pub fn live() -> Jlcpcb<Https> {
        Jlcpcb {
            transport: Https::default(),
        }
    }
}

pub fn request(keyword: &str, page: u32, size: usize) -> String {
    serde_json::json!({ "keyword": keyword, "currentPage": page, "pageSize": size }).to_string()
}

fn text(item: &Json, key: &str) -> String {
    item.get(key)
        .and_then(Json::as_str)
        .unwrap_or("")
        .trim()
        .to_owned()
}

fn items(body: &str) -> Result<Vec<Json>> {
    let fail = |d: String| ConnectError::Source {
        connection: ID.into(),
        detail: d,
    };
    let json: Json = serde_json::from_str(body).map_err(|e| fail(format!("answer is not JSON: {e}")))?;
    if json.get("code").and_then(Json::as_u64) != Some(200) {
        return Err(fail(format!("answer code {}", json["code"])));
    }
    Ok(json
        .pointer("/data/componentPageInfo/list")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default())
}

pub fn library(item: &Json) -> &'static str {
    let preferred = item.get("preferredComponentFlag").and_then(Json::as_bool) == Some(true);
    match item.get("componentLibraryType").and_then(Json::as_str) {
        Some("base") => "basic",
        Some("expand") if preferred => "preferred",
        Some("expand") => "extended",
        _ => "unknown",
    }
}

fn breaks(item: &Json) -> Vec<PriceBreak> {
    item.get("componentPrices")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some(PriceBreak {
                quantity: p.get("startNumber")?.as_u64()?,
                unit_price: p.get("productPrice")?.as_f64()?,
            })
        })
        .collect()
}

fn offer(item: &Json) -> Offer {
    let mut o = Offer::new(
        ID,
        &text(item, "componentCode"),
        &text(item, "componentBrandEn"),
        &text(item, "componentModelEn"),
    );
    o.stock = item.get("stockCount").and_then(Json::as_u64).unwrap_or(0);
    o.moq = item
        .get("minPurchaseNum")
        .and_then(Json::as_u64)
        .unwrap_or(1)
        .max(1);
    o.currency = "USD".into();
    o.price_breaks = breaks(item);
    o.attributes = vec![("jlcpcb.library".into(), library(item).into())];

    let shop = text(item, "lcscGoodsUrl");
    if !shop.is_empty() {
        // Not `url`: that page sells the part at LCSC's price, not at the one of this offer.
        o.attributes.push(("jlcpcb.lcsc_url".into(), shop));
    }
    o
}
/// One search item as an orderable record whose parent is the part.
pub fn record(item: &Json) -> Option<Record> {
    let code = text(item, "componentCode");
    let mpn = text(item, "componentModelEn");
    let maker = text(item, "componentBrandEn");
    if code.is_empty() || mpn.is_empty() {
        return None;
    }
    let mut facts = vec![
        Fact::own("library", Value::text(library(item))),
        Fact::own(
            "stock",
            Value::Int {
                value: item.get("stockCount").and_then(Json::as_i64).unwrap_or(0),
            },
        ),
        Fact::own(
            "moq",
            Value::Int {
                value: item.get("minPurchaseNum").and_then(Json::as_i64).unwrap_or(1),
            },
        ),
        Fact::own(
            "price_breaks",
            Value::Json {
                json: serde_json::to_value(breaks(item)).expect("json"),
            },
        ),
        Fact::parent("manufacturer", Value::text(&maker)),
        Fact::parent("mpn", Value::text(&mpn)),
    ];
    let package = text(item, "componentSpecificationEn");
    if !package.is_empty() {
        facts.push(Fact::parent("package_text", Value::text(&package)));
    }
    let category = text(item, "componentTypeEn");
    if !category.is_empty() {
        facts.push(Fact::parent("category", Value::text(&category)));
    }
    let description = text(item, "describe");
    if !description.is_empty() {
        facts.push(Fact::parent(
            "description",
            Value::text(description.trim_end_matches(" ROHS")),
        ));
    }
    for a in item
        .get("attributes")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        let name = text(a, "attribute_name_en");
        let raw = text(a, "attribute_value_name");
        if name.is_empty() || raw.is_empty() || raw == "-" {
            continue;
        }
        let (value, conditions) = units::parse(&raw).unwrap_or_else(|| (Value::text(&raw), vec![]));
        facts.extend(
            JLCPCB
                .map(&name, value, conditions)
                .map(|m| Fact::mapped(Target::Parent, m)),
        );
    }
    let mut files = Vec::new();
    let datasheet = text(item, "dataManualUrl");
    if datasheet.starts_with("http") {
        facts.push(Fact::parent("datasheet_url", Value::text(&datasheet)));
        files.push(FileRef {
            kind: ArtifactKind::Document,
            name: format!("{code}.pdf"),
            media_type: "application/pdf".into(),
            target: Target::Parent,
            bytes: None,
            locator: Some(datasheet),
            upstream: Some(format!("manufacturer:{}", manufacturer_slug(&maker))),
        });
    }
    let mut links = Vec::new();
    if let Some(p) = text_parent(&package) {
        links.push(Link {
            relation: "package".into(),
            entity: p.entity,
            keys: p.keys,
            label: p.label,
        });
    }
    Some(Record {
        key: code.clone(),
        entity: EntityKind::Orderable,
        label: code.clone(),
        keys: vec![Key::new("lcsc", &code)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(&maker, &mpn)],
            label: mpn,
        }),
        facts,
        files,
        links,
    })
}

impl<T: Transport> Jlcpcb<T> {
    fn search(&mut self, keyword: &str, size: usize) -> Result<Vec<Json>> {
        let body = self
            .transport
            .post_json(URL, &request(keyword, 1, size))
            .map_err(|d| ConnectError::Source {
                connection: ID.into(),
                detail: d,
            })?;
        items(&body)
    }
}

impl<T: Transport> Provider for Jlcpcb<T> {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: "JLCPCB / LCSC parts".into(),
            capabilities: vec![
                Capability::List,
                Capability::Fetch,
                Capability::Offers,
                Capability::Documents,
            ],
            trust: 0.7,
            latency: Latency::Online,
            freshness_secs: 6 * 3600,
            terms: super::terms(ID),
            upstream_of_all: None,
        }
    }

    fn list(&mut self, scope: &ListScope) -> Result<Vec<Record>> {
        let mut out: Vec<Record> = Vec::new();
        for k in &scope.keywords {
            for item in self.search(k, scope.per_keyword.max(1))? {
                if let Some(r) = record(&item)
                    && !out.iter().any(|o| o.key == r.key)
                {
                    out.push(r);
                }
            }
        }
        Ok(out)
    }

    fn fetch(&mut self, key: &str) -> Result<Option<Record>> {
        Ok(self
            .search(key, 10)?
            .iter()
            .filter_map(record)
            .find(|r| r.key == key))
    }

    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        let found = self.search(key, 10)?;
        Ok(found
            .iter()
            .filter(|i| text(i, "componentCode") == key)
            .map(offer)
            .collect())
    }

    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        Ok(self
            .search(number, 50)?
            .iter()
            .filter(|i| zs_identity::mpn(&text(i, "componentModelEn")) == zs_identity::mpn(number))
            .map(offer)
            .collect())
    }

    fn document(&mut self, locator: &str) -> Result<Vec<u8>> {
        if !locator.starts_with("https://") {
            return Err(ConnectError::Source {
                connection: ID.into(),
                detail: format!("not a URL: {locator}"),
            });
        }
        self.transport.get(locator).map_err(|d| ConnectError::Source {
            connection: ID.into(),
            detail: d,
        })
    }
}
