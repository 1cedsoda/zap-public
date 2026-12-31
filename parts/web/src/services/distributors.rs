//! Distributors whose terms allow showing offers to their own customer only: never stored, never on a page
//! a guest can open (`zs_model::Obligation::NoStore`). Each user brings their own key.

use std::collections::HashMap;
use std::time::Duration;

use serde::Serialize;
use zs_connect::Provider;
use zs_connect::providers::distributor::configured;
use zs_connect::providers::element14;

/// How long one distributor may take before its line says so.
pub const PATIENCE: Duration = Duration::from_secs(8);

/// Settings of a connection by the name `zs-connect` reads them under.
pub type Settings = HashMap<String, String>;

#[derive(Debug, Serialize)]
pub struct Distributor {
    pub id: &'static str,
    pub name: &'static str,
    /// Where a customer gets a key.
    pub keys_at: &'static str,
    pub fields: &'static [Field],
}

#[derive(Debug, Serialize)]
pub struct Field {
    /// Name in the form.
    pub name: &'static str,
    #[serde(skip)]
    pub setting: &'static str,
    pub label: &'static str,
    pub required: bool,
    pub secret: bool,
    /// What is used when the field stays empty.
    pub default: Option<&'static str>,
}

const fn secret(name: &'static str, setting: &'static str, label: &'static str) -> Field {
    Field {
        name,
        setting,
        label,
        required: true,
        secret: true,
        default: None,
    }
}

const fn choice(name: &'static str, setting: &'static str, label: &'static str, default: &'static str) -> Field {
    Field {
        name,
        setting,
        label,
        required: false,
        secret: false,
        default: Some(default),
    }
}

pub const ACCOUNTS: [Distributor; 3] = [
    Distributor {
        id: "digikey",
        name: "DigiKey",
        keys_at: "https://developer.digikey.com",
        fields: &[
            secret("client_id", "DIGIKEY_CLIENT_ID", "Client ID"),
            secret("client_secret", "DIGIKEY_CLIENT_SECRET", "Client secret"),
            choice("site", "DIGIKEY_SITE", "Country of the shop", "US"),
            choice("currency", "DIGIKEY_CURRENCY", "Currency", "USD"),
        ],
    },
    Distributor {
        id: "mouser",
        name: "Mouser",
        keys_at: "https://www.mouser.com/api-hub/",
        fields: &[secret("api_key", "MOUSER_API_KEY", "API key")],
    },
    Distributor {
        id: "element14",
        name: "Farnell / element14",
        keys_at: "https://partner.element14.com",
        fields: &[
            secret("api_key", "ELEMENT14_API_KEY", "API key"),
            choice("store", "ELEMENT14_STORE", "Shop", "uk.farnell.com"),
        ],
    },
];

pub fn distributor(id: &str) -> Option<&'static Distributor> {
    const { &ACCOUNTS }.iter().find(|account| account.id == id)
}

/// The shops of element14 whose currency is known; its API does not state one.
pub fn shops() -> Vec<&'static str> {
    element14::shops().collect()
}

/// The connection these settings make, if they are complete.
pub fn connection(settings: &Settings) -> Option<Box<dyn Provider + Send + Sync>> {
    configured(&|name| settings.get(name).cloned(), PATIENCE).pop()
}
