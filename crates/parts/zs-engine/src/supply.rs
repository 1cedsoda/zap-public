//! Offers of parts through the connections that sell them (`docs/parts/08-supply.typ`), and exchange rates.

use crate::util::{err, golden, mpn_of, text};
use crate::view::{OfferAnswer, OfferState, OfferView};
use crate::{BoxedProvider, Connection, Engine, Result};
use chrono::{DateTime, Duration as Days, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use zs_connect::{Capability, Descriptor, Offer, Provider};
use zs_model::{EntityKind, Hash, Id};
use zs_store::{Event, Reads, must};
use zs_supply::Fetched;
use zs_supply::fx::RateTable;
use zs_supply::plan::{Job, Outcome};
use zs_terms::Audience;

struct Orderable {
    connection: String,
    sku: String,
    library: Option<String>,
}

fn sellers(e: &Engine) -> Vec<Descriptor> {
    e.providers
        .iter()
        .map(Provider::descriptor)
        .filter(|d| d.capabilities.contains(&Capability::Offers))
        .collect()
}

/// Every orderable of the part whose connection sells.
fn orderables(e: &Engine, sellers: &[Descriptor], part: &Id) -> Vec<Orderable> {
    let p = &e.store;
    let mut out: Vec<Orderable> = Vec::new();
    for o in p
        .children(&e.resolve(part))
        .into_iter()
        .filter(|i| i.kind == EntityKind::Orderable)
    {
        for c in p.claims(&o.id) {
            let (connection, sku) = (&c.source.connection, &c.source.record);
            let known = |o: &Orderable| o.connection == *connection && o.sku == *sku;
            if sku.is_empty() || !sellers.iter().any(|d| d.id == *connection) || out.iter().any(known) {
                continue;
            }
            out.push(Orderable {
                connection: connection.clone(),
                sku: sku.clone(),
                library: text(p, &o.id, "library"),
            });
        }
    }
    out
}

fn view(f: Fetched, library: Option<String>, history: Vec<(String, u64, Option<f64>)>) -> OfferView {
    let own = |(k, v): &(String, String)| k.ends_with(".library").then(|| v.clone());
    let o = f.offer;
    OfferView {
        library: o.attributes.iter().find_map(own).or(library),
        connection: o.connection,
        sku: o.sku,
        mpn: o.mpn,
        manufacturer: o.manufacturer,
        stock: o.stock,
        moq: o.moq,
        order_multiple: o.order_multiple,
        max_quantity: o.max_quantity,
        currency: o.currency,
        tax: o.tax,
        price_breaks: o
            .price_breaks
            .iter()
            .map(|b| (b.quantity, b.unit_price))
            .collect(),
        packaging: o.packaging,
        lead_time_days: o.lead_time_days,
        lifecycle: o.lifecycle,
        url: o.url,
        authorised: o.authorised,
        region: o.region,
        warehouses: o.warehouses,
        fetched: f.fetched.to_rfc3339(),
        expires: f.expires.to_rfc3339(),
        history,
    }
}

fn recorded(e: &Engine, o: &Orderable, offers: Vec<Fetched>) -> Vec<OfferView> {
    if offers.is_empty() {
        return vec![];
    }
    let history: Vec<_> = must(zs_supply::history(&e.store, &o.connection, &o.sku))
        .iter()
        .map(|f| (f.fetched.to_rfc3339(), f.offer.stock, f.unit_price(1)))
        .collect();
    offers
        .into_iter()
        .map(|f| view(f, o.library.clone(), history.clone()))
        .collect()
}

fn state_of(outcome: &Outcome) -> (OfferState, Option<String>) {
    match outcome {
        Outcome::Answered { .. } => (OfferState::Answered, None),
        Outcome::Failed { error } => (OfferState::NoAnswer, Some(error.clone())),
        Outcome::TimedOut { after_ms } => (
            OfferState::TimedOut,
            Some(format!("no answer within {} s", after_ms.div_ceil(1000))),
        ),
    }
}

/// One answer per orderable of each part. Distributors are asked side by side; the calls to one of them
/// follow each other, because its lock and its rate limit allow no more.
pub(crate) fn offers(e: &mut Engine, parts: &[Id], force: bool) -> Vec<(Id, Vec<OfferAnswer>)> {
    let sellers = sellers(e);
    let mut open: BTreeMap<&str, Vec<(usize, Orderable)>> = BTreeMap::new();
    let mut out: Vec<(Id, Vec<OfferAnswer>)> = Vec::new();
    let now = zs_model::now();
    for (i, part) in parts.iter().enumerate() {
        let mut known = Vec::new();
        for o in orderables(e, &sellers, part) {
            let Some(d) = sellers.iter().find(|d| d.id == o.connection) else {
                continue;
            };
            let kept = zs_supply::current(&e.store, &d.id, &o.sku).filter(|f| f.fresh(now));
            match kept {
                Some(f) if !force => known.push(OfferAnswer {
                    connection: d.id.clone(),
                    distributor: d.name.clone(),
                    sku: o.sku.clone(),
                    state: OfferState::Answered,
                    reason: None,
                    offers: recorded(e, &o, vec![f]),
                }),
                _ => open.entry(&d.id).or_default().push((i, o)),
            }
        }
        out.push((part.clone(), known));
    }
    // A distributor that let one question run into the time limit still holds its lock, so every further
    // one would wait just as long for nothing.
    let mut silent: BTreeMap<String, (OfferState, Option<String>)> = BTreeMap::new();
    for queue in open.values_mut() {
        queue.reverse();
    }
    loop {
        let round: Vec<(usize, Orderable)> = open.values_mut().filter_map(Vec::pop).collect();
        if round.is_empty() {
            break;
        }
        let ask: Vec<&Orderable> = round
            .iter()
            .map(|(_, o)| o)
            .filter(|o| !silent.contains_key(&o.connection))
            .collect();
        let jobs = ask.iter().filter_map(|o| job(e, o)).collect();
        let mut outcomes: BTreeMap<String, Outcome> = zs_supply::plan::run(jobs, |_| {})
            .into_iter()
            .map(|r| (r.connection, r.outcome))
            .collect();
        for (i, o) in round {
            let Some(d) = sellers.iter().find(|d| d.id == o.connection) else {
                continue;
            };
            let (mut state, mut reason, mut offers) = (OfferState::NoAnswer, None, None);
            if let Some(outcome) = outcomes.remove(&o.connection) {
                (state, reason) = state_of(&outcome);
                if state == OfferState::TimedOut {
                    silent.insert(o.connection.clone(), (state, reason.clone()));
                }
                if let Outcome::Answered { offers: found } = outcome {
                    match zs_supply::keep(&e.store, d, found) {
                        Ok(found) => offers = Some(found),
                        Err(why) => (state, reason) = (OfferState::NoAnswer, Some(why)),
                    }
                }
            } else if let Some(before) = silent.get(&o.connection) {
                (state, reason) = before.clone();
            }
            let offers = offers.unwrap_or_else(|| {
                zs_supply::current(&e.store, &o.connection, &o.sku)
                    .into_iter()
                    .collect()
            });
            out[i].1.push(OfferAnswer {
                connection: d.id.clone(),
                distributor: d.name.clone(),
                sku: o.sku.clone(),
                state,
                reason,
                offers: recorded(e, &o, offers),
            });
        }
    }
    out
}

fn job(e: &Engine, o: &Orderable) -> Option<Job> {
    let provider = e.providers[e.provider_index(&o.connection)?].shared().clone();
    let sku = o.sku.clone();
    Some(Job::new(&o.connection, e.config.offer_timeout, move || {
        // A provider holds no state a panic could leave half written.
        let mut p = provider.lock().unwrap_or_else(|e| e.into_inner());
        p.offers(&sku).map_err(err)
    }))
}

/// What a distributor has to be asked to find a part under someone's own account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveQuestion {
    number: String,
    /// Slug of the maker; a number alone may be used by several.
    maker: Option<String>,
}

pub(crate) fn live_question(e: &Engine, part: &Id) -> LiveQuestion {
    let p = &e.view();
    let id = e.resolve(part);
    LiveQuestion {
        number: mpn_of(p, &id),
        maker: golden(p, &id).map(|(maker, _)| maker),
    }
}

/// Offers through connections that carry one person's own keys. The terms of these distributors allow
/// showing an answer to that person and keeping it nowhere, so this takes no store and the caller must not
/// write the result down, put it on a shared page or into a cache.
pub fn live_offers(
    question: &LiveQuestion,
    connections: Vec<BoxedProvider>,
    audience: &Audience,
    timeout: Duration,
) -> Vec<OfferAnswer> {
    let connections: Vec<Connection> = connections.into_iter().map(Connection::from).collect();
    let mut refused = BTreeMap::new();
    let mut jobs = Vec::new();
    for c in &connections {
        let d = c.descriptor();
        match zs_terms::permit_live(&d.terms.licence, audience) {
            Ok(()) => {
                let job = Job::offers_for(&d.id, c.shared(), &question.number, timeout);
                jobs.push(job);
            }
            Err(r) => {
                refused.insert(d.id, r.to_string());
            }
        }
    }
    let mut outcomes: BTreeMap<String, Outcome> = zs_supply::plan::run(jobs, |_| {})
        .into_iter()
        .map(|r| (r.connection, r.outcome))
        .collect();
    let ours = |o: &Offer| {
        let maker = zs_identity::manufacturer_slug(&o.manufacturer);
        question.maker.as_ref().is_none_or(|m| *m == maker)
    };
    connections
        .iter()
        .map(|c| {
            let d = c.descriptor();
            let mut answer = OfferAnswer {
                connection: d.id.clone(),
                distributor: d.name.clone(),
                sku: String::new(),
                state: OfferState::NoAnswer,
                reason: refused.remove(&d.id),
                offers: vec![],
            };
            let Some(outcome) = outcomes.remove(&d.id) else {
                return answer;
            };
            (answer.state, answer.reason) = state_of(&outcome);
            if let Outcome::Answered { offers } = outcome {
                let now = zs_model::now();
                answer.offers = offers
                    .into_iter()
                    .filter(ours)
                    .map(|offer| Fetched {
                        offer,
                        fetched: now,
                        expires: now,
                        terms: d.terms.reference(),
                    })
                    .map(|f| view(f, None, vec![]))
                    .collect();
            }
            answer
        })
        .collect()
}

const RATES: &str = "rates";
const RATES_KEY: &str = "euro";

#[derive(Serialize, Deserialize)]
struct KeptRates {
    asked: DateTime<Utc>,
    table: RateTable,
}

/// The rates of the last working day. Asked for at most once a day, since the bank publishes no more, and
/// after a failure not again within the hour; an older table is still a table, and it carries its date.
pub(crate) fn rates(e: &mut Engine) -> Option<RateTable> {
    let kept: Option<KeptRates> = e
        .store
        .state(RATES, RATES_KEY)
        .and_then(|v| serde_json::from_value(v).ok());
    let now = zs_model::now();
    let fresh = kept.as_ref().is_some_and(|k| now - k.asked < Days::days(1));
    let failed = e.rates_failed.is_some_and(|then| now - then < Days::hours(1));
    if !fresh
        && !failed
        && let Some(ask) = e.config.rates.clone()
    {
        match ask() {
            Ok(table) => {
                let value = KeptRates {
                    asked: now,
                    table: table.clone(),
                };
                // Rates that cannot be written down are still right.
                let _ = e.store.append(vec![Event::State {
                    ns: RATES.into(),
                    key: RATES_KEY.into(),
                    value: serde_json::to_value(&value).expect("rates serialize"),
                }]);
                e.rates_failed = None;
                return Some(table);
            }
            Err(_) => e.rates_failed = Some(now),
        }
    }
    kept.map(|k| k.table)
}

pub(crate) fn snapshot(e: &mut Engine, parts: &[Id]) -> Result<Vec<Hash>> {
    let sellers = sellers(e);
    let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for part in parts {
        for o in orderables(e, &sellers, part) {
            by.entry(o.connection).or_default().insert(o.sku);
        }
    }
    let mut out = Vec::new();
    for (connection, skus) in by {
        let skus: Vec<String> = skus.into_iter().collect();
        out.push(zs_supply::snapshot(&e.store, &connection, &skus)?.hash);
    }
    Ok(out)
}
