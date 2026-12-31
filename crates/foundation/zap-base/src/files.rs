//! What a file of a project is and how it can be shown (docs/19, "File renderers"): the kind of a file, from
//! its role in the project before its extension, and the renderers each kind has. The manifest checks
//! `[editor] open` against these names, the editor server decides by them what to parse, the UI opens tabs.

#[cfg(test)]
mod tests;

use crate::world::MANIFEST;

/// The lock of a project, a directory.
pub const LOCK: &str = "zap.lock";

/// What the lock has beside its pinned results.
pub const LOCK_PARTS: &str = "zap.lock/parts.toml";

/// The chosen parts, a file per root module.
pub const LOCK_SELECT_DIR: &str = "zap.lock/select/";

/// Whether the file at `path` is one of the lock, which only its owner writes.
pub fn is_lock(path: &str) -> bool {
    path.strip_prefix(LOCK).is_some_and(|rest| rest.starts_with('/'))
}
/// Directories that hold no project sources: build output and dependencies. Hidden entries (`.git`) are
/// skipped too ([`skips_dir`]).
pub const SKIPPED_DIRS: &[&str] = &["build", "node_modules", "out", "target"];

/// Whether a walk over a project or package leaves the directory `name` out.
pub fn skips_dir(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}
/// Where `zap export` writes, at the project's root.
pub const OUTPUT_DIR: &str = "out";

/// Whether the file at `path` is written by an export: shown, never edited.
pub fn is_generated(path: &str) -> bool {
    path.split_once('/').is_some_and(|(dir, _)| dir == OUTPUT_DIR)
}
/// What a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    /// `zap.toml` at the project's root.
    Manifest,
    /// The module the project is built from.
    RootModule,
    /// Any other Zap source.
    Module,
    /// `*.sch.zap`: how a module's schematic is drawn.
    Schematic,
    /// `*.pcb.zap`: how a module is laid out.
    Layout,
    /// The files of `zap.lock` that name parts.
    Lock,
    /// `supply/**.json`: a snapshot of offers.
    Supply,
    Typst,
    Json,
    Toml,
    Yaml,
    Csv,
    Gerber,
    /// An Excellon drill file.
    Drill,
    /// Any other file.
    Text,
}

/// A way to show a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Renderer {
    /// Fields with descriptions and choices, from a schema.
    Form,
    Schematic,
    Board,
    Board3d,
    /// The parts, designators and prices of a lock.
    Lock,
    /// The offers of a supply snapshot.
    Offers,
    /// Keys and values as a tree.
    Tree,
    Table,
    /// The image a Gerber or drill file describes.
    Gerber,
    /// The pages a Typst document makes.
    Document,
    Code,
}

impl Renderer {
    pub const ALL: [Renderer; 11] = [
        Renderer::Form,
        Renderer::Schematic,
        Renderer::Board,
        Renderer::Board3d,
        Renderer::Lock,
        Renderer::Offers,
        Renderer::Tree,
        Renderer::Table,
        Renderer::Gerber,
        Renderer::Document,
        Renderer::Code,
    ];

    /// The name in `[editor.open]` and in saved tabs.
    pub fn name(self) -> &'static str {
        match self {
            Renderer::Form => "form",
            Renderer::Schematic => "schematic",
            Renderer::Board => "board",
            Renderer::Board3d => "board-3d",
            Renderer::Lock => "lock",
            Renderer::Offers => "offers",
            Renderer::Tree => "tree",
            Renderer::Table => "table",
            Renderer::Gerber => "gerber",
            Renderer::Document => "document",
            Renderer::Code => "code",
        }
    }

    pub fn parse(name: &str) -> Option<Renderer> {
        Renderer::ALL.into_iter().find(|r| r.name() == name)
    }
}

impl FileKind {
    pub const ALL: [FileKind; 15] = [
        FileKind::Manifest,
        FileKind::RootModule,
        FileKind::Module,
        FileKind::Schematic,
        FileKind::Layout,
        FileKind::Lock,
        FileKind::Supply,
        FileKind::Typst,
        FileKind::Json,
        FileKind::Toml,
        FileKind::Yaml,
        FileKind::Csv,
        FileKind::Gerber,
        FileKind::Drill,
        FileKind::Text,
    ];

    /// The key in `[editor.open]`; `None` for kinds that only have code.
    pub fn key(self) -> Option<&'static str> {
        Some(match self {
            FileKind::Manifest => "manifest",
            FileKind::RootModule => "zap",
            FileKind::Schematic => "schematic",
            FileKind::Layout => "layout",
            FileKind::Lock => "lock",
            FileKind::Supply => "supply",
            FileKind::Typst => "typst",
            FileKind::Json => "json",
            FileKind::Toml => "toml",
            FileKind::Yaml => "yaml",
            FileKind::Csv => "csv",
            FileKind::Gerber => "gerber",
            FileKind::Drill => "drill",
            FileKind::Module | FileKind::Text => return None,
        })
    }

    /// What several files of this kind are called.
    pub fn plural(self) -> &'static str {
        match self {
            FileKind::Manifest => "the project file",
            FileKind::RootModule => "the root module",
            FileKind::Module => "Zap files",
            FileKind::Schematic => "schematic files",
            FileKind::Layout => "layout files",
            FileKind::Lock => "the lock file",
            FileKind::Supply => "supply snapshots",
            FileKind::Typst => "Typst files",
            FileKind::Json => "JSON files",
            FileKind::Toml => "TOML files",
            FileKind::Yaml => "YAML files",
            FileKind::Csv => "CSV files",
            FileKind::Gerber => "Gerber files",
            FileKind::Drill => "drill files",
            FileKind::Text => "text files",
        }
    }
    /// The format a special kind is written in, whose preference holds when its own is not stated.
    pub fn general(self) -> Option<FileKind> {
        match self {
            FileKind::Manifest | FileKind::Lock => Some(FileKind::Toml),
            FileKind::Supply => Some(FileKind::Json),
            FileKind::Drill => Some(FileKind::Gerber),
            _ => None,
        }
    }

    /// The kind of the file at `path` (project-relative, `/` separators) in a project built from `root`.
    /// `text`, when it is at hand, tells what a file is whose name does not.
    pub fn of(path: &str, root: &str, text: Option<&str>) -> FileKind {
        let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
        if path == MANIFEST {
            return FileKind::Manifest;
        }
        if path == LOCK_PARTS || path.starts_with(LOCK_SELECT_DIR) {
            return FileKind::Lock;
        }
        if path == root {
            return FileKind::RootModule;
        }
        if name.ends_with(".sch.zap") {
            return FileKind::Schematic;
        }
        if name.ends_with(".pcb.zap") {
            return FileKind::Layout;
        }
        let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
        match extension {
            "zap" => FileKind::Module,
            "json" if path.starts_with("supply/") && !name.ends_with(".schema.json") => FileKind::Supply,
            // A Gerber job is JSON; its files are the images.
            "json" | "gbrjob" => FileKind::Json,
            "toml" => FileKind::Toml,
            "yaml" | "yml" => FileKind::Yaml,
            "csv" | "tsv" => FileKind::Csv,
            "typ" => FileKind::Typst,
            _ => match text {
                Some(text) => by_content(text),
                None if is_gerber_extension(extension) => FileKind::Gerber,
                None if matches!(extension, "drl" | "xln" | "exc") => FileKind::Drill,
                None => FileKind::Text,
            },
        }
    }

    /// The renderers of this kind, the default first; `schema` tells whether a JSON Schema is known for the
    /// file.
    pub fn renderers(self, schema: bool) -> &'static [Renderer] {
        use Renderer::{Board, Board3d, Code, Document, Form, Gerber, Lock, Offers, Schematic, Table, Tree};
        match self {
            FileKind::Manifest => &[Form, Tree, Code],
            FileKind::RootModule => &[Schematic, Board, Board3d, Code],
            FileKind::Schematic => &[Schematic, Code],
            FileKind::Layout => &[Board, Board3d, Code],
            FileKind::Lock => &[Lock, Tree, Code],
            FileKind::Supply => &[Offers, Tree, Code],
            FileKind::Json | FileKind::Toml if schema => &[Form, Tree, Code],
            FileKind::Json | FileKind::Toml | FileKind::Yaml => &[Tree, Code],
            FileKind::Csv => &[Table, Code],
            FileKind::Gerber | FileKind::Drill => &[Gerber, Code],
            FileKind::Typst => &[Document, Code],
            FileKind::Module | FileKind::Text => &[Code],
        }
    }
}

/// The extensions CAD programs give Gerber files, the per-layer ones of Protel and its successors included.
fn is_gerber_extension(extension: &str) -> bool {
    matches!(
        extension,
        "gbr" | "ger" | "gtl" | "gbl" | "gts" | "gbs" | "gto" | "gbo" | "gtp" | "gbp" | "gko" | "gm1"
    ) || extension
        .strip_prefix('g')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn by_content(text: &str) -> FileKind {
    let head: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(50)
        .collect();
    if head.first() == Some(&"M48") {
        FileKind::Drill
    } else if head.iter().any(|l| l.starts_with("%FS")) {
        FileKind::Gerber
    } else {
        FileKind::Text
    }
}

/// Which renderer a click on a file opens (`[editor] open`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    /// The first renderer that is not code.
    Preview,
    Code,
    /// This one, where the kind has it.
    Renderer(Renderer),
}

impl Preference {
    pub fn parse(text: &str) -> Option<Preference> {
        match text {
            "preview" => Some(Preference::Preview),
            "code" => Some(Preference::Code),
            _ => Renderer::parse(text).map(Preference::Renderer),
        }
    }

    /// The renderer among `renderers` this asks for; `None` when it names one that is not there.
    pub fn choose(self, renderers: &[Renderer]) -> Option<Renderer> {
        match self {
            Preference::Preview => renderers.first().copied(),
            Preference::Code => Some(Renderer::Code),
            Preference::Renderer(r) => renderers.contains(&r).then_some(r),
        }
    }
}

/// `[editor] open`: one preference for every file, or one per kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    /// `open = "code"`, or `default` in the table.
    pub all: Option<Preference>,
    /// By [`FileKind::key`].
    pub kinds: std::collections::BTreeMap<String, Preference>,
}

impl Preferences {
    /// The renderer a file of `kind` opens in: what is stated for the kind, else for its format, else for all
    /// files, else the kind's default.
    pub fn renderer(&self, kind: FileKind, schema: bool) -> Renderer {
        let renderers = kind.renderers(schema);
        let stated = |k: FileKind| self.kinds.get(k.key()?)?.choose(renderers);
        stated(kind)
            .or_else(|| stated(kind.general()?))
            .or_else(|| self.all?.choose(renderers))
            .or_else(|| renderers.first().copied())
            .unwrap_or(Renderer::Code)
    }
}
