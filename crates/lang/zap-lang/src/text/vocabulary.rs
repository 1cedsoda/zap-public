//! The words of std by key, for what a checked program need not declare: the terms of modules it does not import, and the
//! headlines of diagnostic codes.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use zap_base::world::{MemoryWorld, Root, VPath, World};

use super::terms::keys;
use super::{SOURCE_LANGUAGE, Shown, Texts, fill};
use crate::check;
use crate::project::stdlib::embedded;
use crate::project::{ProjectLinks, ProjectWorld};

/// The tables of std, by language and key.
#[derive(Clone, Debug, Default)]
pub struct Vocabulary {
    tables: BTreeMap<String, BTreeMap<String, String>>,
}

impl Vocabulary {
    /// The vocabulary of the std built in, read once.
    pub fn std() -> &'static Vocabulary {
        static STD: OnceLock<Vocabulary> = OnceLock::new();
        STD.get_or_init(|| Vocabulary::read().unwrap_or_default())
    }

    fn read() -> Option<Vocabulary> {
        let main = ("main.zap".to_owned(), "use std::translations\n".to_owned());
        let world = MemoryWorld::builder().file(main.0, main.1).build().ok()?;
        let world = ProjectWorld::new(world, embedded());
        let root = world
            .resolve(&Root::Project, &VPath::new("main.zap").ok()?)
            .ok()?;
        let checked = check(&world, root, &ProjectLinks::default());
        let mut out = Vocabulary::default();
        for (_, table) in &Texts::new(&checked).tables {
            let entries = table.entries.iter().filter(|(_, e)| !e.quoted);
            out.tables
                .entry(table.language.clone())
                .or_default()
                .extend(entries.map(|(key, e)| (key.clone(), e.text.clone())));
        }
        Some(out)
    }

    /// The entry `key` in `language`, else in English.
    pub fn entry(&self, key: &str, language: &str) -> Option<Shown> {
        [language, SOURCE_LANGUAGE].into_iter().find_map(|l| {
            Some(Shown {
                text: self.tables.get(l)?.get(key)?.clone(),
                language: Some(l.to_owned()),
                translated: l == language,
            })
        })
    }

    /// The entries of `language` whose keys start with `prefix`.
    pub fn starting_with(&self, prefix: &str, language: &str) -> impl Iterator<Item = (&str, &str)> {
        let entries = self.tables.get(language).into_iter().flatten();
        entries
            .filter(move |(key, _)| key.starts_with(prefix))
            .map(|(key, text)| (key.as_str(), text.as_str()))
    }

    /// What `name` of `owner` is called: a `port`, a `field` or a `variant`, as [`Texts::term`] looks it up.
    pub fn member(&self, area: &str, owner: &str, name: &str, language: &str) -> Option<Shown> {
        keys(area, owner, name).into_iter().find_map(|(key, number)| {
            let mut shown = self.entry(&key, language)?;
            let args = number.map(|n| ("n".to_owned(), n)).into_iter().collect();
            shown.text = fill(&shown.text, &args);
            Some(shown)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(shown: Option<Shown>) -> String {
        shown.map(|s| s.text).unwrap_or_default()
    }

    #[test]
    fn std_names_ports_fields_and_codes_in_both_languages() {
        let std = Vocabulary::std();
        assert_eq!(text(std.member("port", "Resistor", "a", "en")), "Terminal A");
        assert_eq!(text(std.member("port", "Rp2040", "gpio12", "en")), "GPIO 12");
        assert_eq!(text(std.member("field", "", "voltage", "en")), "Voltage");
        let chinese = std.member("field", "", "voltage", "zh").expect("a label");
        assert!(chinese.translated && chinese.text != "Voltage", "{chinese:?}");
        assert!(std.entry("field.empty", "zh").is_some_and(|s| s.translated));
        // A language std does not have yet falls back to English and says so.
        assert!(std.entry("type.Resistor", "xx").is_some_and(|s| !s.translated));
        assert_eq!(std.entry("type.Nothing", "en"), None);
    }
}
