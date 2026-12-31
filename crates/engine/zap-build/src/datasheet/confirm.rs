//! What people confirmed of a draft: `datasheets/<module>/<Component>.toml` in the project, one entry for each fact, with
//! the words of the statement they saw, the PDF they saw it in, who and when. An entry holds for exactly that: a value that
//! was changed since, another page or another edition of the PDF is a fact nobody has confirmed.

use serde::{Deserialize, Serialize};
use zap_base::world::Date;

use super::facts::{Draft, Fact};

/// The directory of the records in a project.
pub const DATASHEET_DIR: &str = "datasheets";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The statement as it was ([`Fact::text`]).
    pub fact: String,
    /// The SHA-256 of the PDF.
    pub datasheet: String,
    pub by: String,
    /// `YYYY-MM-DD`.
    pub on: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmations {
    #[serde(default)]
    pub confirmed: Vec<Entry>,
}

/// The record of the component `name` in the file `source` (`src/parts/ldo.zap`).
pub fn record(source: &str, name: &str) -> String {
    let module = source.strip_prefix("src/").unwrap_or(source);
    let module = module.strip_suffix(".zap").unwrap_or(module);
    format!("{DATASHEET_DIR}/{module}/{name}.toml")
}

impl Confirmations {
    /// # Errors
    /// Why the text is no record.
    pub fn from_toml(text: &str) -> Result<Confirmations, String> {
        toml::from_str(text).map_err(|e| e.message().to_owned())
    }

    pub fn to_toml(&self) -> String {
        let head = "# What a person has compared with the datasheet. `zap datasheet confirm` writes it.\n\n";
        let body = toml::to_string(self).unwrap_or_default();
        format!("{head}{body}")
    }

    /// Who confirmed `fact` of `draft`.
    pub fn of(&self, draft: &Draft, fact: &Fact) -> Option<&Entry> {
        let is_it = |e: &&Entry| {
            e.fact == fact.text
                && !draft.hash.is_empty()
                && e.datasheet == draft.hash
                && !e.by.trim().is_empty()
                && Date::parse(&e.on).is_ok()
        };
        self.confirmed.iter().find(is_it)
    }

    /// The facts of `draft` that nobody has confirmed.
    pub fn open<'d>(&self, draft: &'d Draft) -> Vec<&'d Fact> {
        let facts = draft.facts.iter();
        facts.filter(|fact| self.of(draft, fact).is_none()).collect()
    }

    /// Adds `fact` of `draft`, and drops what stands for no fact of it any more.
    pub fn add(&mut self, draft: &Draft, fact: &Fact, by: &str, on: Date) {
        self.confirmed
            .retain(|e| e.fact != fact.text && draft.facts.iter().any(|f| f.text == e.fact));
        self.confirmed.push(Entry {
            fact: fact.text.clone(),
            datasheet: draft.hash.clone(),
            by: by.to_owned(),
            on: on.to_string(),
        });
    }
}
