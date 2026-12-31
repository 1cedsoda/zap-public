//! A project's world: any base world with the standard library mounted over it at the directory the type
//! checker reads std from ([`STD_DIR`]) and the project lint scope leaves out. So
//! diagnostics in std files read `std/units.zap`, wherever the files came from (embedded, `[std] path`,
//! `ZAP_STD`).
//!
//! Ids: the overlay owns its id space. A base file `n` is `2n`, the std file at index `k` (in path order)
//! is `2k + 1`, so the two never collide whatever ids the base assigns; [`ProjectWorld::from_base`] and
//! [`ProjectWorld::to_base`] translate for callers that change the base world.

use std::sync::Arc;

use zap_base::diag::FileId;
use zap_base::world::{
    Bytes, IdeWorld, Inputs, PackageName, PackageSpec, Root, RootedPath, Source, VPath, World, WorldError,
};

#[cfg(test)]
mod tests;

/// The directory of the std files in the project: `std::units` is `std/units.zap`.
pub const STD_DIR: &str = "std";

/// Whether a path of the project is one of the std files.
pub fn is_std(path: &VPath) -> bool {
    path.components().next() == Some(STD_DIR)
}

#[derive(Clone, Debug)]
pub struct ProjectWorld<W> {
    base: W,
    /// The mounted std files, sorted by path; `None` when nothing is mounted (the base's own `std/` shows).
    std: Option<Vec<(VPath, Arc<str>)>>,
}

impl<W: World> ProjectWorld<W> {
    /// `base` with the std `files` ((file name, text), names relative to the std directory) mounted at
    /// `std/`. Base files under that directory are hidden. Names that are not valid paths are left out.
    pub fn new(base: W, files: Vec<(String, String)>) -> ProjectWorld<W> {
        let mut std: Vec<(VPath, Arc<str>)> = files
            .into_iter()
            .filter_map(|(name, text)| {
                Some((VPath::new(&format!("{STD_DIR}/{name}")).ok()?, Arc::from(text)))
            })
            .collect();
        std.sort_by(|a, b| a.0.cmp(&b.0));
        std.dedup_by(|a, b| a.0 == b.0);
        ProjectWorld { base, std: Some(std) }
    }

    /// `base` unchanged (its own `std/`, if any, is the standard library), with the overlay's ids.
    pub fn unmounted(base: W) -> ProjectWorld<W> {
        ProjectWorld { base, std: None }
    }

    pub fn base(&self) -> &W {
        &self.base
    }

    /// The base world, to change files; translate the ids it returns with [`ProjectWorld::from_base`].
    pub fn base_mut(&mut self) -> &mut W {
        &mut self.base
    }

    /// Whether `id` is a mounted std file.
    pub fn is_std(&self, id: FileId) -> bool {
        self.std_entry(id).is_some()
    }

    /// The overlay id of the base file `id`; `None` past the id space.
    pub fn from_base(id: FileId) -> Option<FileId> {
        id.0.checked_mul(2).map(FileId)
    }

    /// The base id of an overlay id; `None` for std files.
    pub fn to_base(id: FileId) -> Option<FileId> {
        id.0.is_multiple_of(2).then_some(FileId(id.0 / 2))
    }

    fn std_entry(&self, id: FileId) -> Option<&(VPath, Arc<str>)> {
        if id.0.is_multiple_of(2) {
            return None;
        }
        let index = usize::try_from(id.0 / 2).ok()?;
        self.std.as_ref()?.get(index)
    }

    fn base_id(id: FileId) -> Result<FileId, WorldError> {
        ProjectWorld::<W>::from_base(id).ok_or_else(|| WorldError::too_many_files())
    }
}

impl<W: World> World for ProjectWorld<W> {
    fn resolve(&self, root: &Root, path: &VPath) -> Result<FileId, WorldError> {
        if let Some(std) = &self.std
            && *root == Root::Project
            && is_std(path)
        {
            let index = std
                .binary_search_by(|(p, _)| p.cmp(path))
                .map_err(|_| WorldError::not_found(path.to_string()))?;
            let index = u32::try_from(index).map_err(|_| WorldError::too_many_files())?;
            return index
                .checked_mul(2)
                .and_then(|i| i.checked_add(1))
                .map(FileId)
                .ok_or_else(|| WorldError::too_many_files());
        }
        ProjectWorld::<W>::base_id(self.base.resolve(root, path)?)
    }

    fn path(&self, id: FileId) -> Option<RootedPath> {
        match self.std_entry(id) {
            Some((path, _)) => Some(RootedPath::project(path.clone())),
            None => self.base.path(ProjectWorld::<W>::to_base(id)?),
        }
    }

    fn source(&self, id: FileId) -> Result<Source, WorldError> {
        if let Some((_, text)) = self.std_entry(id) {
            return Ok(Source::new(id, Arc::clone(text)));
        }
        let base = ProjectWorld::<W>::to_base(id).ok_or_else(|| WorldError::unknown_file(id.0))?;
        let source = self.base.source(base)?;
        Ok(Source::new(id, source.shared()))
    }

    fn bytes(&self, id: FileId) -> Result<Bytes, WorldError> {
        if let Some((_, text)) = self.std_entry(id) {
            return Ok(Bytes::new(id, text.as_bytes().to_vec()));
        }
        let base = ProjectWorld::<W>::to_base(id).ok_or_else(|| WorldError::unknown_file(id.0))?;
        let bytes = self.base.bytes(base)?;
        Ok(Bytes::new(id, bytes.shared()))
    }

    fn package(&self, name: &PackageName) -> Result<PackageSpec, WorldError> {
        self.base.package(name)
    }

    fn inputs(&self) -> &Inputs {
        self.base.inputs()
    }
}

impl<W: IdeWorld> IdeWorld for ProjectWorld<W> {
    /// The base's files (without those the std mount hides), then the std files, in path order.
    fn files(&self) -> Result<Vec<FileId>, WorldError> {
        let mut files = Vec::new();
        for id in self.base.files()? {
            let hidden = self.std.is_some()
                && self
                    .base
                    .path(id)
                    .is_some_and(|p| p.root == Root::Project && is_std(&p.path));
            if !hidden {
                files.push(ProjectWorld::<W>::base_id(id)?);
            }
        }
        let std_count = self.std.as_ref().map_or(0, Vec::len);
        for index in 0..std_count {
            let index = u32::try_from(index).map_err(|_| WorldError::too_many_files())?;
            files.push(FileId(index * 2 + 1));
        }
        files.sort_by_key(|id| self.path(*id));
        Ok(files)
    }

    fn packages(&self) -> Vec<PackageSpec> {
        self.base.packages()
    }
}
