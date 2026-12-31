//! A provider that several threads may ask, so one slow source holds up nobody else.

use crate::BoxedProvider;
use std::sync::{Arc, Mutex, MutexGuard};
use zs_connect::record::{Offer, Record};
use zs_connect::{Descriptor, ListScope, Provider, Result};
use zs_supply::plan::SharedProvider;

pub struct Connection {
    /// Kept beside the provider: a call that hangs keeps the lock, and what the connection is must be
    /// readable meanwhile.
    descriptor: Descriptor,
    provider: SharedProvider,
}

impl Connection {
    pub(crate) fn shared(&self) -> &SharedProvider {
        &self.provider
    }

    fn lock(&self) -> MutexGuard<'_, BoxedProvider> {
        self.provider.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl From<BoxedProvider> for Connection {
    fn from(provider: BoxedProvider) -> Connection {
        Connection {
            descriptor: provider.descriptor(),
            provider: Arc::new(Mutex::new(provider)),
        }
    }
}

impl Provider for Connection {
    fn descriptor(&self) -> Descriptor {
        self.descriptor.clone()
    }
    fn list(&mut self, scope: &ListScope) -> Result<Vec<Record>> {
        self.lock().list(scope)
    }
    fn fetch(&mut self, key: &str) -> Result<Option<Record>> {
        self.lock().fetch(key)
    }
    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        self.lock().offers(key)
    }
    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        self.lock().offers_for(number)
    }
    fn view(&mut self, key: &str) -> Result<Option<Record>> {
        self.lock().view(key)
    }
    fn document(&mut self, locator: &str) -> Result<Vec<u8>> {
        self.lock().document(locator)
    }
}
