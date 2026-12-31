//! Mouser through its Search API (`zap_distributors::mouser`).

use super::distributor::{self, Settings, failure, live_only, same_number};
use crate::http::{Https, Request, Transport};
use crate::record::{ListScope, Offer, Record};
use crate::{Capability, Descriptor, Latency, Provider, Result};
use zap_distributors::Listing;
use zap_distributors::mouser as api;
use zs_schema::MOUSER;

pub const ID: &str = "mouser";

pub struct Config {
    key: String,
}

impl Config {
    pub fn read(s: Settings) -> Option<Config> {
        Some(Config {
            key: s("MOUSER_API_KEY")?,
        })
    }
}

pub struct Mouser<T: Transport = Https> {
    pub transport: T,
    config: Config,
}

impl<T: Transport> Mouser<T> {
    pub fn new(config: Config, transport: T) -> Mouser<T> {
        Mouser { transport, config }
    }

    fn ask(&mut self, request: &Request) -> Result<Vec<Listing>> {
        let key = &self.config.key;
        let json = distributor::json(&mut self.transport, ID, request, key)?;
        // Mouser reports a bad key or a spent quota inside a 200 answer.
        api::found(&json).map_err(|r| failure(ID, r.message.replace(key, "[key]")))
    }

    fn by_sku(&mut self, sku: &str) -> Result<Vec<Listing>> {
        // `|` separates several numbers in this field.
        if sku.contains('|') {
            return Ok(vec![]);
        }
        let mut found = self.ask(&api::by_numbers(&[sku], &self.config.key))?;
        found.retain(|l| l.sku.eq_ignore_ascii_case(sku));
        Ok(found)
    }
}

impl<T: Transport> Provider for Mouser<T> {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: "Mouser".into(),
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
        Ok(found.first().map(|l| distributor::record(ID, &MOUSER, &l.sku, l)))
    }

    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        let found = self.by_sku(key)?;
        Ok(found.iter().map(|l| distributor::offer(ID, l)).collect())
    }

    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        // The part number method is documented for Mouser's own numbers only, hence the keyword search.
        let found = self.ask(&api::by_text(number, &self.config.key))?;
        Ok(found
            .iter()
            .filter(|l| api::is_sold(l) && same_number(&l.mpn, number))
            .map(|l| distributor::offer(ID, l))
            .collect())
    }
}
