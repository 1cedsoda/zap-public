use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::world::{ContentHash, FileId, RootedPath, WorldError};

#[cfg(test)]
mod tests;

/// The UTF-8 text of a file, shared cheaply.
#[derive(Clone, PartialEq, Eq)]
pub struct Source {
    id: FileId,
    text: Arc<str>,
    hash: ContentHash,
}

impl Source {
    pub fn new(id: FileId, text: impl Into<Arc<str>>) -> Source {
        let text = text.into();
        let hash = ContentHash::of(text.as_bytes());
        Source { id, text, hash }
    }

    pub fn id(&self) -> FileId {
        self.id
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn shared(&self) -> Arc<str> {
        Arc::clone(&self.text)
    }

    /// Hash of the text's bytes; equal to the hash of the file's `Bytes`.
    pub fn hash(&self) -> ContentHash {
        self.hash
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source")
            .field("id", &self.id)
            .field("len", &self.len())
            .field("hash", &self.hash)
            .finish()
    }
}

/// The raw bytes of a file (imported data, models, images), shared cheaply, with their content hash.
#[derive(Clone, PartialEq, Eq)]
pub struct Bytes {
    id: FileId,
    data: Arc<[u8]>,
    hash: ContentHash,
}

impl Bytes {
    pub fn new(id: FileId, data: impl Into<Arc<[u8]>>) -> Bytes {
        let data = data.into();
        let hash = ContentHash::of(&data);
        Bytes { id, data, hash }
    }

    pub fn id(&self) -> FileId {
        self.id
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.data
    }

    pub fn shared(&self) -> Arc<[u8]> {
        Arc::clone(&self.data)
    }

    pub fn hash(&self) -> ContentHash {
        self.hash
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bytes")
            .field("id", &self.id)
            .field("len", &self.len())
            .field("hash", &self.hash)
            .finish()
    }
}

/// Decodes `bytes` as UTF-8 text; `name` is the path shown in the error.
pub fn decode(bytes: &Bytes, name: String) -> Result<Source, WorldError> {
    match core::str::from_utf8(bytes.as_slice()) {
        Ok(text) => Ok(Source {
            id: bytes.id,
            text: Arc::from(text),
            hash: bytes.hash,
        }),
        Err(error) => Err(WorldError::not_utf8(name, error.valid_up_to())),
    }
}

/// Assigns `FileId`s to rooted paths. An id never changes or gets reused within one table; new paths get the
/// next id. Built from a set of paths, ids follow path order, so the same files give the same ids; after
/// later `intern` calls they no longer do, which is why order comes from [`FileTable::sort_key`], not ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTable {
    ids: BTreeMap<RootedPath, FileId>,
    paths: Vec<RootedPath>,
}

impl FileTable {
    pub fn new() -> FileTable {
        FileTable::default()
    }

    /// Ids in sorted path order (project first, then packages by name and version); duplicates collapse.
    pub fn from_paths(paths: impl IntoIterator<Item = RootedPath>) -> Result<FileTable, WorldError> {
        let sorted: BTreeSet<RootedPath> = paths.into_iter().collect();
        let mut table = FileTable::new();
        for path in sorted {
            table.intern(path)?;
        }
        Ok(table)
    }

    /// The id of `path`, assigning the next free one if it has none.
    pub fn intern(&mut self, path: RootedPath) -> Result<FileId, WorldError> {
        if let Some(id) = self.ids.get(&path) {
            return Ok(*id);
        }
        // `u32::MAX` is `Span::DETACHED`'s file and is never assigned.
        let raw = match u32::try_from(self.paths.len()) {
            Ok(raw) if raw < u32::MAX => raw,
            _ => return Err(WorldError::too_many_files()),
        };
        let id = FileId(raw);
        self.ids.insert(path.clone(), id);
        self.paths.push(path);
        Ok(id)
    }

    pub fn get(&self, path: &RootedPath) -> Option<FileId> {
        self.ids.get(path).copied()
    }

    pub fn path(&self, id: FileId) -> Option<&RootedPath> {
        usize::try_from(id.0).ok().and_then(|index| self.paths.get(index))
    }

    /// What to sort files by: their path. `None` (unknown ids) sorts first; callers usually filter them.
    pub fn sort_key(&self, id: FileId) -> Option<&RootedPath> {
        self.path(id)
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// All entries in path order.
    pub fn iter(&self) -> impl Iterator<Item = (&RootedPath, FileId)> {
        self.ids.iter().map(|(path, id)| (path, *id))
    }
}

/// Bytes read so far and their decoded text, by file. Adapters that read lazily keep one; it is invalidated
/// per file when the file changes.
#[derive(Clone, Debug, Default)]
pub struct SourceCache {
    slots: BTreeMap<FileId, Slot>,
}

#[derive(Clone, Debug)]
struct Slot {
    bytes: Bytes,
    source: Option<Source>,
}

impl SourceCache {
    pub fn new() -> SourceCache {
        SourceCache::default()
    }

    pub fn bytes(&self, id: FileId) -> Option<Bytes> {
        self.slots.get(&id).map(|slot| slot.bytes.clone())
    }

    /// Stores the bytes of `bytes.id()`, dropping text decoded from older bytes.
    pub fn insert(&mut self, bytes: Bytes) {
        self.slots.insert(bytes.id(), Slot { bytes, source: None });
    }

    /// The decoded text of a cached file; `None` if its bytes are not cached. `name` is called only for the
    /// error of a file that is not UTF-8.
    pub fn source(
        &mut self,
        id: FileId,
        name: impl FnOnce() -> String,
    ) -> Option<Result<Source, WorldError>> {
        let slot = self.slots.get_mut(&id)?;
        if let Some(source) = &slot.source {
            return Some(Ok(source.clone()));
        }
        let decoded = decode(&slot.bytes, name());
        if let Ok(source) = &decoded {
            slot.source = Some(source.clone());
        }
        Some(decoded)
    }

    pub fn invalidate(&mut self, id: FileId) {
        self.slots.remove(&id);
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}
