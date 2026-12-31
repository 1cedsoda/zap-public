//! What elaboration reads besides the program: files that a call names (`import_shape`, `import_raster`,
//! `import_placement`, `step`, WebAssembly modules), through ports.
//!
//! A path is relative to the file that writes it, as in `use ./x`; one that begins with `/` starts at the root of that
//! file's project. Who reads a file says so in [`Fragment::reads`](super::fragment::Fragment::reads), so that a result
//! is used again only while the file has the same content.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use zap_base::world::{Bytes, ContentHash, RootedPath, World as Port};
use zap_geom::drawing::{Drawing, DrawingError, DrawingReader, Pick, Size, Trace};
use zap_geom::mech::exchange::Station;

use super::super::program::FileIx;
use super::eval::{Eval, Steps};
use super::external::Modules;
use super::value::Geometry;
use super::world::World;

/// The files a result was made from, with their content; `None` for one that does not exist.
pub type Reads = BTreeMap<RootedPath, Option<ContentHash>>;

/// The ports of elaboration. What a missing port would answer stays unevaluated, as if a later phase knew it.
#[derive(Clone, Copy, Default)]
pub struct Outside<'a> {
    pub world: Option<&'a dyn Port>,
    /// Reads the files of `import_shape` and `import_raster`. A process has one: results are kept by the content of the
    /// file alone.
    pub drawings: Option<&'a dyn DrawingReader>,
    pub modules: Modules<'a>,
    pub steps: Steps,
}

impl core::fmt::Debug for Outside<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (world, drawings) = (self.world.is_some(), self.drawings.is_some());
        f.debug_struct("Outside")
            .field("world", &world)
            .field("drawings", &drawings)
            .field("modules", &self.modules)
            .field("steps", &self.steps)
            .finish()
    }
}

/// An answer of the world to a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileRead {
    Found {
        path: RootedPath,
        bytes: Bytes,
    },
    Missing {
        path: RootedPath,
    },
    /// The text is no path in the project.
    Invalid {
        message: String,
    },
    /// There is no world to ask.
    Unknown,
}

impl World<'_> {
    /// The file that `path` means in the file `from`. During elaboration use [`Eval::read_file`], which records it.
    pub fn read_file(&self, from: FileIx, path: &str) -> FileRead {
        if self.outside.world.is_none() {
            return FileRead::Unknown;
        }
        let base = &self.program.file(from).path;
        let path = match base.path.join_from_file(path) {
            Ok(path) => RootedPath::new(base.root.clone(), path),
            Err(error) => {
                return FileRead::Invalid {
                    message: error.description().to_owned(),
                };
            }
        };
        match self.content(&path) {
            Some(bytes) => FileRead::Found { path, bytes },
            None => FileRead::Missing { path },
        }
    }

    /// Which ports there are, and the step budget: part of what a fragment is made from.
    #[cfg(feature = "comemo")]
    pub(in super::super) fn ports(&self) -> impl core::hash::Hash {
        (
            self.outside.world.is_some(),
            self.outside.drawings.is_some(),
            self.outside.modules.key(),
            self.outside.steps,
            self.attempt,
        )
    }

    /// What `pick` takes of the drawing in a file; `None` without a reader.
    pub(super) fn drawing(&self, bytes: &Bytes, pick: Pick<'_>) -> Option<Result<Shape, DrawingError>> {
        let reader = self.outside.drawings?;
        Some(shape(&Picked {
            content: Content { bytes, reader },
            pick,
        }))
    }

    /// The curves of the picture in a file; `None` without a reader.
    pub(super) fn traced(&self, bytes: &Bytes, how: &Trace) -> Option<Result<Shape, DrawingError>> {
        let reader = self.outside.drawings?;
        Some(traced(&Traced {
            content: Content { bytes, reader },
            how,
        }))
    }

    /// Where the board in a file has the part `name`, if it has it; `None` without a reader.
    pub(super) fn place(&self, bytes: &Bytes, name: &str) -> Option<Result<Option<Station>, DrawingError>> {
        let reader = self.outside.drawings?;
        let read = read(&Content { bytes, reader });
        let places = read.as_ref().as_ref().map(|drawing| &drawing.places);
        Some(places.map_err(Clone::clone).map(|places| {
            let found = places.iter().find(|(n, _)| n == name);
            found.map(|(_, station)| *station)
        }))
    }

    /// A file as this build sees it: read once, so all of the build sees the same.
    pub fn content(&self, path: &RootedPath) -> Option<Bytes> {
        if let Some(found) = self.contents.borrow().get(path) {
            return found.clone();
        }
        let found = self.outside.world.and_then(|world| {
            let id = world.resolve(&path.root, &path.path).ok()?;
            world.bytes(id).ok()
        });
        self.contents.borrow_mut().insert(path.clone(), found.clone());
        found
    }

    /// The files asked for so far. A result found again asks for its files too.
    pub(in super::super) fn reads(&self) -> Reads {
        let contents = self.contents.borrow();
        let read = contents.iter();
        read.map(|(path, bytes)| (path.clone(), bytes.as_ref().map(Bytes::hash)))
            .collect()
    }
}

// ---- drawings ---------------------------------------------------------------------------------------------------------------

/// A part of a drawing as a value, and what the file does not say or we do not draw.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    pub geometry: Arc<Geometry>,
    pub notes: Arc<[String]>,
}

/// A file and its reader, known by the content.
struct Content<'a> {
    bytes: &'a Bytes,
    reader: &'a dyn DrawingReader,
}

impl Hash for Content<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(&self.bytes.hash(), state);
    }
}

struct Picked<'a> {
    content: Content<'a>,
    pick: Pick<'a>,
}

impl Hash for Picked<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let size = match self.pick.size {
            Size::Own => (0, 0, 0),
            Size::Unit(unit) => (1, unit.to_bits(), 0),
            Size::Fit(w, h) => (2, w.0.cast_unsigned(), h.0.cast_unsigned()),
        };
        (&self.content, self.pick.layer, self.pick.block, size).hash(state);
    }
}

struct Traced<'a> {
    content: Content<'a>,
    how: &'a Trace,
}

impl Hash for Traced<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let Trace {
            width,
            mode,
            threshold,
            invert,
            tolerance,
            min_area,
        } = self.how;
        let numbers = (threshold.to_bits(), min_area.to_bits());
        (&self.content, width, mode, numbers, invert, tolerance).hash(state);
    }
}

#[cfg_attr(feature = "comemo", comemo::memoize)]
fn traced(of: &Traced<'_>) -> Result<Shape, DrawingError> {
    let drawing = of.content.reader.trace(of.content.bytes.as_slice(), of.how)?;
    Ok(Shape {
        geometry: Arc::new(Geometry::Drawing(drawing.shape(&Pick::default())?)),
        notes: [].into(),
    })
}

/// A file has several layers, and each is a call.
#[cfg_attr(feature = "comemo", comemo::memoize)]
fn read(content: &Content<'_>) -> Arc<Result<Drawing, DrawingError>> {
    Arc::new(content.reader.read(content.bytes.as_slice()))
}

#[cfg_attr(feature = "comemo", comemo::memoize)]
fn shape(of: &Picked<'_>) -> Result<Shape, DrawingError> {
    let read = read(&of.content);
    let drawing = read.as_ref().as_ref().map_err(Clone::clone)?;
    let drawn = drawing.shape(&of.pick)?;
    let guessed = drawing.unit_note.iter().filter(|_| of.pick.size == Size::Own);
    let left = drawing.notes.iter().filter(|n| n.differs).map(|n| &n.text);
    Ok(Shape {
        geometry: Arc::new(Geometry::Drawing(drawn)),
        notes: guessed.chain(left).cloned().collect(),
    })
}
impl Eval<'_, '_> {
    /// As [`World::read_file`] for the file at hand; the fragment depends on the content from now on.
    pub(super) fn read_file(&mut self, path: &str) -> FileRead {
        let read = self.w.read_file(self.file(), path);
        match &read {
            FileRead::Found { path, bytes } => self.out.reads.insert(path.clone(), Some(bytes.hash())),
            FileRead::Missing { path } => self.out.reads.insert(path.clone(), None),
            FileRead::Invalid { .. } | FileRead::Unknown => None,
        };
        read
    }
}
