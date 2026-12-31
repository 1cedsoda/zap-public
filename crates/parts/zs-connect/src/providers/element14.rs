//! Farnell, Newark and element14 through the Product Search API (`zap_distributors::element14`). One store per connection;
//! the store decides the currency.

use super::distributor::{self, Settings, failure, live_only, same_number};
use crate::http::{Https, Request, Transport};
use crate::record::{ListScope, Offer, Record, Tax};
use crate::{Capability, Descriptor, Latency, Provider, Result};
use zap_distributors::Listing;
use zap_distributors::element14::{self as api, Store};
use zs_schema::ELEMENT14;

pub const ID: &str = "element14";

/// The shops whose currency is known, by the host that names them.
pub fn shops() -> impl Iterator<Item = &'static str> {
    api::STORES.iter().map(|(shop, _)| *shop)
}

pub struct Config {
    key: String,
    store: Store,
}

impl Config {
    pub fn read(s: Settings) -> Option<Config> {
        Some(Config {
            key: s("ELEMENT14_API_KEY")?,
            store: Store::of(s("ELEMENT14_STORE"), s("ELEMENT14_CURRENCY"))?,
        })
    }
}

pub struct Element14<T: Transport = Https> {
    pub transport: T,
    config: Config,
}

fn offer(l: &Listing) -> Offer {
    Offer {
        // The price with tax is a field of its own (`costIncTax`).
        tax: Tax::Excluded,
        ..distributor::offer(ID, l)
    }
}

impl<T: Transport> Element14<T> {
    pub fn new(config: Config, transport: T) -> Element14<T> {
        Element14 { transport, config }
    }

    fn ask(&mut self, request: &Request) -> Result<Vec<Listing>> {
        let json = distributor::json(&mut self.transport, ID, request, &self.config.key)?;
        api::found(&json, &self.config.store).map_err(|r| failure(ID, r.message))
    }

    fn by_sku(&mut self, sku: &str) -> Result<Vec<Listing>> {
        let mut found = self.ask(&api::by_code(sku, &self.config.store, &self.config.key))?;
        found.retain(|l| l.sku == sku);
        Ok(found)
    }
}

impl<T: Transport> Provider for Element14<T> {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: format!("Farnell / element14 ({})", self.config.store.name),
            capabilities: vec![Capability::Offers],
            trust: 0.8,
            latency: Latency::Online,
            freshness_secs: 3600,
            terms: super::terms(ID),
            upstream_of_all: None,
        }
    }

    fn list(&mut self, _: &ListScope) -> Result<Vec<Record>> {
        live_only(ID, "list")
    }

    fn view(&mut self, key: &str) -> Result<Option<Record>> {
        let found = self.by_sku(key)?;
        Ok(found
            .first()
            .map(|l| distributor::record(ID, &ELEMENT14, &l.sku, l)))
    }

    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        Ok(self.by_sku(key)?.iter().map(offer).collect())
    }

    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        let request = api::by_number(number, &self.config.store, &self.config.key);
        let found = self.ask(&request)?;
        Ok(found
            .iter()
            .filter(|l| same_number(&l.mpn, number))
            .map(offer)
            .collect())
    }
}
