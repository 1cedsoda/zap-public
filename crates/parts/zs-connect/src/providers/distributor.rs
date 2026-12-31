//! What the distributor connections share: credentials from the environment, the live-only provider shape
//! their terms force on us, and property mapping through one declared table per provider.

use crate::http::{Https, Transport};
use crate::providers::{digikey, element14, mouser};
use crate::record::{Fact, Lifecycle, Offer, Packaging, Parent, PriceBreak, Record, Target, Warehouse};
use crate::{ConnectError, Provider, Result, units};
use std::time::Duration;
use zap_distributors::{Listing, Status};
use zs_identity::{mpn, mpn_key};
use zs_model::{EntityKind, Key, Value};
use zs_schema::Source;

/// Reads a setting by name; the environment in production, a closure in tests.
pub type Settings<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn environment(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// The distributors whose credentials are set. A distributor without them is absent, not an error.
pub fn configured(settings: Settings, timeout: Duration) -> Vec<Box<dyn Provider + Send + Sync>> {
    let mut out: Vec<Box<dyn Provider + Send + Sync>> = Vec::new();
    if let Some(c) = digikey::Config::read(settings) {
        out.push(Box::new(digikey::DigiKey::new(c, Https::with_timeout(timeout))));
    }
    if let Some(c) = mouser::Config::read(settings) {
        out.push(Box::new(mouser::Mouser::new(c, Https::with_timeout(timeout))));
    }
    if let Some(c) = element14::Config::read(settings) {
        out.push(Box::new(element14::Element14::new(
            c,
            Https::with_timeout(timeout),
        )));
    }
    out
}

/// A parameter as a fact about the part, through the source's declared table.
pub(crate) fn parameter(source: &Source, name: &str, raw: &str) -> Option<Fact> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "-" {
        return None;
    }
    let (value, conditions) = units::parse(raw).unwrap_or_else(|| (Value::text(raw), vec![]));
    let mapped = source.map(name, value, conditions)?;
    Some(Fact::mapped(Target::Parent, mapped))
}

/// What `connection` lists, as an offer. What its answer leaves open is unknown here too.
pub(crate) fn offer(connection: &str, l: &Listing) -> Offer {
    let mut o = Offer::new(connection, &l.sku, &l.manufacturer, &l.mpn);
    o.stock = l.stock;
    o.moq = l.moq;
    o.order_multiple = l.multiple;
    o.max_quantity = l.most;
    o.currency = l.currency.clone();
    o.price_breaks = l
        .breaks
        .iter()
        .filter_map(|b| {
            Some(PriceBreak {
                quantity: b.quantity,
                // The shortest text of the number that the answer has, so the same number again.
                unit_price: b.unit_price.to_string().parse().ok()?,
            })
        })
        .collect();
    o.packaging = l.packaging.iter().map(|p| Packaging::parse(p)).collect();
    o.lead_time_days = l.lead_days;
    o.lifecycle = match l.status {
        Status::Active => Lifecycle::Active,
        Status::NotForNewDesigns => Lifecycle::NotForNewDesigns,
        Status::EndOfLife => Lifecycle::EndOfLife,
        Status::Obsolete => Lifecycle::Obsolete,
        Status::Unknown => Lifecycle::Unknown,
    };
    let stated = |text: &String| Some(text.clone()).filter(|t| !t.is_empty());
    o.url = stated(&l.url);
    o.region = stated(&l.region);
    o.warehouses = l
        .warehouses
        .iter()
        .map(|(name, stock)| Warehouse {
            name: name.clone(),
            stock: *stock,
        })
        .collect();
    o.attributes = l.notes.clone();
    o
}

/// What `source` lists under `key`, as a record of the orderable and its part.
pub(crate) fn record(connection: &str, source: &Source, key: &str, l: &Listing) -> Record {
    let mut r = Record {
        key: key.to_owned(),
        entity: EntityKind::Orderable,
        label: key.to_owned(),
        keys: vec![Key::new(connection, key)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(&l.manufacturer, &l.mpn)],
            label: l.mpn.clone(),
        }),
        facts: vec![],
        files: vec![],
        links: vec![],
    };
    text_facts(
        &mut r,
        &[
            ("manufacturer", &l.manufacturer),
            ("mpn", &l.mpn),
            ("description", &l.description),
            ("category", &l.category),
            ("datasheet_url", &l.datasheet),
        ],
    );
    let parameters = l.parameters.iter();
    r.facts
        .extend(parameters.filter_map(|(name, raw)| parameter(source, name, raw)));
    r
}
pub(crate) fn text_facts(record: &mut Record, facts: &[(&str, &str)]) {
    for (property, text) in facts {
        let text = text.trim();
        if !text.is_empty() {
            record.facts.push(Fact::parent(property, Value::text(text)));
        }
    }
}

pub(crate) fn same_number(a: &str, b: &str) -> bool {
    mpn(a) == mpn(b)
}

pub(crate) fn failure(connection: &str, detail: impl Into<String>) -> ConnectError {
    ConnectError::Source {
        connection: connection.to_owned(),
        detail: detail.into(),
    }
}

pub(crate) fn live_only<T>(connection: &str, what: &str) -> Result<T> {
    Err(ConnectError::Unsupported {
        connection: connection.to_owned(),
        what: format!("{what}: the terms forbid storing, use view or offers"),
    })
}

/// Send and parse JSON. `secret` is removed from every error, since a key in the query string would
/// otherwise reach logs through the transport's message.
pub(crate) fn json(
    transport: &mut dyn Transport,
    connection: &str,
    request: &crate::http::Request,
    secret: &str,
) -> Result<serde_json::Value> {
    let hide = |t: String| {
        let encoded = crate::http::encode(secret);
        t.replace(secret, "[key]").replace(&encoded, "[key]")
    };
    let answer = transport
        .send(request)
        .map_err(|e| failure(connection, hide(e)))?;
    match answer.status {
        200..=299 => {}
        401 | 403 => {
            return Err(failure(connection, format!("access refused ({})", answer.status)));
        }
        429 => return Err(failure(connection, "rate limit reached (429)")),
        s => {
            let start: String = answer.body.chars().take(200).collect();
            return Err(failure(connection, hide(format!("status {s}: {start}"))));
        }
    }
    serde_json::from_str(&answer.body)
        .map_err(|e| failure(connection, format!("answer is not the documented JSON: {e}")))
}
