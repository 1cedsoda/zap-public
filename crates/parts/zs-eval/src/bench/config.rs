//! `data/eval/methods.toml`: methods, models and where to reach them.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub scope: BTreeMap<String, Vec<Section>>,
    pub endpoint: BTreeMap<String, Endpoint>,
    pub model: BTreeMap<String, Model>,
    pub method: BTreeMap<String, Method>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Pins,
    Dimensions,
    LandPattern,
    Ratings,
    Ordering,
    Table,
    Codes,
    Contacts,
    Mechanical,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub base: String,
    pub key: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub family: String,
    #[allow(dead_code)]
    pub version: String,
    pub endpoint: String,
    /// Whether it takes a JSON schema; else the shape is described in the prompt.
    pub schema: bool,
    pub max_output: u64,
    pub effort: Option<String>,
    pub temperature: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderKind {
    Text,
    Images,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractorKind {
    Heuristics,
    Model,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    Fallback,
    Agree,
    Check,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageIndex {
    Index,
    Thumbnails,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pages {
    pub by: PageIndex,
    pub prompt: String,
    pub dpi: Option<u32>,
    pub all_up_to: usize,
    pub max: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Method {
    pub title: String,
    pub reader: Option<ReaderKind>,
    pub extractor: Option<ExtractorKind>,
    pub model: Option<String>,
    pub prompt: Option<String>,
    pub dpi: Option<u32>,
    pub pages: Option<Pages>,
    pub combine: Option<Combine>,
    #[serde(default)]
    pub of: Vec<String>,
}

impl Config {
    pub fn load(root: &Path) -> Result<Config, String> {
        let c: Config = crate::truth::toml_file(&root.join("data/eval/methods.toml"))?;
        c.check()?;
        Ok(c)
    }

    fn check(&self) -> Result<(), String> {
        for (name, m) in &self.model {
            if !self.endpoint.contains_key(&m.endpoint) {
                return Err(format!("model {name}: no endpoint {}", m.endpoint));
            }
        }
        for (name, m) in &self.method {
            let single = m.reader.is_some() && m.extractor.is_some() && m.of.is_empty();
            let parts = match m.combine {
                None => 0,
                Some(Combine::Check) => 1,
                Some(_) => 2,
            };
            if m.combine.is_some() && m.of.len() != parts || m.combine.is_none() && !single {
                return Err(format!("method {name}: neither single nor a combination"));
            }
            for o in &m.of {
                // One level: a combination of combinations has no name in the plan.
                if self.method.get(o).is_none_or(|x| x.combine.is_some()) {
                    return Err(format!("method {name}: {o} is no single method"));
                }
            }
            if m.extractor == Some(ExtractorKind::Model) {
                let known = m.model.as_ref().is_some_and(|x| self.model.contains_key(x));
                if !known || m.prompt.is_none() {
                    return Err(format!("method {name}: needs a known model and a prompt"));
                }
            }
        }
        Ok(())
    }

    /// Another round of the prompts: `extract-2.md` is round 2 of `extract.md`. A prompt without such a round
    /// takes the last one before it.
    pub fn prompts(&mut self, round: u32, there: impl Fn(&str) -> bool) {
        let turn = |p: &mut String| {
            let stem = p.trim_end_matches(".md");
            let base = stem
                .rsplit_once('-')
                .filter(|(_, n)| n.bytes().all(|b| b.is_ascii_digit()))
                .map_or(stem, |(b, _)| b);
            let name = |n: u32| match n {
                1 => format!("{base}.md"),
                n => format!("{base}-{n}.md"),
            };
            // Not every prompt changes in every round: the last one up to it.
            if let Some(other) = (1..=round).rev().map(name).find(|n| there(n)) {
                *p = other;
            }
        };
        for m in self.method.values_mut() {
            let pages = m.pages.as_mut().map(|p| &mut p.prompt);
            m.prompt.as_mut().into_iter().chain(pages).for_each(turn);
        }
    }
    pub fn method(&self, name: &str) -> Result<&Method, String> {
        self.method
            .get(name)
            .ok_or_else(|| format!("methods.toml has no method {name}"))
    }

    /// The model a method runs with, `chosen` before its own; `None` when it uses no model.
    pub fn model_of(&self, name: &str, chosen: Option<&str>) -> Result<Option<String>, String> {
        let m = self.method(name)?;
        for o in &m.of {
            if let Some(x) = self.model_of(o, chosen)? {
                return Ok(Some(x));
            }
        }
        let Some(own) = &m.model else { return Ok(None) };
        let model = chosen.unwrap_or(own);
        if !self.model.contains_key(model) {
            return Err(format!("methods.toml has no model {model}"));
        }
        Ok(Some(model.to_owned()))
    }
}
