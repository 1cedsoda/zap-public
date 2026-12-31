//! Farnell, Newark and element14 with the user's key (`zap_distributors::element14`): one store, by default the British one.

use std::time::Duration;

use zap_distributors::element14::{self as api, Store};
use zap_solvers::parts::PartId;
use zap_solvers::supply::{Offer, SupplyError, SupplySource, mpn_matches};

use super::service::keyword;
use super::service::{Secret, Service, Transport, offer};
use crate::cli::error::CliError;

#[cfg(test)]
mod tests;

pub const NAME: &str = "element14";
pub const KEYS: [&str; 1] = ["ELEMENT14_API_KEY"];
const STORE: &str = "ELEMENT14_STORE";
const CURRENCY: &str = "ELEMENT14_CURRENCY";
/// A courtesy: nobody has looked up how many requests it allows.
const PACE: Duration = Duration::from_millis(500);

pub struct Element14<T: Transport> {
    service: Service<T>,
    key: Secret,
    store: Store,
}

impl<T: Transport> std::fmt::Debug for Element14<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Element14")
    }
}

/// The store that the environment names.
pub fn store(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Store, CliError> {
    let stated = |name: &str| {
        lookup(name)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    // A store of unknown currency would misprice every part.
    Store::of(stated(STORE), stated(CURRENCY))
        .ok_or_else(|| CliError::supply_key(NAME.to_owned(), CURRENCY.to_owned()))
}

impl<T: Transport> Element14<T> {
    pub fn new(transport: T, [key]: [Secret; 1], store: Store) -> Element14<T> {
        Element14 {
            service: Service::new(NAME, transport, PACE, &[&key]),
            key,
            store,
        }
    }
}

impl<T: Transport> SupplySource for Element14<T> {
    fn name(&self) -> &str {
        NAME
    }

    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        let wanted = keyword(&part.mpn);
        let request = match wanted == part.mpn {
            true => api::by_number(wanted, &self.store, self.key.reveal()),
            false => api::by_text(wanted, &self.store, self.key.reveal()),
        };
        let json = self.service.ask_json(&request)?;
        let found = api::found(&json, &self.store).map_err(|refusal| self.service.refused(&refusal))?;
        let mine = found.into_iter().filter(|l| mpn_matches(&part.mpn, &l.mpn));
        Ok(mine.map(|l| offer(self.store.seller(), l)).collect())
    }

    fn notes(&self) -> Vec<String> {
        let mut out: Vec<String> = self.service.quota().into_iter().collect();
        out.push(format!(
            "{NAME}: prices of {} in {}; its API terms (https://partner.element14.com) restrict storing its data",
            self.store.name, self.store.currency
        ));
        out
    }
}
