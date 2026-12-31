use std::collections::{BTreeMap, BTreeSet};

use crate::diag::SourceLookup;

use crate::world::source::decode;
use crate::world::{
    Bytes, FileId, FileTable, IdeWorld, Inputs, Lock, PackageName, PackageSpec, Root, RootedPath, Source,
    VPath, World, WorldError,
};

#[cfg(test)]
mod tests;

/// A world held entirely in memory, for tests and the browser. Deterministic: built from the same files it
/// assigns the same ids (in path order), whatever order the files were added in.
#[derive(Clone, Debug, Default)]
pub struct MemoryWorld {
    table: FileTable,
    files: BTreeMap<FileId, Entry>,
    packages: BTreeSet<PackageSpec>,
    lock: Lock,
    inputs: Inputs,
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    bytes: Bytes,
    /// `None` when the bytes are not UTF-8.
    source: Option<Source>,
}

impl Entry {
    fn new(id: FileId, path: &RootedPath, data: Vec<u8>) -> Entry {
        let name = path.to_string();
        let bytes = Bytes::new(id, data);
        let source = decode(&bytes, String::new()).ok();
        Entry { name, bytes, source }
    }
}

/// Collects files, packages, lock and inputs; paths are checked when the world is built.
#[derive(Clone, Debug, Default)]
pub struct MemoryWorldBuilder {
    files: Vec<(Root, String, Vec<u8>)>,
    packages: BTreeSet<PackageSpec>,
    lock: Lock,
    inputs: Inputs,
}

impl MemoryWorldBuilder {
    /// A project file.
    pub fn file(mut self, path: impl Into<String>, data: impl Into<Vec<u8>>) -> MemoryWorldBuilder {
        self.files.push((Root::Project, path.into(), data.into()));
        self
    }

    /// A file of an available package; makes the package available.
    pub fn package_file(
        mut self,
        spec: PackageSpec,
        path: impl Into<String>,
        data: impl Into<Vec<u8>>,
    ) -> MemoryWorldBuilder {
        self.packages.insert(spec.clone());
        self.files.push((Root::Package(spec), path.into(), data.into()));
        self
    }

    /// Makes a package available even without files.
    pub fn package(mut self, spec: PackageSpec) -> MemoryWorldBuilder {
        self.packages.insert(spec);
        self
    }

    pub fn lock(mut self, lock: Lock) -> MemoryWorldBuilder {
        self.lock = lock;
        self
    }

    pub fn inputs(mut self, inputs: Inputs) -> MemoryWorldBuilder {
        self.inputs = inputs;
        self
    }

    pub fn build(self) -> Result<MemoryWorld, WorldError> {
        let mut contents: BTreeMap<RootedPath, Vec<u8>> = BTreeMap::new();
        for (root, text, data) in self.files {
            let path = RootedPath::new(root, VPath::new(&text)?);
            if path.path.is_root() {
                return Err(WorldError::is_directory(path.to_string()));
            }
            if contents.contains_key(&path) {
                return Err(WorldError::duplicate_path(path.to_string()));
            }
            contents.insert(path, data);
        }
        let table = FileTable::from_paths(contents.keys().cloned())?;
        let mut files = BTreeMap::new();
        for (path, data) in contents {
            if let Some(id) = table.get(&path) {
                files.insert(id, Entry::new(id, &path, data));
            }
        }
        Ok(MemoryWorld {
            table,
            files,
            packages: self.packages,
            lock: self.lock,
            inputs: self.inputs,
        })
    }
}

impl MemoryWorld {
    pub fn builder() -> MemoryWorldBuilder {
        MemoryWorldBuilder::default()
    }

    /// Project files from `(path, contents)` pairs, without packages or inputs.
    pub fn from_files<P, D>(files: impl IntoIterator<Item = (P, D)>) -> Result<MemoryWorld, WorldError>
    where
        P: Into<String>,
        D: Into<Vec<u8>>,
    {
        let builder = MemoryWorld::builder();
        files
            .into_iter()
            .fold(builder, |builder, (path, data)| builder.file(path, data))
            .build()
    }

    /// Adds or replaces a file. A path that had an id keeps it (also after `remove_file`); a new path gets
    /// the next id.
    pub fn set_file(
        &mut self,
        root: Root,
        path: VPath,
        data: impl Into<Vec<u8>>,
    ) -> Result<FileId, WorldError> {
        let path = RootedPath::new(root, path);
        if path.path.is_root() {
            return Err(WorldError::is_directory(path.to_string()));
        }
        if let Root::Package(spec) = &path.root {
            self.packages.insert(spec.clone());
        }
        let id = self.table.intern(path.clone())?;
        self.files.insert(id, Entry::new(id, &path, data.into()));
        Ok(id)
    }

    /// Removes a file; its id stays reserved for the path. Returns the id if the file existed.
    pub fn remove_file(&mut self, root: &Root, path: &VPath) -> Option<FileId> {
        let id = self.table.get(&RootedPath::new(root.clone(), path.clone()))?;
        self.files.remove(&id).map(|_| id)
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.inputs = inputs;
    }

    pub fn set_lock(&mut self, lock: Lock) {
        self.lock = lock;
    }

    fn entry(&self, id: FileId) -> Result<&Entry, WorldError> {
        match (self.files.get(&id), self.table.path(id)) {
            (Some(entry), _) => Ok(entry),
            (None, Some(path)) => Err(WorldError::not_found(path.to_string())),
            (None, None) => Err(WorldError::unknown_file(id.0)),
        }
    }
}

impl World for MemoryWorld {
    fn resolve(&self, root: &Root, path: &VPath) -> Result<FileId, WorldError> {
        let rooted = RootedPath::new(root.clone(), path.clone());
        match self.table.get(&rooted) {
            Some(id) if self.files.contains_key(&id) => Ok(id),
            _ => Err(WorldError::not_found(rooted.to_string())),
        }
    }

    fn path(&self, id: FileId) -> Option<RootedPath> {
        self.table.path(id).cloned()
    }

    fn source(&self, id: FileId) -> Result<Source, WorldError> {
        let entry = self.entry(id)?;
        match &entry.source {
            Some(source) => Ok(source.clone()),
            None => decode(&entry.bytes, entry.name.clone()),
        }
    }

    fn bytes(&self, id: FileId) -> Result<Bytes, WorldError> {
        Ok(self.entry(id)?.bytes.clone())
    }

    fn package(&self, name: &PackageName) -> Result<PackageSpec, WorldError> {
        let spec = self
            .lock
            .spec(name)
            .ok_or_else(|| WorldError::package_not_locked(name.to_string()))?;
        if self.packages.contains(&spec) {
            Ok(spec)
        } else {
            Err(WorldError::package_missing(spec.to_string()))
        }
    }

    fn inputs(&self) -> &Inputs {
        &self.inputs
    }
}

impl IdeWorld for MemoryWorld {
    fn files(&self) -> Result<Vec<FileId>, WorldError> {
        Ok(self
            .table
            .iter()
            .filter(|(_, id)| self.files.contains_key(id))
            .map(|(_, id)| id)
            .collect())
    }

    fn packages(&self) -> Vec<PackageSpec> {
        self.lock
            .specs()
            .filter(|spec| self.packages.contains(spec))
            .collect()
    }
}

impl SourceLookup for MemoryWorld {
    fn name(&self, file: FileId) -> Option<&str> {
        self.files.get(&file).map(|entry| entry.name.as_str())
    }

    fn text(&self, file: FileId) -> Option<&str> {
        self.files
            .get(&file)
            .and_then(|entry| entry.source.as_ref())
            .map(Source::text)
    }
}
