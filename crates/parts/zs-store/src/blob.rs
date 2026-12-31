//! Content-addressed files: `<root>/<2>/<rest>` of the hash. Two areas exist, beside the facts and beside
//! the cache, so deleting the cache takes the derived bytes with it and nothing else.

use crate::sqlite::Durability;
use crate::{Result, StoreError};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use zs_model::Hash;

pub(crate) enum Blobs {
    Dir { root: PathBuf, durability: Durability },
    Memory(RefCell<HashMap<Hash, Vec<u8>>>),
}

impl Blobs {
    pub fn dir(root: &Path, durability: Durability) -> Result<Blobs> {
        fs::create_dir_all(root)?;
        Ok(Blobs::Dir {
            root: root.to_path_buf(),
            durability,
        })
    }

    pub fn memory() -> Blobs {
        Blobs::Memory(RefCell::default())
    }

    fn path(root: &Path, hash: &Hash) -> Result<PathBuf> {
        let hex = hash.hex();
        // Hashes arrive in URLs, so the text is not trusted as a path.
        if hex.len() < 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(StoreError::NotFound(hash.to_string()));
        }
        Ok(root.join(&hex[..2]).join(&hex[2..]))
    }

    pub fn put(&self, hash: &Hash, bytes: &[u8]) -> Result<()> {
        self.fill(hash, |path| match path {
            Some(p) => Ok(fs::write(p, bytes)?),
            None => Ok(()),
        })?;
        if let Blobs::Memory(m) = self {
            m.borrow_mut().insert(hash.clone(), bytes.to_vec());
        }
        Ok(())
    }

    /// Takes a file over from another store; the file system shares the extents where it can (reflink).
    pub fn adopt(&self, hash: &Hash, file: &Path) -> Result<()> {
        match self {
            Blobs::Dir { .. } => self.fill(hash, |path| {
                if let Some(p) = path {
                    fs::copy(file, p)?;
                }
                Ok(())
            }),
            Blobs::Memory(_) => self.put(hash, &fs::read(file)?),
        }
    }

    fn fill(&self, hash: &Hash, write: impl FnOnce(Option<&Path>) -> Result<()>) -> Result<()> {
        let Blobs::Dir { root, durability } = self else {
            return write(None);
        };
        let path = Blobs::path(root, hash)?;
        if path.exists() {
            return Ok(());
        }
        fs::create_dir_all(path.parent().unwrap_or(root))?;
        // Two workers may derive the same bytes at once; each writes its own file and the rename settles it.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("tmp{}-{n}", std::process::id()));
        write(Some(&tmp))?;
        if *durability == Durability::Full {
            // The log is about to name this file.
            fs::File::open(&tmp)?.sync_data()?;
        }
        Ok(fs::rename(tmp, &path)?)
    }

    pub fn has(&self, hash: &Hash) -> bool {
        match self {
            Blobs::Dir { root, .. } => Blobs::path(root, hash).is_ok_and(|p| p.exists()),
            Blobs::Memory(m) => m.borrow().contains_key(hash),
        }
    }

    pub fn read(&self, hash: &Hash) -> Result<Vec<u8>> {
        match self {
            Blobs::Dir { root, .. } => {
                fs::read(Blobs::path(root, hash)?).map_err(|_| StoreError::NotFound(hash.to_string()))
            }
            Blobs::Memory(m) => m
                .borrow()
                .get(hash)
                .cloned()
                .ok_or_else(|| StoreError::NotFound(hash.to_string())),
        }
    }

    pub fn remove(&self, hash: &Hash) -> Result<()> {
        match self {
            Blobs::Dir { root, .. } => match fs::remove_file(Blobs::path(root, hash)?) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
            Blobs::Memory(m) => {
                m.borrow_mut().remove(hash);
                Ok(())
            }
        }
    }

    pub fn clear(&self) -> Result<()> {
        match self {
            Blobs::Dir { root, .. } => {
                fs::remove_dir_all(root)?;
                fs::create_dir_all(root)?;
            }
            Blobs::Memory(m) => m.borrow_mut().clear(),
        }
        Ok(())
    }
}
