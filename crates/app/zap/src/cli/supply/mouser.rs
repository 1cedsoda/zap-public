//! Mouser's Search API with the user's key (`zap_distributors::mouser`). The currency is that of the user's account.

use std::collections::BTreeMap;
use std::time::Duration;

use zap_distributors::mouser::{self as api, BATCH, MOST, is_exact, is_sold};
use zap_distributors::{Listing, Request};
use zap_solvers::parts::PartId;
use zap_solvers::supply::{Offer, SupplyError, SupplySource, mpn_matches};

use super::service::keyword;
use super::service::{Secret, Service, Transport, Waiting, offer};

#[cfg(test)]
mod tests;

pub const NAME: &str = "mouser";
pub const KEYS: [&str; 1] = ["MOUSER_API_KEY"];
/// Mouser allows 30 requests a minute (and 1000 a day).
const PACE: Duration = Duration::from_secs(2);

pub struct Mouser<T: Transport> {
    service: Service<T>,
    key: Secret,
    waiting: Waiting,
    /// What the answer to a number has.
    answers: BTreeMap<String, Vec<Listing>>,
}

impl<T: Transport> std::fmt::Debug for Mouser<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Mouser")
    }
}

impl<T: Transport> Mouser<T> {
    pub fn new(transport: T, [key]: [Secret; 1]) -> Mouser<T> {
        Mouser {
            service: Service::new(NAME, transport, PACE, &[&key]),
            key,
            waiting: Waiting::default(),
            answers: BTreeMap::new(),
        }
    }

    fn ask(&mut self, request: &Request) -> Result<Vec<Listing>, SupplyError> {
        let json = self.service.ask_json(request)?;
        api::found(&json).map_err(|refusal| self.service.refused(&refusal))
    }

    fn by_numbers(&mut self, numbers: &[String]) -> Result<Vec<Listing>, SupplyError> {
        let numbers: Vec<&str> = numbers.iter().map(String::as_str).collect();
        self.ask(&api::by_numbers(&numbers, self.key.reveal()))
    }
}

impl<T: Transport> SupplySource for Mouser<T> {
    fn name(&self) -> &str {
        NAME
    }

    fn expect(&mut self, parts: &[&PartId]) {
        let numbers = parts.iter().map(|p| p.mpn.clone());
        self.waiting.add(numbers.filter(|mpn| is_exact(mpn)));
    }

    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        let mpn = &part.mpn;
        if !self.answers.contains_key(mpn) {
            if is_exact(mpn) {
                let numbers = self.waiting.take_with([mpn.clone()], BATCH);
                let found = self.by_numbers(&numbers)?;
                // A full answer may lack parts of the later numbers; each of those is asked for by itself.
                let is_cut = found.len() >= MOST && numbers.len() > 1;
                if is_cut {
                    self.waiting.add(numbers.iter().filter(|n| *n != mpn).cloned());
                    let found = self.by_numbers(std::slice::from_ref(mpn))?;
                    self.answers.insert(mpn.clone(), found);
                } else {
                    for number in numbers {
                        self.answers.insert(number, found.clone());
                    }
                }
            } else {
                let found = self.ask(&api::by_text(keyword(mpn), self.key.reveal()))?;
                self.answers.insert(mpn.clone(), found);
            }
        }
        let found = self.answers.get(mpn).map_or(&[][..], Vec::as_slice);
        Ok(found
            .iter()
            .filter(|listing| is_sold(listing) && mpn_matches(mpn, &listing.mpn))
            .map(|listing| offer("Mouser", listing.clone()))
            .collect())
    }

    fn notes(&self) -> Vec<String> {
        let mut out: Vec<String> = self.service.quota().into_iter().collect();
        out.push(format!(
            "{NAME}: its API terms (https://www.mouser.com/en/apiterms/) restrict storing its data"
        ));
        out
    }
}
