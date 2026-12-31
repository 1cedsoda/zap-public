//! DigiKey through Product Information v4 (`zap_distributors::digikey`). Offers come from `ProductPricing`, which answers a
//! manufacturer part number with every maker that uses it; parameters come from `ProductDetails`.

use super::distributor::{self, Settings, failure, live_only, same_number};
use crate::http::{Https, Request, Transport};
use crate::record::{ListScope, Offer, Record};
use crate::{Capability, Descriptor, Latency, Provider, Result};
use std::time::{Duration, Instant};
use zap_distributors::digikey::{self as api, Locale};
use zs_schema::DIGIKEY;

pub const ID: &str = "digikey";

pub struct Config {
    client_id: String,
    client_secret: String,
    locale: Locale,
}

impl Config {
    pub fn read(s: Settings) -> Option<Config> {
        let usual = Locale::default();
        Some(Config {
            client_id: s("DIGIKEY_CLIENT_ID")?,
            client_secret: s("DIGIKEY_CLIENT_SECRET")?,
            locale: Locale {
                site: s("DIGIKEY_SITE").unwrap_or(usual.site),
                language: s("DIGIKEY_LANGUAGE").unwrap_or(usual.language),
                currency: s("DIGIKEY_CURRENCY").unwrap_or(usual.currency),
                account: s("DIGIKEY_ACCOUNT_ID"),
            },
        })
    }
}

pub struct DigiKey<T: Transport = Https> {
    pub transport: T,
    config: Config,
    token: Option<(String, Instant)>,
}

impl<T: Transport> DigiKey<T> {
    pub fn new(config: Config, transport: T) -> DigiKey<T> {
        DigiKey {
            transport,
            config,
            token: None,
        }
    }

    fn token(&mut self) -> Result<String> {
        if let Some((t, until)) = &self.token
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let (id, secret) = (&self.config.client_id, &self.config.client_secret);
        let request = zap_distributors::token_request(api::TOKEN, id, secret, None);
        let json = distributor::json(&mut self.transport, ID, &request, secret)?;
        let (token, life) = zap_distributors::token(&json)
            .ok_or_else(|| failure(ID, "the token answer has no access token"))?;
        // Renewed early, so a token does not run out between the check and the call.
        let life = Duration::from_secs(life.saturating_sub(30));
        self.token = Some((token.clone(), Instant::now() + life));
        Ok(token)
    }

    fn ask(
        &mut self,
        request: impl Fn(&str, &str, &str, &Locale) -> Request,
        number: &str,
    ) -> Result<serde_json::Value> {
        let token = self.token()?;
        let bearer = format!("Bearer {token}");
        let request = request(number, &bearer, &self.config.client_id, &self.config.locale);
        distributor::json(&mut self.transport, ID, &request, &token)
    }

    fn pricing(&mut self, number: &str) -> Result<Vec<Offer>> {
        let json = self.ask(api::prices, number)?;
        let found = api::priced(&json, &self.config.locale).map_err(|r| failure(ID, r.message))?;
        Ok(found.iter().map(|l| distributor::offer(ID, l)).collect())
    }
}

impl<T: Transport> Provider for DigiKey<T> {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: "DigiKey".into(),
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
        let json = self.ask(api::details, key)?;
        Ok(api::detailed(&json).map(|l| distributor::record(ID, &DIGIKEY, key, &l)))
    }

    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        let mut o = self.pricing(key)?;
        o.retain(|o| o.sku.eq_ignore_ascii_case(key));
        Ok(o)
    }

    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        // The endpoint also matches partial numbers.
        let mut o = self.pricing(number)?;
        o.retain(|o| same_number(&o.mpn, number));
        Ok(o)
    }
}
