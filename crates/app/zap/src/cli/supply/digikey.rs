//! DigiKey's Product Information API with an application of the user's own (`zap_distributors::digikey`). Prices are those of
//! the site for the United States in US dollars, without what an account is granted. A search and not a number is asked for,
//! because a part may be a family with open letters.

use std::time::Duration;

use zap_distributors::digikey::{self as api, Locale};
use zap_solvers::parts::PartId;
use zap_solvers::supply::{Offer, SupplyError, SupplySource, mpn_matches};

use super::service::keyword;
use super::service::{Secret, Service, Token, Transport, offer};

#[cfg(test)]
mod tests;

pub const NAME: &str = "digikey";
pub const KEYS: [&str; 2] = ["DIGIKEY_CLIENT_ID", "DIGIKEY_CLIENT_SECRET"];
/// A family has fewer numbers than this many pages hold.
const MAX_PAGES: u64 = 3;
/// DigiKey allows 120 requests a minute (and 1000 a day).
const PACE: Duration = Duration::from_millis(500);

pub struct DigiKey<T: Transport> {
    service: Service<T>,
    id: Secret,
    token: Token,
}

impl<T: Transport> std::fmt::Debug for DigiKey<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DigiKey")
    }
}

impl<T: Transport> DigiKey<T> {
    pub fn new(transport: T, client: [Secret; 2]) -> DigiKey<T> {
        let [id, secret] = &client;
        DigiKey {
            service: Service::new(NAME, transport, PACE, &[id, secret]),
            id: id.clone(),
            token: Token::new(api::TOKEN, None, client),
        }
    }
}

impl<T: Transport> SupplySource for DigiKey<T> {
    fn name(&self) -> &str {
        NAME
    }

    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        let mut offers: Vec<Offer> = Vec::new();
        for page in 0..MAX_PAGES {
            let bearer = self.token.bearer(&mut self.service)?;
            let wanted = keyword(&part.mpn);
            let request = api::search(wanted, page, &bearer, self.id.reveal(), &Locale::default());
            let (found, count) = api::found(&self.service.ask_json(&request)?);
            for listing in found {
                let is_new = !offers.iter().any(|o| o.sku == listing.sku);
                if is_new && mpn_matches(&part.mpn, &listing.mpn) {
                    let packing = listing.packaging.first().cloned();
                    let mut offer = offer("DigiKey", listing);
                    offer
                        .attributes
                        .extend(packing.map(|p| ("digikey.packaging".to_owned(), p)));
                    offers.push(offer);
                }
            }
            if count <= (page + 1) * api::PAGE {
                break;
            }
        }
        Ok(offers)
    }

    fn notes(&self) -> Vec<String> {
        let mut out: Vec<String> = self.service.quota().into_iter().collect();
        out.push(format!(
            "{NAME}: its API agreement (https://developer.digikey.com/api-user-agreement) forbids a database of its data and \
             passing the data on"
        ));
        out
    }
}
