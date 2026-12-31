//! The test kit's fourth source: records given in code, any terms, any capabilities. It is how a test
//! proves that adding a source needs nothing but a provider and a terms record.

use crate::record::{ListScope, Offer, Record};
use crate::{Capability, Descriptor, Latency, Provider, Result};
use std::collections::HashMap;
use zs_model::TermsRecord;

pub struct Fake {
    pub id: String,
    pub records: Vec<Record>,
    pub offers: HashMap<String, Vec<Offer>>,
    pub documents: HashMap<String, Vec<u8>>,
    pub terms: TermsRecord,
    pub upstream_of_all: Option<String>,
}

impl Fake {
    pub fn new(id: &str, terms: TermsRecord) -> Fake {
        Fake {
            id: id.into(),
            records: vec![],
            offers: HashMap::new(),
            documents: HashMap::new(),
            terms,
            upstream_of_all: None,
        }
    }
}

impl Provider for Fake {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: self.id.clone(),
            name: format!("fake {}", self.id),
            capabilities: vec![
                Capability::List,
                Capability::Fetch,
                Capability::Offers,
                Capability::Documents,
            ],
            trust: 0.5,
            latency: Latency::Offline,
            freshness_secs: 3600,
            terms: self.terms.clone(),
            upstream_of_all: self.upstream_of_all.clone(),
        }
    }

    fn list(&mut self, _scope: &ListScope) -> Result<Vec<Record>> {
        Ok(self.records.clone())
    }

    fn fetch(&mut self, key: &str) -> Result<Option<Record>> {
        Ok(self.records.iter().find(|r| r.key == key).cloned())
    }

    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        Ok(self.offers.get(key).cloned().unwrap_or_default())
    }

    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        let mut out: Vec<Offer> = self
            .offers
            .values()
            .flatten()
            .filter(|o| zs_identity::mpn(&o.mpn) == zs_identity::mpn(number))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.sku.cmp(&b.sku));
        Ok(out)
    }

    fn document(&mut self, locator: &str) -> Result<Vec<u8>> {
        self.documents
            .get(locator)
            .cloned()
            .ok_or_else(|| crate::ConnectError::Source {
                connection: self.id.clone(),
                detail: format!("no document {locator}"),
            })
    }
}
