//! Many taxonomies on one hub (`docs/parts/21-taxonomy.typ`). Four layers: quantities (zs-schema), traits as data
//! ([`traits`]), schemas as modules ([`schema`], [`etim`], [`kicad`]) and mappings between them ([`mapping`]). A part
//! ([`part`]) is a tree of nodes with traits, roles between them and statements; it can carry classes of several
//! schemas at once.

pub mod ask;
pub mod axes;
pub mod etim;
pub mod facet;
pub mod kicad;
pub mod mapping;
pub mod name;
pub mod part;
pub mod propose;
pub mod schema;
pub mod traits;
pub mod view;

use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("{0}: {1}")]
    Toml(PathBuf, Box<toml::de::Error>),
    #[error("{0}: {1}")]
    Csv(PathBuf, csv::Error),
    #[error("{0}")]
    Data(String),
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(|e| Error::Io(path.to_owned(), e))
}

pub(crate) fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let text = std::fs::read_to_string(path).map_err(|e| Error::Io(path.to_owned(), e))?;
    toml::from_str(&text).map_err(|e| Error::Toml(path.to_owned(), Box::new(e)))
}

/// The files of a directory with an extension, by name.
pub fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, Error> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| Error::Io(dir.to_owned(), e))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == extension))
        .collect();
    out.sort();
    Ok(out)
}

/// `data/taxonomy` of the working copy.
pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts/data/taxonomy")
}
