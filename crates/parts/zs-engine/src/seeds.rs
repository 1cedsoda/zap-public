//! Seed scopes for search-shaped connections. The POC seed lives in the repository at
//! `data/seeds/poc.toml` and is compiled in, so the engine needs no checkout at run time; `ZS_SEEDS`
//! names another file of the same shape.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zs_connect::ListScope;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SeedScope {
    #[serde(default)]
    pub per_keyword: usize,
    #[serde(default)]
    pub keywords: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Seeds {
    #[serde(default)]
    pub connections: BTreeMap<String, SeedScope>,
}

pub const POC: &str = include_str!("../../../../parts/data/seeds/poc.toml");

impl Seeds {
    pub fn parse(text: &str) -> Result<Seeds, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// `ZS_SEEDS` if set, else the compiled-in POC seed.
    pub fn load() -> Result<Seeds, String> {
        match std::env::var_os("ZS_SEEDS") {
            Some(p) => Seeds::parse(
                &std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.to_string_lossy()))?,
            ),
            None => Seeds::parse(POC),
        }
    }

    pub fn scope(&self, connection: &str) -> Option<ListScope> {
        let s = self.connections.get(connection)?;
        Some(ListScope {
            keywords: s.keywords.clone(),
            per_keyword: s.per_keyword.max(1),
            ..Default::default()
        })
    }
}
