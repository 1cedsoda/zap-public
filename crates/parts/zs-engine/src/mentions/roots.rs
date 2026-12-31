//! Whether two datasheets are two witnesses. A file, its reprint by a distributor, its next print and its
//! translation all carry the same ordering table, so they are one.

use crate::Engine;
use crate::mentions::NamedBy;
use crate::rules::document_id;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher};
use std::sync::Arc;
use zs_derive::{Goal, Reader};
use zs_extract::PageText;
use zs_extract::facts::DocumentFacts;
use zs_model::{ArtifactKind as K, Hash};

/// Words in a row that make one mark of a text.
const RUN: usize = 5;
/// With fewer marks (a scan, a drawing) nothing can be said about where a text comes from.
const READABLE: usize = 40;
/// Share of the shorter text found in the other one above which one is taken for a copy.
const COPIED: f64 = 0.5;

#[derive(Clone)]
pub(super) struct Document {
    hash: Hash,
    text: Arc<Marks>,
    facts: DocumentFacts,
}

/// What a text is recognised by.
type Marks = HashSet<u64>;

/// Marks by the page text they are of, for this process. Taking a text apart is most of the work of comparing
/// two datasheets, and a popular number compares the same ones for every datasheet that names it.
pub(crate) type Read = RefCell<HashMap<Hash, (Arc<Marks>, DocumentFacts)>>;

/// Datasheets remembered at most, some 200 KB each.
const REMEMBERED: usize = 1000;

impl Document {
    pub fn read(e: &Engine, p: &Reader, named: &NamedBy) -> Option<Document> {
        let answer = p.cached(&Goal::new(named.part.clone(), K::PageText))?;
        let pages = answer.artifact()?;
        if let Some((marks, facts)) = e.mentions.read.borrow().get(pages) {
            return Some(Document {
                hash: named.document.clone(),
                text: marks.clone(),
                facts: facts.clone(),
            });
        }
        let text: PageText = serde_json::from_slice(&e.store.read_artifact(pages).ok()?).ok()?;
        let known = p
            .cached(&Goal::new(document_id(&named.document), K::DocumentFacts))
            .and_then(|a| e.store.read_artifact(a.artifact()?).ok())
            .and_then(|b| serde_json::from_slice(&b).ok());
        // Read here if no rule has: asking for the artifact would leave a cache that depends on the order
        // in which the numbers were confirmed.
        let facts = known.or_else(|| {
            let pdf = e.store.read_artifact(&named.document).ok()?;
            (e.config.document_facts)(&pdf).ok()
        });
        let (marks, facts) = (Arc::new(marks(&text)), facts.unwrap_or_default());
        let mut read = e.mentions.read.borrow_mut();
        if read.len() >= REMEMBERED {
            read.clear();
        }
        read.insert(pages.clone(), (marks.clone(), facts.clone()));
        Some(Document {
            hash: named.document.clone(),
            text: marks,
            facts,
        })
    }

    pub fn independent_of(&self, other: &Document) -> bool {
        if self.hash == other.hash
            || self.text.len().min(other.text.len()) < READABLE
            || self.shared(other) >= COPIED
        {
            return false;
        }
        let value =
            |f: &Option<zs_extract::facts::DocumentFact>| f.as_ref().map(|f| f.value.trim().to_lowercase());
        let (a, b) = (&self.facts, &other.facts);
        let same_print = value(&a.revision).is_some()
            && value(&a.revision) == value(&b.revision)
            && value(&a.date) == value(&b.date);
        // Two languages share no words, so their texts cannot show that one translates the other.
        let translated = match (value(&a.language), value(&b.language)) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        };
        !same_print && !translated
    }

    fn shared(&self, other: &Document) -> f64 {
        let shorter = self.text.len().min(other.text.len()).max(1);
        self.text.intersection(&other.text).count() as f64 / shorter as f64
    }
}

fn marks(text: &PageText) -> HashSet<u64> {
    let words: Vec<String> = text
        .pages
        .iter()
        .flat_map(|p| &p.lines)
        .flat_map(|l| l.text.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    // Compared within this process only, so the marks need no stable hash.
    let mark = |w: &[String]| {
        let mut h = DefaultHasher::new();
        w.hash(&mut h);
        h.finish()
    };
    words.windows(RUN).map(mark).collect()
}
