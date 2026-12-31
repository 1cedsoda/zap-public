//! Nexar (Octopart), many distributors in one answer, with an application of the user's own (`zap_distributors::nexar`). Its
//! limit counts the parts of the answers, and the free plan ends at 100 of them, so a question asks for few.

use std::time::Duration;

use zap_distributors::nexar as api;
use zap_solvers::parts::PartId;
use zap_solvers::supply::{Offer, SupplyError, SupplySource, mpn_matches};

use super::service::keyword;
use super::service::{Secret, Service, Token, Transport, offer};

#[cfg(test)]
mod tests;

pub const NAME: &str = "nexar";
pub const KEYS: [&str; 2] = ["NEXAR_CLIENT_ID", "NEXAR_CLIENT_SECRET"];
/// Parts asked for: the number itself is among the first; a family has more.
const EXACT: u32 = 2;
const FAMILY: u32 = 10;

pub struct Nexar<T: Transport> {
    service: Service<T>,
    token: Token,
    /// The parts of all answers, which is what the plan counts.
    parts: usize,
}

impl<T: Transport> std::fmt::Debug for Nexar<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Nexar")
    }
}

impl<T: Transport> Nexar<T> {
    pub fn new(transport: T, client: [Secret; 2]) -> Nexar<T> {
        let [id, secret] = &client;
        Nexar {
            service: Service::new(NAME, transport, Duration::ZERO, &[id, secret]),
            token: Token::new(api::TOKEN, Some(api::SCOPE), client),
            parts: 0,
        }
    }
}

impl<T: Transport> SupplySource for Nexar<T> {
    fn name(&self) -> &str {
        NAME
    }

    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        let bearer = self.token.bearer(&mut self.service)?;
        let wanted = keyword(&part.mpn);
        let limit = if wanted == part.mpn { EXACT } else { FAMILY };
        let json = self.service.ask_json(&api::by_number(wanted, limit, &bearer))?;
        let (found, parts) = api::found(&json).map_err(|refusal| self.service.refused(&refusal))?;
        self.parts += parts;
        let mine = found.into_iter().filter(|l| mpn_matches(&part.mpn, &l.mpn));
        Ok(mine.map(|l| offer(&l.seller.clone(), l)).collect())
    }

    fn notes(&self) -> Vec<String> {
        vec![format!(
            "{NAME}: {} matched parts count against the limit of your plan",
            self.parts
        )]
    }
}
