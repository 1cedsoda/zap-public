//! Documents we made ourselves (`zs-synth`): where they lie, what is asked of them, and what they were made
//! from. They are no datasheets of anybody, so they stay out of the datasheet cache and its manifest.

use super::format::{Basis, LabelFile};
use super::targets::{Asked, Case, Classes};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use zs_model::Hash;

pub const SYNTHETIC: &str = "synthetic";
/// Its hard tier: long documents, look-alikes, worn pages.
pub const HARD: &str = "synthetic-hard";
/// Sheets to train on. Nothing that is trained on them may be measured on them.
pub const TRAIN: &str = "train-synthetic";
/// Sheets of the two house styles that no training sheet has.
pub const UNSEEN: &str = "synthetic-unseen";
pub const CHECK: &str = "labeller-check";
pub const CHANGED: &str = "changed";

/// The PDF of a case we made, when it is there and is the document that is meant.
pub fn pdf(cache_root: &Path, case: &str, sha: &str) -> Option<PathBuf> {
    [SYNTHETIC, HARD, CHECK, CHANGED, UNSEEN, TRAIN]
        .iter()
        .map(|set| cache_root.join("truth").join(set).join(format!("{case}.pdf")))
        .find(|p| std::fs::read(p).is_ok_and(|b| Hash::of(&b).hex() == sha))
}

/// Label files of a set: in the repository, or beside the documents where Git must not have them.
pub fn labels(root: &Path, cache_root: &Path, set: &str) -> PathBuf {
    match set {
        CHECK | CHANGED => cache_root.join("truth").join(format!("{set}-answers")),
        // Too many for Git, which has their hashes and the seed: `zs-synth train` makes them again.
        TRAIN => cache_root.join("truth").join(format!("{set}-labels")),
        _ => root.join("data/truth").join(set),
    }
}

/// The cases of a set of ours. The labels of the check are not opened: its targets have a file of their own.
pub fn cases(root: &Path, cache_root: &Path, set: &str) -> Result<Vec<Case>, String> {
    match set {
        CHECK => {
            #[derive(Deserialize)]
            struct Targets {
                cases: Vec<Case>,
            }
            let p = cache_root.join("truth").join(CHECK).join("targets.json");
            Ok(json::<Targets>(&p)?.cases)
        }
        SYNTHETIC | HARD | TRAIN | UNSEEN => {
            let classes = Classes::load(root)?;
            let mut out = Vec::new();
            for p in files(&labels(root, cache_root, set))? {
                out.push(target(&LabelFile::load(&p)?, &classes)?);
            }
            Ok(out)
        }
        _ => Err(format!("{set} has no targets")),
    }
}

/// `*.json` of a directory in order.
pub fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let err = |e: std::io::Error| format!("{}: {e}", dir.display());
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(err)?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()
        .map_err(err)?;
    out.retain(|p| p.extension().is_some_and(|x| x == "json"));
    out.sort();
    Ok(out)
}

/// The class whose ratings are labelled.
pub fn class(l: &LabelFile, classes: &Classes) -> Option<String> {
    if l.category.is_some() || l.class.is_some() {
        return Some(l.class.clone().unwrap_or_default());
    }
    let have: BTreeSet<(&str, Basis)> = l
        .labels
        .ratings
        .iter()
        .map(|r| (r.quantity.as_str(), r.basis))
        .collect();
    let all = |asked: &Asked| -> BTreeSet<(String, Basis)> {
        asked
            .iter()
            .flat_map(|(q, b)| b.iter().map(move |b| (q.clone(), *b)))
            .collect()
    };
    let same = |asked: &Asked| {
        let all = all(asked);
        all.len() == have.len() && all.iter().all(|(q, b)| have.contains(&(q.as_str(), *b)))
    };
    let hit = classes.class.iter().find(|(_, asked)| same(asked))?;
    Some(hit.0.clone())
}

/// What is asked, and nothing of the answers.
fn target(l: &LabelFile, classes: &Classes) -> Result<Case, String> {
    Ok(Case {
        case: l.case.clone(),
        sha256: l.document.sha256.clone(),
        manufacturer: l.manufacturer.clone(),
        class: class(l, classes).ok_or_else(|| format!("{}: its ratings are those of no class", l.case))?,
        category: l.category.clone(),
        target: l.target.clone(),
        page: 0,
        text: String::new(),
        numbering: Vec::new(),
    })
}
fn json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))
}

/// Whose a document is, by its hash: a directory's name would be no evidence.
#[derive(Debug, Default)]
pub struct Origin {
    /// Invented from the first to the last word.
    pub invented: BTreeSet<String>,
    /// Changed copies of a page, with the datasheet they were made from.
    pub copied_from: BTreeMap<String, String>,
}

impl Origin {
    pub fn load(root: &Path) -> Result<Origin, String> {
        #[derive(Deserialize)]
        struct Made<T> {
            documents: Vec<T>,
        }
        #[derive(Deserialize)]
        struct Invented {
            sha256: String,
        }
        #[derive(Deserialize)]
        struct Copy {
            sha256: String,
            source_sha256: String,
        }
        let dir = root.join("data/truth");
        let mut invented = BTreeSet::new();
        // The manifest of `synthetic` names the hard tier and the check as well.
        for set in [SYNTHETIC, TRAIN, UNSEEN] {
            let made: Made<Invented> = json(&dir.join(set).join("manifest/manifest.json"))?;
            invented.extend(made.documents.into_iter().map(|d| d.sha256));
        }
        let copies: Made<Copy> = json(&dir.join("changed/recipe.json"))?;
        Ok(Origin {
            invented,
            copied_from: copies
                .documents
                .into_iter()
                .map(|d| (d.sha256, d.source_sha256))
                .collect(),
        })
    }
}
