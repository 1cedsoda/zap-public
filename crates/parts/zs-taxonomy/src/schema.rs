//! A schema as its owner publishes it: classes, features, allowed values, with version and terms. It is never
//! changed here; what we think it means is in a mapping beside it.

use crate::Error;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use zs_model::TermsRecord;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Number,
    Range,
    /// One of a list, or free text if the list is empty.
    Word,
    Flag,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub feature: String,
    pub form: Form,
    pub unit: Option<String>,
    /// Ids into [`Schema::values`].
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub name: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default)]
    pub slots: Vec<Slot>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    pub id: String,
    pub version: String,
    pub terms: TermsRecord,
    /// Where the files come from and what they hash to, for a schema that is loaded and not committed.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub download: Option<String>,
    #[serde(default)]
    pub classes: BTreeMap<String, Class>,
    /// Id to name.
    #[serde(default)]
    pub features: BTreeMap<String, String>,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub groups: BTreeMap<String, String>,
}

impl Schema {
    /// A schema whose content is in the file itself, or the head of one that is loaded from elsewhere.
    pub fn load(path: &Path) -> Result<Schema, Error> {
        crate::read_toml(path)
    }

    pub fn feature<'a>(&'a self, id: &'a str) -> &'a str {
        self.features.get(id).map_or(id, String::as_str)
    }

    /// Takes classes out of sight. The proof of @taxonomies holds only if nobody looks at the categories set aside
    /// while the traits are written, so every tool goes through this.
    pub fn without(mut self, ids: &BTreeSet<String>) -> Schema {
        self.classes.retain(|id, _| !ids.contains(id));
        self
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAside {
    pub seed: String,
    pub category: Vec<AsideCategory>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AsideCategory {
    pub pool: String,
    pub schema: String,
    pub id: String,
    pub name: String,
    pub group: String,
}

impl SetAside {
    pub fn load() -> Result<SetAside, Error> {
        crate::read_toml(&crate::data_dir().join("set_aside.toml"))
    }

    pub fn of(&self, schema: &str) -> BTreeSet<String> {
        self.category
            .iter()
            .filter(|c| c.schema == schema)
            .map(|c| c.id.clone())
            .collect()
    }
}
