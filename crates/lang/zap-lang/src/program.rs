//! The files of a program and their names (spec sections 4.1, 4.2 and 8.9): loading, declarations, imports, lookup.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Diagnostic, FileId, Span};
use zap_base::world::{Root, RootedPath, VPath, World};
use zap_syntax::ast::{self, Ident, Stmt, StmtKind, UseNames, UseRoot};
use zap_syntax::parse;

use super::codes;
use super::ty::{Dim, Ty};
use crate::project::{Manifest, PackageKind, ProjectLinks};

/// A file of the program, by its position in [`Program::files`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileIx(pub u32);

/// A declaration at file level, by its file and its position among the declarations there. So a new one moves only those
/// below it in the same file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefId {
    pub file: FileIx,
    pub at: u32,
}

impl DefId {
    /// No declaration.
    pub const NONE: DefId = DefId {
        file: FileIx(u32::MAX),
        at: u32::MAX,
    };
}

/// The name spaces of spec 4.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Space {
    /// Modules, types, functions and constants.
    Value,
    Kind,
    Meaning,
    Dim,
    Unit,
    Prefixes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefKind {
    Module,
    Struct,
    Enum,
    Alias,
    Interface,
    Connection,
    Fn,
    Let,
    Kind,
    Meaning,
    Dim,
    Unit,
    Prefixes,
}

impl DefKind {
    pub fn space(self) -> Space {
        match self {
            DefKind::Kind => Space::Kind,
            DefKind::Meaning => Space::Meaning,
            DefKind::Dim => Space::Dim,
            DefKind::Unit => Space::Unit,
            DefKind::Prefixes => Space::Prefixes,
            _ => Space::Value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub kind: DefKind,
    pub name: String,
    pub span: Span,
    pub file: FileIx,
    /// The position of its statement in the file.
    pub stmt: usize,
}

/// The facets a source file can carry (spec 8.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Facet {
    Schematic,
    Layout,
    Body,
    Doc,
}

impl Facet {
    pub const ALL: [Facet; 4] = [Facet::Schematic, Facet::Layout, Facet::Body, Facet::Doc];

    pub fn name(self) -> &'static str {
        match self {
            Facet::Schematic => "schematic",
            Facet::Layout => "layout",
            Facet::Body => "body",
            Facet::Doc => "doc",
        }
    }

    /// `x.<suffix>.zap`.
    pub fn suffix(self) -> &'static str {
        match self {
            Facet::Schematic => "sch",
            Facet::Layout => "pcb",
            Facet::Body => "mech",
            Facet::Doc => "doc",
        }
    }

    fn std_modules(self) -> &'static [&'static str] {
        match self {
            Facet::Schematic => &["schematic", "symbol"],
            Facet::Layout => &["layout"],
            Facet::Body => &["mech"],
            Facet::Doc => &["doc"],
        }
    }
}

const COMMON: [&str; 4] = ["relations", "geometry", "layers", "units"];
/// Every facet name, those without a file of their own included.
pub const FACETS: [&str; 6] = ["circuit", "schematic", "layout", "body", "doc", "model"];

#[derive(Clone, Debug)]
pub enum Import {
    All(FileIx),
    Name { name: Ident, defs: Vec<DefId> },
    Space { name: Ident, file: FileIx },
}

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub id: FileId,
    pub path: RootedPath,
    pub text: Arc<str>,
    pub ast: Arc<ast::File>,
    /// Of a facet file: its facet and the file `x.zap` it belongs to.
    pub facet: Option<(Facet, FileIx)>,
    pub imports: Vec<Import>,
    names: BTreeMap<(Space, String), Vec<DefId>>,
}

impl SourceFile {
    /// `led_bar` of `lib/led_bar.pcb.zap`.
    pub fn stem(&self) -> &str {
        let name = self.path.path.file_name().unwrap_or("");
        name.split('.').next().unwrap_or(name)
    }

    /// The declarations of `name` in this file, in source order.
    pub fn declared(&self, space: Space, name: &str) -> &[DefId] {
        self.names
            .get(&(space, name.to_owned()))
            .map_or(&[], Vec::as_slice)
    }

    fn has(&self, name: &str) -> Vec<DefId> {
        self.names
            .iter()
            .filter(|((_, n), _)| n == name)
            .flat_map(|(_, defs)| defs.iter().copied())
            .collect()
    }
}

/// What a name means at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Def(DefId),
    /// A file as a name space (`use std::passive`).
    Space(FileIx),
    /// Two wildcard imports bring different declarations.
    Ambiguous(Vec<DefId>),
    None,
}

/// The files a root file reaches, with their declarations.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub files: Vec<SourceFile>,
    /// By file, in source order.
    pub defs: Vec<Vec<Def>>,
    /// Dimensions with a declared name; the first of two names for one dimension counts.
    dims: BTreeMap<Dim, String>,
    /// The language of the texts of each project that names one (`[i18n] source`).
    pub languages: BTreeMap<Root, String>,
    /// The projects it depends on, by the names it uses for them.
    pub dependencies: BTreeMap<String, Root>,
}

/// The files the compiler itself refers to.
const ALWAYS: [&str; 26] = [
    "kinds",
    "units",
    "electrical",
    "electrical/erc",
    "relations",
    "geometry",
    "layers",
    "i18n",
    "package",
    "package/pattern",
    "layout",
    "layout/assembly",
    "layout/bodies",
    "layout/drc",
    "layout/stack",
    "layout/signal",
    "layout/spacing",
    "si",
    "schematic",
    "symbol",
    "symbol/drawing",
    "mech",
    "doc",
    "build",
    "production",
    "translations",
];

fn std_path(module: &str) -> Option<VPath> {
    VPath::new(&format!("std/{module}.zap")).ok()
}

/// Why a `use` finds no file; `None` where another finding says so.
type Missing = Option<(Span, String)>;

/// Whether the path before the names is only `std` or `project`.
fn is_root(import: &ast::Use) -> bool {
    import.root == UseRoot::Named
        && matches!(import.path.as_slice(), [one] if matches!(one.name.as_str(), "std" | "project"))
}

/// Gives the tree of a text with the findings of its syntax.
type Parser<'p> = &'p mut dyn FnMut(FileId, &str) -> (Arc<ast::File>, Vec<Diagnostic>);

struct Loader<'w> {
    parse: Parser<'w>,
    world: &'w dyn World,
    links: &'w ProjectLinks,
    program: Program,
    by_id: BTreeMap<FileId, FileIx>,
    diagnostics: Vec<Diagnostic>,
    /// For every file the files its `use`s name, with the span of the `use`.
    edges: Vec<Vec<(FileIx, Span)>>,
}

impl Program {
    /// Loads `root` and everything it reaches: imports, facet files, the parts of std the language refers to. Std is
    /// read from `std/` of the project root, where the caller mounts it. The root file has index 0.
    pub fn load(world: &dyn World, root: FileId, links: &ProjectLinks) -> (Program, Vec<Diagnostic>) {
        Program::load_with(world, root, links, &mut |id, text| {
            let parsed = parse(id, text);
            (Arc::new(parsed.ast()), parsed.diagnostics().to_vec())
        })
    }

    /// As [`Program::load`] with another source of trees, asked for each file once.
    pub(super) fn load_with(
        world: &dyn World,
        root: FileId,
        links: &ProjectLinks,
        parse: Parser<'_>,
    ) -> (Program, Vec<Diagnostic>) {
        let mut loader = Loader {
            world,
            links,
            parse,
            program: Program::default(),
            by_id: BTreeMap::new(),
            diagnostics: Vec::new(),
            edges: Vec::new(),
        };
        // `zap check x.pcb.zap` is about the module of `x.zap`.
        let root = loader.owner_of(root).unwrap_or(root);
        loader.add(root);
        loader.contexts();
        for module in ALWAYS {
            loader.std(module);
        }
        loader.translations();
        let mut next = 0;
        while next < loader.program.files.len() {
            loader.imports(FileIx(next as u32));
            next += 1;
        }
        loader.import_cycles();
        loader.languages();
        let own = links.dependencies.iter();
        loader.program.dependencies = own
            .filter(|((from, _), _)| *from == Root::Project)
            .filter_map(|((_, name), root)| Some((name.clone(), root.as_ref().ok()?.clone())))
            .collect();
        loader.program.std_first();
        (loader.program, loader.diagnostics)
    }

    /// Numbers the files anew: the root, std by path, the others as they were found. So another file of the project moves
    /// no declaration of std.
    fn std_first(&mut self) {
        let mut order: Vec<FileIx> = self.file_ixs().collect();
        order.sort_by_cached_key(|ix| {
            let std = ix.0 > 0 && self.is_std(*ix);
            let path = std.then(|| self.file(*ix).path.to_string());
            (ix.0 > 0, !std, path, *ix)
        });
        let mut to = vec![FileIx(0); order.len()];
        for (new, old) in order.iter().enumerate() {
            to[old.0 as usize] = FileIx(new as u32);
        }
        let file = |ix: &mut FileIx| *ix = to[ix.0 as usize];
        for of in &mut self.files {
            if let Some((_, owner)) = &mut of.facet {
                file(owner);
            }
            for import in &mut of.imports {
                match import {
                    Import::All(ix) | Import::Space { file: ix, .. } => file(ix),
                    Import::Name { defs, .. } => defs.iter_mut().for_each(|d| file(&mut d.file)),
                }
            }
            of.names.values_mut().flatten().for_each(|d| file(&mut d.file));
        }
        self.defs.iter_mut().flatten().for_each(|d| file(&mut d.file));
        self.files = arranged(std::mem::take(&mut self.files), &to);
        self.defs = arranged(std::mem::take(&mut self.defs), &to);
    }

    pub fn def(&self, id: DefId) -> &Def {
        &self.defs[id.file.0 as usize][id.at as usize]
    }

    pub fn file(&self, ix: FileIx) -> &SourceFile {
        &self.files[ix.0 as usize]
    }

    pub fn stmt(&self, id: DefId) -> &Stmt {
        let def = self.def(id);
        &self.file(def.file).ast.stmts[def.stmt]
    }

    pub fn file_ixs(&self) -> impl Iterator<Item = FileIx> + use<> {
        (0..self.files.len() as u32).map(FileIx)
    }

    pub fn def_ids(&self) -> impl Iterator<Item = DefId> + '_ {
        self.file_ixs().flat_map(|file| self.defs_of(file))
    }

    /// The declarations of a file, in source order.
    pub fn defs_of(&self, file: FileIx) -> impl Iterator<Item = DefId> + use<> {
        let count = self.defs.get(file.0 as usize).map_or(0, Vec::len);
        (0..count as u32).map(move |at| DefId { file, at })
    }

    /// The file `std::<module>`.
    pub fn std_file(&self, module: &str) -> Option<FileIx> {
        self.file_ixs().find(|ix| self.is_std_module(*ix, module))
    }

    /// Whether a file is `std::<module>`.
    pub fn is_std_module(&self, ix: FileIx, module: &str) -> bool {
        let path = &self.file(ix).path;
        let name = path.path.as_str().strip_prefix("std/");
        path.root == Root::Project && name.and_then(|n| n.strip_suffix(".zap")) == Some(module)
    }

    /// The declaration `std::<module>::<name>`.
    pub fn std_def(&self, module: &str, space: Space, name: &str) -> Option<DefId> {
        let file = self.std_file(module)?;
        self.file(file).declared(space, name).first().copied()
    }

    pub fn is_std(&self, ix: FileIx) -> bool {
        let path = &self.file(ix).path;
        path.root == Root::Project && path.path.components().next() == Some("std")
    }

    /// The facet files of `file`, in the order of [`Facet::ALL`].
    pub fn facet_files(&self, file: FileIx) -> impl Iterator<Item = (Facet, FileIx)> + '_ {
        self.file_ixs().filter_map(move |ix| {
            let (facet, owner) = self.file(ix).facet?;
            (owner == file).then_some((facet, ix))
        })
    }

    pub(super) fn is_context(&self, def: DefId) -> bool {
        matches!(&self.stmt(def).kind, StmtKind::Module(m) if m.kind.name == "context")
    }

    /// The module of `file` that its facet files belong to: the one named like the file, else `Main`, else the only one
    /// (spec 8.9).
    pub fn facet_module(&self, file: FileIx) -> Option<DefId> {
        let modules: Vec<DefId> = self
            .defs_of(file)
            .filter(|d| self.def(*d).kind == DefKind::Module && !self.is_context(*d))
            .collect();
        let plain = |s: &str| s.replace('_', "").to_lowercase();
        let stem = plain(self.file(file).stem());
        let named = |f: &dyn Fn(&str) -> bool| modules.iter().copied().find(|d| f(&self.def(*d).name));
        named(&|n| plain(n) == stem)
            .or_else(|| named(&|n| n == super::MAIN))
            .or_else(|| modules.first().copied().filter(|_| modules.len() == 1))
    }
    /// The files imported by the facets of a file or of a module without a circuit (spec 8.9).
    pub fn implied(&self, facets: impl IntoIterator<Item = Facet>) -> Vec<FileIx> {
        let mut out: Vec<FileIx> = Vec::new();
        for facet in facets {
            for module in facet.std_modules().iter().chain(&COMMON) {
                out.extend(self.std_file(module));
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Looks `name` up from `file`: its declarations, listed imports, wildcard imports. A facet file sees what the file
    /// it belongs to sees.
    pub fn lookup(&self, file: FileIx, implied: &[FileIx], space: Space, name: &str) -> Found {
        let mut files = vec![self.file(file)];
        if let Some((_, owner)) = self.file(file).facet {
            files.push(self.file(owner));
        }
        for f in &files {
            if let Some(def) = f.declared(space, name).first() {
                return Found::Def(*def);
            }
        }
        for import in files.iter().flat_map(|f| &f.imports) {
            match import {
                Import::Name { name: n, defs } if n.name == name => {
                    if let Some(def) = defs.iter().find(|d| self.def(**d).kind.space() == space) {
                        return Found::Def(*def);
                    }
                }
                Import::Space { name: n, file } if n.name == name && space == Space::Value => {
                    return Found::Space(*file);
                }
                _ => {}
            }
        }
        let mut found: Vec<DefId> = Vec::new();
        let wildcards = files.iter().flat_map(|f| &f.imports).filter_map(|i| match i {
            Import::All(file) => Some(*file),
            _ => None,
        });
        for f in wildcards
            .chain(implied.iter().copied())
            .chain(self.std_file("kinds").filter(|_| space == Space::Kind))
        {
            if let Some(def) = self.file(f).declared(space, name).first()
                && !found.contains(def)
            {
                found.push(*def);
            }
        }
        match found.as_slice() {
            [] => Found::None,
            [one] => Found::Def(*one),
            _ => Found::Ambiguous(found),
        }
    }

    /// Every declaration of a space visible from `file`, for lookups by something else than the name.
    pub fn visible(&self, file: FileIx, implied: &[FileIx], space: Space) -> Vec<DefId> {
        let mut out: Vec<DefId> = Vec::new();
        let mut files = vec![file];
        files.extend(self.file(file).facet.map(|(_, owner)| owner));
        let all = |ix: FileIx, out: &mut Vec<DefId>| {
            let names = self.file(ix).names.iter();
            out.extend(
                names
                    .filter(|((s, _), _)| *s == space)
                    .flat_map(|(_, d)| d.iter().copied()),
            );
        };
        for f in &files {
            all(*f, &mut out);
            for import in &self.file(*f).imports {
                match import {
                    Import::All(ix) => all(*ix, &mut out),
                    Import::Name { defs, .. } => {
                        out.extend(defs.iter().filter(|d| self.def(**d).kind.space() == space));
                    }
                    Import::Space { .. } => {}
                }
            }
        }
        for ix in implied {
            all(*ix, &mut out);
        }
        out.sort();
        out.dedup();
        out
    }

    pub(super) fn name_dim(&mut self, dim: Dim, name: &str) {
        self.dims.entry(dim).or_insert_with(|| name.to_owned());
    }

    pub(super) fn dim_name(&self, dim: &Dim) -> Option<String> {
        self.dims.get(dim).cloned()
    }

    /// The opaque and built-in types of spec 4.3 that are no declarations of std.
    pub(super) fn builtin_type(name: &str) -> Option<Ty> {
        Some(match name {
            "Any" => Ty::Any,
            "Bool" => Ty::Bool,
            "Int" => Ty::Int,
            "String" => Ty::String,
            "Date" => Ty::Date,
            "Curve" => Ty::Curve,
            "Region" => Ty::Region,
            "Solid" => Ty::Solid,
            "Pattern" => Ty::Pattern,
            "Fragment" => Ty::Fragment,
            "Sketch" => Ty::Sketch(Arc::from([])),
            "Shape" => Ty::Shape,
            "Template" => Ty::Template,
            "Meaning" => Ty::Meaning,
            "Instance" => Ty::AnyInstance,
            "Conn" => Ty::Conn,
            "Pin" => Ty::Pin,
            "Subject" => Ty::Subject,
            "Anchor" => Ty::Anchor,
            "Directed" => Ty::Directed,
            "Placeable" => Ty::Placeable,
            "FieldRef" => Ty::FieldRef,
            _ => return None,
        })
    }
}

/// The items with each at its new number.
fn arranged<T>(items: Vec<T>, to: &[FileIx]) -> Vec<T> {
    let mut items: Vec<(FileIx, T)> = to.iter().copied().zip(items).collect();
    items.sort_by_key(|(ix, _)| *ix);
    items.into_iter().map(|(_, item)| item).collect()
}

/// The names a pattern binds.
pub(super) fn bound_names(pattern: &ast::Pattern, out: &mut Vec<Ident>) {
    use ast::PatternKind as P;
    match &pattern.kind {
        P::Name(path) => out.extend(path.first().filter(|_| path.len() == 1).cloned()),
        P::Indexed { name, .. } => out.push(name.clone()),
        P::Tuple(items) => items.iter().for_each(|p| bound_names(p, out)),
        P::Or(items) => items.iter().take(1).for_each(|p| bound_names(p, out)),
        P::Call { fields, .. } | P::Record { fields, .. } => {
            fields.iter().for_each(|f| bound_names(&f.pattern, out));
        }
        P::Wildcard | P::Rest | P::Literal(_) | P::Error => {}
    }
}

impl Loader<'_> {
    fn manifest(&self, root: &Root) -> Option<Manifest> {
        let file = match root {
            Root::Project => self.world.manifest(),
            _ => self.world.resolve(root, &VPath::manifest()).ok(),
        }?;
        let source = self.world.source(file).ok()?;
        Some(Manifest::parse(file, source.text()).0)
    }

    /// The root file of a dependency, which a `use` of the dependency itself is about.
    fn main_of(&mut self, root: &Root) -> Option<FileIx> {
        let main = VPath::new(self.manifest(root)?.main()).ok()?;
        let id = self.world.resolve(root, &main).ok()?;
        self.add(id)
    }

    /// The root files of the translation packages the project names: their tables apply without a `use`.
    fn translations(&mut self) {
        let links = self.links;
        for ((from, _), link) in &links.dependencies {
            if let (Root::Project, Ok(root)) = (from, link)
                && let Some(manifest) = self.manifest(root)
                && manifest.kinds.contains(&PackageKind::Translations)
            {
                self.main_of(root);
            }
        }
    }

    /// Reads the source language of every project a file comes from.
    fn languages(&mut self) {
        let roots: BTreeSet<Root> = self.program.files.iter().map(|f| f.path.root.clone()).collect();
        for root in roots {
            if let Some(language) = self.manifest(&root).and_then(|m| m.source_language) {
                self.program.languages.insert(root, language);
            }
        }
    }
    /// `contexts.zap` beside the main file of a project belongs to the program, though nothing imports it. Another root file
    /// is looked at on its own.
    fn contexts(&mut self) {
        let main = self.program.file(FileIx(0)).path.clone();
        let manifest = self.manifest(&main.root);
        let is_main = manifest.is_some_and(|m| m.main() == main.path.as_str());
        let beside = main.path.join_from_file("contexts.zap").ok();
        if let Some(path) = beside.filter(|_| is_main)
            && let Ok(id) = self.world.resolve(&main.root, &path)
        {
            self.add(id);
        }
    }
    fn owner_of(&self, id: FileId) -> Option<FileId> {
        let path = self.world.path(id)?;
        let name = path.path.file_name()?;
        let stem = Facet::ALL
            .iter()
            .find_map(|f| name.strip_suffix(&format!(".{}.zap", f.suffix())))?;
        let owner = path.path.join_from_file(&format!("{stem}.zap")).ok()?;
        self.world.resolve(&path.root, &owner).ok()
    }

    fn std(&mut self, module: &str) -> Option<FileIx> {
        let id = self.world.resolve(&Root::Project, &std_path(module)?).ok()?;
        self.add(id)
    }

    fn add(&mut self, id: FileId) -> Option<FileIx> {
        if let Some(ix) = self.by_id.get(&id) {
            return Some(*ix);
        }
        let ix = self.add_one(id, None)?;
        let path = self.program.file(ix).path.clone();
        let stem = path.path.file_name()?.strip_suffix(".zap")?.to_owned();
        for facet in Facet::ALL {
            let name = format!("{stem}.{}.zap", facet.suffix());
            if let Ok(sibling) = path.path.join_from_file(&name)
                && let Ok(id) = self.world.resolve(&path.root, &sibling)
            {
                self.add_one(id, Some((facet, ix)));
            }
        }
        Some(ix)
    }

    fn add_one(&mut self, id: FileId, facet: Option<(Facet, FileIx)>) -> Option<FileIx> {
        let source = self.world.source(id).ok()?;
        let path = self.world.path(id)?;
        let ix = FileIx(self.program.files.len() as u32);
        let (ast, found) = (self.parse)(id, source.text());
        self.diagnostics.extend(found);
        let mut names: BTreeMap<(Space, String), Vec<DefId>> = BTreeMap::new();
        let mut defs: Vec<Def> = Vec::new();
        // The statements of a facet file belong to a module.
        let stmts = if facet.is_some() { &[][..] } else { &ast.stmts };
        for (at, stmt) in stmts.iter().enumerate() {
            for (kind, name) in declared(stmt) {
                if name.name.is_empty() {
                    continue;
                }
                let def = DefId {
                    file: ix,
                    at: defs.len() as u32,
                };
                let slot = names.entry((kind.space(), name.name.clone())).or_default();
                // A project states a property of a kernel kind next to std.
                if let Some(first) = slot.first() {
                    let first = defs[first.at as usize].span;
                    self.diagnostics.push(duplicate(&name, first));
                }
                slot.push(def);
                defs.push(Def {
                    kind,
                    name: name.name,
                    span: name.span,
                    file: ix,
                    stmt: at,
                });
            }
        }
        self.by_id.insert(id, ix);
        self.program.defs.push(defs);
        self.edges.push(Vec::new());
        self.program.files.push(SourceFile {
            id,
            path,
            text: source.shared(),
            ast,
            facet,
            imports: Vec::new(),
            names,
        });
        Some(ix)
    }

    fn imports(&mut self, ix: FileIx) {
        let ast = Arc::clone(&self.program.file(ix).ast);
        for stmt in &ast.stmts {
            let StmtKind::Use(import) = &stmt.kind else {
                continue;
            };
            if stmt.broken {
                continue;
            }
            let base = self.target(ix, import.root, &import.path);
            if let Ok(file) = base {
                self.edges[ix.0 as usize].push((file, stmt.span));
            }
            match &import.names {
                UseNames::All(_) => match base {
                    Ok(file) => self.program.files[ix.0 as usize].imports.push(Import::All(file)),
                    Err(missing) => self.missing(missing),
                },
                UseNames::List(names) => {
                    for name in names {
                        self.import_name(ix, import, &base, name, stmt.span);
                    }
                }
            }
        }
    }

    fn import_name(
        &mut self,
        ix: FileIx,
        import: &ast::Use,
        base: &Result<FileIx, Missing>,
        name: &Ident,
        at: Span,
    ) {
        let defs = match base {
            Ok(file) => self.program.file(*file).has(&name.name),
            Err(_) => Vec::new(),
        };
        let found = if defs.is_empty() {
            let mut path = import.path.clone();
            path.push(name.clone());
            let file = match (self.target(ix, import.root, &path), base) {
                (Ok(file), _) => file,
                (Err(_), Ok(file)) => {
                    let message = format!(
                        "`{}` declares no `{}`",
                        self.program.file(*file).stem(),
                        name.name
                    );
                    return self.missing(Some((name.span, message)));
                }
                // `std` and `project` alone are no file, so the name is what is missing.
                (Err(missing), Err(_)) if is_root(import) => return self.missing(missing),
                (Err(_), Err(missing)) => return self.missing(missing.clone()),
            };
            self.edges[ix.0 as usize].push((file, at));
            Import::Space {
                name: name.clone(),
                file,
            }
        } else {
            Import::Name {
                name: name.clone(),
                defs,
            }
        };
        self.program.files[ix.0 as usize].imports.push(found);
    }

    fn missing(&mut self, missing: Missing) {
        if let Some((span, message)) = missing {
            self.diagnostics
                .push(Diagnostic::error(codes::NAME_UNRESOLVED, span, message));
        }
    }

    /// The file a path of segments names (spec 4.1).
    fn target(&mut self, from: FileIx, root: UseRoot, path: &[Ident]) -> Result<FileIx, Missing> {
        let (Some(first), Some(last)) = (path.first(), path.last()) else {
            return Err(None);
        };
        let names: Vec<&str> = path.iter().map(|i| i.name.as_str()).collect();
        let shown = names.join("::");
        let not_found = || Some((last.span, format!("module `{shown}` not found")));
        let source = self.program.file(from).path.clone();
        let home = source.root.clone();
        let is_std = root == UseRoot::Named && first.name == "std";
        let (root, path) = match root {
            UseRoot::Relative(ups) => {
                let rel = format!("{}{}.zap", "../".repeat(ups as usize), names.join("/"));
                let path = source.path.join_from_file(&rel).map_err(|_| not_found())?;
                (home, path)
            }
            UseRoot::Named => {
                let rest = names[1..].join("/");
                let (root, dir) = match first.name.as_str() {
                    "std" => (Root::Project, "std"),
                    "project" => (home, "src"),
                    name => match self.links.dependency(&home, name) {
                        Some(Ok(root)) if rest.is_empty() => {
                            if let Some(file) = self.main_of(root) {
                                return Ok(file);
                            }
                            let message = format!(
                                "`{name}` is a project: name one of its modules, `{name}::module::Name`"
                            );
                            return Err(Some((first.span, message)));
                        }
                        Some(Ok(root)) => (root.clone(), "src"),
                        // The entry in `zap.toml` has the finding.
                        Some(Err(_)) => return Err(None),
                        None => {
                            let message = format!(
                                "`{name}` is neither `std`, `project` nor a dependency in `zap.toml`"
                            );
                            return Err(Some((first.span, message)));
                        }
                    },
                };
                let path = VPath::new(&format!("{dir}/{rest}.zap")).map_err(|_| not_found())?;
                (root, path)
            }
        };
        if !is_std && let Some(folder) = self.links.nested_above(&root, &path) {
            let message = format!(
                "`{shown}` is in `{folder}`, a project of its own: name it under `[dependencies]` in `zap.toml`"
            );
            return Err(Some((last.span, message)));
        }
        let id = self.world.resolve(&root, &path).map_err(|_| not_found())?;
        self.add(id).ok_or_else(not_found)
    }

    /// One finding per circle, at the `use` of the file read first.
    fn import_cycles(&mut self) {
        let targets: Vec<Vec<usize>> = self
            .edges
            .iter()
            .map(|e| e.iter().map(|(f, _)| f.0 as usize).collect())
            .collect();
        for group in super::graph::cycles(&targets) {
            let Some(first) = group.first() else { continue };
            let closing = self.edges[*first]
                .iter()
                .find(|(to, _)| group.contains(&(to.0 as usize)));
            if let Some((to, span)) = closing {
                let other = self.program.file(*to).path.path.to_string();
                self.diagnostics.push(Diagnostic::error(
                    codes::NAME_IMPORT_CYCLE,
                    *span,
                    format!("this import and those of `{other}` form a circle"),
                ));
            }
        }
    }
}

pub(super) fn duplicate(name: &Ident, first: Span) -> Diagnostic {
    Diagnostic::error(
        codes::NAME_DUPLICATE,
        name.span,
        format!("`{}` is already declared", name.name),
    )
    .with_label(first, "first declared here")
}

fn declared(stmt: &Stmt) -> Vec<(DefKind, Ident)> {
    let one = |kind, name: &Ident| vec![(kind, name.clone())];
    match &stmt.kind {
        StmtKind::Module(m) => one(DefKind::Module, &m.name),
        // `kind module: net: Net` adds to a kernel kind and declares no name.
        StmtKind::Kind(k) => one(DefKind::Kind, &k.name),
        StmtKind::Struct(s) => one(DefKind::Struct, &s.name),
        StmtKind::Enum(e) => one(DefKind::Enum, &e.name),
        StmtKind::Alias(a) => one(DefKind::Alias, &a.name),
        StmtKind::Interface(i) => one(DefKind::Interface, &i.name),
        StmtKind::Connection(c) => one(DefKind::Connection, &c.name),
        StmtKind::Meaning(m) => one(DefKind::Meaning, &m.name),
        StmtKind::Dim { name, .. } => one(DefKind::Dim, name),
        StmtKind::Unit(u) => one(DefKind::Unit, &u.name),
        StmtKind::Prefixes { name, .. } => one(DefKind::Prefixes, name),
        StmtKind::Fn(f) => one(DefKind::Fn, &f.name),
        StmtKind::Let(l) => {
            let mut names = Vec::new();
            bound_names(&l.pattern, &mut names);
            names.into_iter().map(|n| (DefKind::Let, n)).collect()
        }
        _ => Vec::new(),
    }
}
