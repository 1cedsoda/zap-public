//! What Typst sees: the files of the port, our package, the embedded fonts and the date.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use typst::diag::{FileError, FileResult, PackageError};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::package::PackageSpec;
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt as _};
use zap_base::world::Date;

use crate::{Files, PACKAGE, package_files};

const FONTS: &[&[u8]] = &[
    include_bytes!("../fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../fonts/LibertinusSerif-BoldItalic.otf"),
    include_bytes!("../fonts/NewCMMath-Regular.otf"),
    include_bytes!("../fonts/DejaVuSansMono.ttf"),
    include_bytes!("../../../ui/zap-ui/assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../ui/zap-ui/assets/fonts/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../../../ui/zap-ui/assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../../zap-web/fonts/NotoSansSC-b3682f0327bf.ttf"),
];

/// What is the same for every document, made once per process.
struct Shared {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| {
    let fonts: Vec<Font> = FONTS
        .iter()
        .flat_map(|data| Font::iter(Bytes::new(*data)))
        .collect();
    Shared {
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

/// The package a file is of; `None` for one of the project.
pub(crate) fn package(file: FileId) -> Option<&'static PackageSpec> {
    match file.get().root() {
        VirtualRoot::Project => None,
        VirtualRoot::Package(spec) => Some(spec),
    }
}

pub(crate) struct World {
    files: Arc<dyn Files>,
    main: FileId,
    date: Option<Date>,
    /// What was read: a file keeps its content while a document is compiled and looked at.
    read: Mutex<HashMap<FileId, FileResult<Bytes>>>,
    sources: Mutex<HashMap<FileId, FileResult<Source>>>,
}

impl World {
    pub fn new(files: Arc<dyn Files>, main: &str, date: Option<Date>) -> Result<World, String> {
        let path = VirtualPath::new(main).map_err(|_| "no path of the project".to_owned())?;
        Ok(World {
            files,
            main: RootedPath::new(VirtualRoot::Project, path).intern(),
            date,
            read: Mutex::default(),
            sources: Mutex::default(),
        })
    }

    /// The path of the project's file whose content `data` is.
    pub fn served(&self, data: &Bytes) -> Option<String> {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let same = read.iter().filter(|(file, content)| {
            package(**file).is_none() && content.as_ref().is_ok_and(|content| content == data)
        });
        same.map(|(file, _)| file.get().vpath().get_without_slash().to_owned())
            .min()
    }

    fn load(&self, file: FileId) -> FileResult<Bytes> {
        let path = file.get().vpath().get_without_slash();
        let missing = |why: String| FileError::Other(Some(format!("`{path}`: {why}").into()));
        let Some(spec) = package(file) else {
            return self.files.read(path).map(Bytes::new).map_err(missing);
        };
        let name = spec.to_string();
        if name == PACKAGE {
            let own = package_files().iter().find(|(name, _)| *name == path);
            return own
                .map(|(_, text)| Bytes::from_string(*text))
                .ok_or_else(|| FileError::NotFound(path.into()));
        }
        self.files
            .package(&name, path)
            .map(Bytes::new)
            .map_err(|why| FileError::Package(PackageError::Other(Some(why.into()))))
    }
}

impl typst::World for World {
    fn library(&self) -> &LazyHash<Library> {
        &SHARED.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &SHARED.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        let held = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(source) = held.get(&id) {
            return source.clone();
        }
        drop(held);
        let source = self.file(id).and_then(|bytes| {
            let text = std::str::from_utf8(&bytes).map_err(|_| FileError::InvalidUtf8)?;
            Ok(Source::new(id, text.trim_start_matches('\u{feff}').to_owned()))
        });
        let mut held = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        held.entry(id).or_insert(source).clone()
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let held = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bytes) = held.get(&id) {
            return bytes.clone();
        }
        drop(held);
        let bytes = self.load(id);
        let mut held = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        held.entry(id).or_insert(bytes).clone()
    }

    fn font(&self, index: usize) -> Option<Font> {
        SHARED.fonts.get(index).cloned()
    }

    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        let date = self.date?;
        Datetime::from_ymd(date.year().into(), date.month(), date.day())
    }
}

impl typst_ide::IdeWorld for World {
    fn upcast(&self) -> &dyn typst::World {
        self
    }
}
