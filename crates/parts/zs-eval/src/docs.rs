//! The document cache: PDFs by content hash, their page text and OCR, and the committed manifest that
//! says which documents belong to the sets. The PDFs are the manufacturers' and stay out of the repo.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use zs_extract::facts::{DocumentFacts, FACTS_VERSION, document_facts, metadata};
use zs_extract::{PAGES_VERSION, Page, PageText};
use zs_model::Hash;

/// A line of `data/eval/documents.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub sha256: String,
    pub url: String,
    pub manufacturer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    pub pages: usize,
    /// The part whose labels it is measured against: `gold:<MPN>` or the library entry's id.
    pub part: String,
}

pub fn read_lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", path.display())))
        .collect()
}

pub fn write_lines<T: Serialize>(path: &Path, rows: &[T]) -> Result<(), String> {
    let mut out = String::new();
    for r in rows {
        out.push_str(&serde_json::to_string(r).map_err(|e| e.to_string())?);
        out.push('\n');
    }
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}

/// `~/.cache/zapsourcing`, or `ZS_EVAL_CACHE`.
pub fn cache_root() -> PathBuf {
    if let Ok(d) = std::env::var("ZS_EVAL_CACHE") {
        return PathBuf::from(d);
    }
    std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|_| PathBuf::from(".cache"))
        .join("zapsourcing")
}

pub struct Cache {
    root: PathBuf,
    /// Documents that lie elsewhere and are only read, by hash.
    sources: HashMap<String, PathBuf>,
}

impl Cache {
    pub fn new(root: PathBuf) -> Cache {
        Cache {
            root,
            sources: HashMap::new(),
        }
    }

    pub fn pdf_path(&self, sha: &str) -> PathBuf {
        self.root.join("datasheets").join(format!("{sha}.pdf"))
    }

    pub fn add_source(&mut self, sha: &str, path: &Path) {
        self.sources.insert(sha.to_owned(), path.to_owned());
    }

    /// Where the resumable log of download attempts lives.
    pub fn attempts(&self) -> PathBuf {
        self.root.join("eval").join("attempts.jsonl")
    }

    pub fn exists(&self) -> bool {
        self.root.join("datasheets").is_dir()
    }

    pub fn has(&self, sha: &str) -> bool {
        self.pdf_path(sha).is_file() || self.sources.contains_key(sha)
    }

    pub fn put(&self, bytes: &[u8]) -> Result<String, String> {
        let sha = Hash::of(bytes).hex().to_owned();
        write_atomic(&self.pdf_path(&sha), bytes)?;
        Ok(sha)
    }

    pub fn pdf(&self, sha: &str) -> Result<Vec<u8>, String> {
        let mut p = self.pdf_path(sha);
        if !p.is_file()
            && let Some(s) = self.sources.get(sha)
        {
            p = s.clone();
        }
        std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// The text layer, without OCR.
    pub fn text(&self, sha: &str) -> Result<PageText, String> {
        self.derived(sha, &format!("text-v{PAGES_VERSION}"), || {
            zs_extract::text_pages(&self.pdf(sha)?)
        })
    }

    pub fn ocr(&self, sha: &str, text: &PageText) -> Result<Vec<Page>, String> {
        self.derived(sha, &format!("ocr-v{PAGES_VERSION}"), || {
            Ok(zs_extract::ocr_pages(&self.pdf(sha)?, text))
        })
    }

    pub fn facts(&self, sha: &str) -> Result<DocumentFacts, String> {
        self.derived(sha, &format!("facts-v{FACTS_VERSION}"), || {
            let meta = metadata(&self.pdf(sha)?).unwrap_or_default();
            Ok(document_facts(&self.text(sha)?, &meta))
        })
    }

    fn derived<T: Serialize + DeserializeOwned>(
        &self,
        sha: &str,
        kind: &str,
        make: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let path = self.root.join("eval").join(kind).join(format!("{sha}.json"));
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(v) = serde_json::from_slice(&bytes)
        {
            return Ok(v);
        }
        let v = make()?;
        write_atomic(&path, &serde_json::to_vec(&v).map_err(|e| e.to_string())?)?;
        Ok(v)
    }
}

/// Through a temporary file: a killed run must not leave half a document under its hash.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(err)?;
    }
    let tmp = path.with_extension(format!(
        "tmp-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&tmp, bytes).map_err(err)?;
    std::fs::rename(&tmp, path).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_are_kept_by_hash_and_derived_once() {
        let d = tempfile::tempdir().unwrap();
        let c = Cache::new(d.path().to_owned());
        assert!(!c.exists());
        let sha = c.put(b"%PDF-1.4 x").unwrap();
        assert!(c.exists() && c.has(&sha));
        assert_eq!(sha, Hash::of(b"%PDF-1.4 x").hex());
        let one: u32 = c.derived(&sha, "n", || Ok(1)).unwrap();
        let again: u32 = c.derived(&sha, "n", || Err("not asked".into())).unwrap();
        assert_eq!((one, again), (1, 1));
    }
}
