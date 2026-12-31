//! Supply is live input, not master data (`docs/parts/08-supply.typ`). An offer is fetched with a lifetime and
//! kept as a state of the facts; every fetch is an event, so the log is the price and stock history. A
//! snapshot pins the offers a build used, as an artifact with a hash.

pub mod freshness;
pub mod fx;
pub mod plan;
pub mod price;
pub mod rank;
use chrono::Duration;
use serde::{Deserialize, Serialize};
use zs_connect::{Descriptor, Offer, Provider};
use zs_model::{Artifact, ArtifactKind, Hash, Scope, TermsRef, Time};
use zs_store::{Event, Store};

pub const OFFERS: &str = "offers";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fetched {
    pub offer: Offer,
    pub fetched: Time,
    pub expires: Time,
    pub terms: TermsRef,
}

impl Fetched {
    pub fn fresh(&self, now: Time) -> bool {
        now < self.expires
    }

    /// Unit price at a quantity: the highest break not above it.
    pub fn unit_price(&self, qty: u64) -> Option<f64> {
        self.offer
            .price_breaks
            .iter()
            .filter(|b| b.quantity <= qty.max(1))
            .max_by_key(|b| b.quantity)
            .map(|b| b.unit_price)
    }
}

pub fn key(connection: &str, sku: &str) -> String {
    format!("{connection}/{sku}")
}

pub fn current(store: &Store, connection: &str, sku: &str) -> Option<Fetched> {
    let mut f: Fetched = serde_json::from_value(store.state(OFFERS, &key(connection, sku))?).ok()?;
    // Offers recorded before the offer itself carried its time.
    if f.offer.fetched_at == Time::default() {
        f.offer.fetched_at = f.fetched;
    }
    store.may_keep([&f.terms]).ok()?;
    Some(f)
}

/// The offer, from the store if still fresh, else fetched live. `force` skips the freshness check. Where
/// the terms forbid storing, every read is live and nothing is written: no history, no snapshot.
pub fn offer(
    store: &Store,
    provider: &mut dyn Provider,
    sku: &str,
    force: bool,
) -> Result<Vec<Fetched>, String> {
    let d = provider.descriptor();
    let now = zs_model::now();
    if !force && let Some(f) = current(store, &d.id, sku).filter(|f| f.fresh(now)) {
        return Ok(vec![f]);
    }
    let offers = provider.offers(sku).map_err(|e| e.to_string())?;
    keep(store, &d, offers)
}

/// Takes in what a connection just answered. It is written down only where the terms allow that.
pub fn keep(store: &Store, d: &Descriptor, offers: Vec<Offer>) -> Result<Vec<Fetched>, String> {
    let now = zs_model::now();
    let keep = d.terms.licence.may_store();
    let mut out = Vec::new();
    let mut events = Vec::new();
    for o in offers {
        let f = Fetched {
            offer: o,
            fetched: now,
            expires: now + Duration::seconds(d.freshness_secs as i64),
            terms: d.terms.reference(),
        };
        if keep {
            events.push(Event::State {
                ns: OFFERS.into(),
                key: key(&d.id, &f.offer.sku),
                value: serde_json::to_value(&f).expect("offer serializes"),
            });
        }
        out.push(f);
    }
    if !events.is_empty() {
        store.append(events).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Every recorded fetch of an offer, oldest first: the history.
pub fn history(store: &Store, connection: &str, sku: &str) -> zs_store::Result<Vec<Fetched>> {
    Ok(store
        .facts()
        .history(OFFERS, &key(connection, sku))?
        .into_iter()
        .filter_map(|(_, value)| serde_json::from_value::<Fetched>(value).ok())
        .filter(|f| store.may_keep([&f.terms]).is_ok())
        .collect())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub created: Time,
    pub offers: Vec<Fetched>,
}

/// Pin the current offers of these SKUs in a snapshot artifact.
pub fn snapshot(store: &Store, connection: &str, skus: &[String]) -> Result<Artifact, String> {
    let offers: Vec<Fetched> = skus
        .iter()
        .filter_map(|s| current(store, connection, s))
        .collect();
    let terms: Vec<TermsRef> = offers
        .iter()
        .map(|o| o.terms.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let snap = Snapshot {
        created: zs_model::now(),
        offers,
    };
    let bytes = serde_json::to_vec_pretty(&snap).map_err(|e| e.to_string())?;
    store
        .put_artifact(
            &bytes,
            Artifact {
                hash: Hash(String::new()),
                kind: ArtifactKind::Report,
                media_type: "application/json".into(),
                subject: None,
                origin: "supply.snapshot@1".into(),
                inputs: vec![],
                terms,
                scope: Scope::Public,
                created: zs_model::now(),
                size: 0,
                labels: vec!["supply-snapshot".into()],
            },
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_connect::PriceBreak;
    use zs_connect::providers::{fake::Fake, terms};

    fn offer(stock: u64) -> Offer {
        let mut o = Offer::new("fake", "S1", "acme", "X");
        o.stock = stock;
        o.currency = "USD".into();
        o.price_breaks = [(1, 0.2), (100, 0.1)]
            .map(|(quantity, unit_price)| PriceBreak { quantity, unit_price })
            .to_vec();
        o
    }

    #[test]
    fn fetch_keeps_lifetime_history_and_snapshot() {
        let s = Store::memory();
        let mut p = Fake::new("fake", terms("x"));
        p.offers.insert("S1".into(), vec![offer(10)]);
        let a = super::offer(&s, &mut p, "S1", false).unwrap();
        assert_eq!(a[0].unit_price(150), Some(0.1));
        p.offers.insert("S1".into(), vec![offer(5)]);
        // Fresh: served from the store, the provider's new stock is not seen.
        assert_eq!(super::offer(&s, &mut p, "S1", false).unwrap()[0].offer.stock, 10);
        assert_eq!(super::offer(&s, &mut p, "S1", true).unwrap()[0].offer.stock, 5);
        let h = history(&s, "fake", "S1").unwrap();
        assert_eq!(h.iter().map(|f| f.offer.stock).collect::<Vec<_>>(), vec![10, 5]);
        let snap = snapshot(&s, "fake", &["S1".into()]).unwrap();
        assert!(snap.labels.contains(&"supply-snapshot".into()));
    }

    #[test]
    fn what_may_not_be_stored_never_reaches_the_log() {
        let s = Store::memory();
        let mut t = terms("digikey");
        t.connection = "fake".into();
        let mut p = Fake::new("fake", t);
        p.offers.insert("S1".into(), vec![offer(10)]);
        let live = super::offer(&s, &mut p, "S1", false).unwrap();
        assert_eq!(live[0].offer.stock, 10);
        assert_eq!(s.head(), 0);
        assert!(current(&s, "fake", "S1").is_none());
        // The second read asks again instead of repeating a kept value.
        p.offers.insert("S1".into(), vec![offer(5)]);
        let live = super::offer(&s, &mut p, "S1", false).unwrap();
        assert_eq!(live[0].offer.stock, 5);
    }

    #[test]
    fn offers_recorded_before_the_new_fields_still_read() {
        let old = serde_json::json!({
            "connection": "jlcpcb", "sku": "C1", "mpn": "X", "manufacturer": "acme", "stock": 3,
            "moq": 1, "currency": "USD", "price_breaks": [], "attributes": []
        });
        let o: Offer = serde_json::from_value(old).unwrap();
        assert_eq!((o.stock, o.order_multiple), (3, None));
        assert_eq!(o.fetched_at, Time::default());
    }
}
