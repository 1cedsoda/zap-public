//! The checker: names and types of every statement and expression of a program.
//!
//! Statements of a module body are unordered, so the type of a `let` is found when it is first asked for
//! ([`Checker::let_types`]) with findings and records switched off ([`Checker::quiet`]); the pass over the statements
//! reports and records everything once.

mod args;
mod chain;
mod decl;
mod expr;
mod fits;
mod member;
mod pattern;
mod signatures;
mod stmt;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_syntax::ast::{self, Expr, ExprId, Ident};

use super::program::{DefId, DefKind, FileIx, Found, Program, Space};
use super::sig::Signatures;
use super::ty::Ty;
use super::units::Units;
use super::{FileTypes, Ref, codes, graph, text};
pub(super) use fits::substitute;

/// Everything the checker finds, file by file.
pub(super) fn run(program: &Program, units: &Units) -> (Signatures, Vec<Arc<FileTypes>>, Vec<Diagnostic>) {
    let mut checker = Checker::new(program, units);
    for ix in program.file_ixs().filter(|ix| program.file(*ix).facet.is_none()) {
        let found = checker.file_unit(ix);
        checker.take(&found);
    }
    checker.finish()
}

/// What the checker finds in a file and its facet files. It depends on their text and on that of what they use, not on
/// which files were checked before.
#[derive(Debug)]
pub(super) struct UnitTypes {
    types: Vec<(FileIx, Arc<FileTypes>)>,
    /// Of the declarations of the file.
    sigs: Signatures,
    mentions: BTreeMap<DefId, BTreeSet<DefId>>,
    diagnostics: Vec<Diagnostic>,
}
/// How a name of a frame gets its type.
#[derive(Clone, Debug)]
enum Local {
    Known(Ty, Span),
    /// The `let` at this index of the module's [`super::ModuleSig::lets`].
    Let(DefId, usize, Span),
}

#[derive(Clone, Debug, Default)]
struct Frame {
    names: BTreeMap<String, Local>,
    /// The element of a query: its members are names.
    element: Option<Ty>,
}

/// Where the checker stands.
#[derive(Clone, Debug)]
struct Place {
    file: FileIx,
    /// Files imported by the facets at hand.
    implied: Vec<FileIx>,
    /// Innermost last.
    frames: Vec<Frame>,
    module: Option<DefId>,
    /// In a default of this module's header: only earlier parameters may be read.
    header: Option<DefId>,
}

pub(super) struct Checker<'p> {
    p: &'p Program,
    units: &'p Units,
    at: Place,
    sigs: Signatures,
    types: Vec<FileTypes>,
    /// Of the files that are done.
    done: Vec<Arc<FileTypes>>,
    diagnostics: Vec<Diagnostic>,
    /// Nothing is reported or recorded while this is above 0.
    quiet: u32,
    lets: BTreeMap<(DefId, usize), BTreeMap<String, Ty>>,
    /// Signatures and `let`s whose type is being found.
    busy: BTreeSet<Busy>,
    /// The expression looked at next may create an instance.
    instance: bool,
    /// The call looked at next stands where a fact takes one value: over a collection it gives one value per key
    /// (spec 7.6). `lifting` is the same of the expression at hand.
    lifts: bool,
    lifting: bool,
    /// The type of the collection whose port block is read.
    over: Option<Ty>,
    /// Members may go through the `let`s of a child.
    deep: bool,
    /// The declaration being checked, and what each one mentions.
    current: Option<DefId>,
    mentions: BTreeMap<DefId, BTreeSet<DefId>>,
    /// The mentions of the files that are done.
    found: BTreeMap<DefId, BTreeSet<DefId>>,
    std: Std,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Busy {
    Def(DefId),
    Let(DefId, usize),
}

/// The declarations of std the language itself refers to.
#[derive(Clone, Copy, Debug, Default)]
struct Std {
    text: Option<DefId>,
    pad: Option<DefId>,
    track: Option<DefId>,
    finding: Option<DefId>,
    /// `tr` and `text`.
    speak: [Option<DefId>; 2],
    length: Option<DefId>,
    angle: Option<DefId>,
    context: Option<DefId>,
}

impl<'p> Checker<'p> {
    pub(super) fn new(p: &'p Program, units: &'p Units) -> Checker<'p> {
        let value = |module, name| p.std_def(module, Space::Value, name);
        let std = Std {
            text: value("i18n", "Text"),
            pad: value("package", "PadId"),
            track: value("layout", "Track"),
            finding: value("check", "Finding"),
            speak: [value("i18n", "tr"), value("i18n", "text")],
            length: p.std_def("units", Space::Dim, "Length"),
            angle: p.std_def("units", Space::Dim, "Angle"),
            context: value("build", "Context"),
        };
        let types = p
            .files
            .iter()
            .map(|f| FileTypes {
                types: vec![None; f.ast.expr_count as usize],
                ..FileTypes::default()
            })
            .collect();
        Checker {
            p,
            units,
            at: Place {
                file: FileIx(0),
                implied: Vec::new(),
                frames: Vec::new(),
                module: None,
                header: None,
            },
            sigs: Signatures::default(),
            types,
            done: vec![Arc::default(); p.files.len()],
            diagnostics: Vec::new(),
            quiet: 0,
            lets: BTreeMap::new(),
            busy: BTreeSet::new(),
            instance: false,
            lifts: false,
            lifting: false,
            over: None,
            deep: false,
            current: None,
            mentions: BTreeMap::new(),
            found: BTreeMap::new(),
            std,
        }
    }

    /// Checks a file with its facet files.
    pub(super) fn file_unit(&mut self, ix: FileIx) -> UnitTypes {
        let p = self.p;
        let mut files = vec![ix];
        files.extend(p.facet_files(ix).map(|(_, facet)| facet));
        let before = std::mem::take(&mut self.diagnostics);
        for file in &files {
            self.file(*file);
        }
        let mut sigs = Signatures::default();
        for def in p.defs_of(ix) {
            // What nobody asked for so far is part of the result all the same.
            match p.def(def).kind {
                DefKind::Module => {
                    sigs.modules.insert(def, self.module(def));
                }
                DefKind::Fn => {
                    sigs.functions.insert(def, self.function(def));
                }
                DefKind::Struct => {
                    sigs.structs.insert(def, self.structure(def));
                }
                DefKind::Enum => {
                    sigs.enums.insert(def, self.variants(def));
                }
                DefKind::Interface | DefKind::Connection => {
                    sigs.interfaces.insert(def, self.interface(def));
                }
                DefKind::Let => {
                    sigs.values.insert(def, self.quietly(|c| c.constant(def)));
                }
                _ => {}
            }
        }
        for file in &files {
            if let Some(module) = self.sigs.facet_modules.get(file) {
                sigs.facet_modules.insert(*file, *module);
            }
        }
        let own = |def: &DefId| p.def(*def).file == ix;
        UnitTypes {
            types: files
                .iter()
                .map(|f| (*f, Arc::new(std::mem::take(&mut self.types[f.0 as usize]))))
                .collect(),
            sigs,
            mentions: std::mem::take(&mut self.mentions)
                .into_iter()
                .filter(|(d, _)| own(d))
                .collect(),
            diagnostics: std::mem::replace(&mut self.diagnostics, before),
        }
    }

    /// Adds what was found in a file, now or in an earlier build.
    pub(super) fn take(&mut self, found: &UnitTypes) {
        for (file, types) in &found.types {
            self.done[file.0 as usize] = Arc::clone(types);
        }
        self.sigs.extend(&found.sigs);
        self.found
            .extend(found.mentions.iter().map(|(def, to)| (*def, to.clone())));
        self.diagnostics.extend(found.diagnostics.iter().cloned());
    }

    pub(super) fn finish(mut self) -> (Signatures, Vec<Arc<FileTypes>>, Vec<Diagnostic>) {
        self.mentions = std::mem::take(&mut self.found);
        self.circles();
        (self.sigs, self.done, self.diagnostics)
    }
    // ---- findings and records --------------------------------------------------------------------------------

    fn report(&mut self, diagnostic: Diagnostic) {
        if self.quiet == 0 {
            self.diagnostics.push(diagnostic);
        }
    }

    fn error(&mut self, code: Code, span: Span, message: impl Into<String>) {
        if self.quiet == 0 {
            self.diagnostics.push(Diagnostic::error(code, span, message));
        }
    }

    fn quietly<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.quiet += 1;
        let out = f(self);
        self.quiet -= 1;
        out
    }

    fn record(&mut self, id: ExprId, ty: &Ty) {
        if self.quiet == 0
            && let Some(slot) = self.types[self.at.file.0 as usize].types.get_mut(id.0 as usize)
        {
            *slot = Some(ty.clone());
        }
    }

    fn refer(&mut self, id: ExprId, to: Ref) {
        if self.quiet == 0 {
            self.types[self.at.file.0 as usize].refs.insert(id, to);
        }
    }

    fn mention(&mut self, def: DefId) {
        if let (0, Some(current)) = (self.quiet, self.current) {
            self.mentions.entry(current).or_default().insert(def);
        }
    }

    fn show(&self, ty: &Ty) -> String {
        ty.show(self.p)
    }

    // ---- places ------------------------------------------------------------------------------------------------

    /// Runs `f` at another place, without the frames of this one.
    fn at_place<T>(&mut self, place: Place, f: impl FnOnce(&mut Self) -> T) -> T {
        let before = std::mem::replace(&mut self.at, place);
        let flags = (std::mem::take(&mut self.instance), std::mem::take(&mut self.deep));
        let out = f(self);
        (self.instance, self.deep) = flags;
        self.at = before;
        out
    }

    fn file_place(&self, file: FileIx) -> Place {
        Place {
            file,
            implied: Vec::new(),
            frames: Vec::new(),
            module: None,
            header: None,
        }
    }

    fn with_frame<T>(&mut self, frame: Frame, f: impl FnOnce(&mut Self) -> T) -> T {
        self.at.frames.push(frame);
        let out = f(self);
        self.at.frames.pop();
        out
    }

    /// Runs `f` with the members of `element` as names.
    fn with_element<T>(&mut self, element: Ty, f: impl FnOnce(&mut Self) -> T) -> T {
        let frame = Frame {
            element: Some(element),
            ..Frame::default()
        };
        self.with_frame(frame, f)
    }

    fn deeply<T>(&mut self, deep: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.deep;
        self.deep |= deep;
        let out = f(self);
        self.deep = before;
        out
    }

    fn bind(&mut self, name: &Ident, ty: Ty) {
        if let Some(frame) = self.at.frames.last_mut() {
            frame.names.insert(name.name.clone(), Local::Known(ty, name.span));
        }
    }

    fn find(&self, space: Space, name: &str) -> Found {
        self.p.lookup(self.at.file, &self.at.implied, space, name)
    }

    /// The declaration of `name`, with a finding where it is missing or ambiguous.
    fn need(&mut self, space: Space, name: &Ident) -> Option<DefId> {
        match self.find(space, &name.name) {
            Found::Def(def) => Some(def),
            Found::Ambiguous(defs) => {
                self.ambiguous(name, &defs);
                None
            }
            Found::Space(_) | Found::None => {
                self.unresolved(name);
                None
            }
        }
    }

    fn unresolved(&mut self, name: &Ident) {
        if name.name.is_empty() || self.quiet > 0 {
            return;
        }
        let message = format!("`{}` is not declared here", name.name);
        let mut finding = Diagnostic::error(codes::NAME_UNRESOLVED, name.span, message);
        if let Some((context, root)) = self.context_with(&name.name) {
            finding = finding.with_hint(format!(
                "it is part of `{root}`, and its names stand in the body of `context {context}`: put the `let` there"
            ));
        }
        self.report(finding);
    }

    fn ambiguous(&mut self, name: &Ident, defs: &[DefId]) {
        let mut finding = Diagnostic::error(
            codes::NAME_AMBIGUOUS,
            name.span,
            format!("two wildcard imports bring `{}`", name.name),
        )
        .with_hint("list the one you mean in a `use`");
        for def in defs {
            finding = finding.with_label(self.p.def(*def).span, "one of them");
        }
        self.report(finding);
    }

    /// `a::b` in a name space of declarations; the segments before the last name files.
    fn need_path(&mut self, space: Space, path: &[Ident]) -> Option<DefId> {
        let (last, spaces) = path.split_last()?;
        let Some((first, rest)) = spaces.split_first() else {
            return self.need(space, last);
        };
        let Found::Space(file) = self.find(Space::Value, &first.name) else {
            self.unresolved(first);
            return None;
        };
        if let Some(extra) = rest.first() {
            self.unresolved(extra);
            return None;
        }
        let def = self.p.file(file).declared(space, &last.name).first().copied();
        if def.is_none() {
            self.unresolved(last);
        }
        def
    }

    // ---- circles ------------------------------------------------------------------------------------------------

    /// Functions that call themselves and constants that need themselves, from what each declaration mentions.
    fn circles(&mut self) {
        let ids: Vec<DefId> = self.p.def_ids().collect();
        let edges: Vec<Vec<usize>> = ids
            .iter()
            .map(|def| {
                let mentions = self.mentions.get(def).into_iter().flatten();
                mentions.filter_map(|d| ids.binary_search(d).ok()).collect()
            })
            .collect();
        for group in graph::cycles(&edges) {
            let defs: Vec<DefId> = group.iter().map(|i| ids[*i]).collect();
            self.sigs.circular.extend(&defs);
            let of = |kind| defs.iter().copied().find(|d| self.p.def(*d).kind == kind);
            let declared = [DefKind::Let, DefKind::Module, DefKind::Interface]
                .into_iter()
                .find_map(of);
            let (code, def, what) = if let Some(def) = declared {
                (codes::ELAB_CYCLE, def, "needs itself")
            } else if let Some(def) = of(DefKind::Fn) {
                (codes::EVAL_RECURSION, def, "calls itself")
            } else {
                continue;
            };
            let def = self.p.def(def);
            let names: Vec<&str> = defs.iter().map(|d| self.p.def(*d).name.as_str()).collect();
            let through = if names.len() > 1 {
                format!(" (through {})", names.join(", "))
            } else {
                String::new()
            };
            self.diagnostics.push(Diagnostic::error(
                code,
                def.span,
                format!("`{}` {what}{through}", def.name),
            ));
        }
    }

    // ---- small types ------------------------------------------------------------------------------------------

    fn length(&self) -> Ty {
        self.std
            .length
            .map_or(Ty::Any, |def| Ty::Quantity(self.units.dim(def)))
    }

    fn point(&self) -> Ty {
        Ty::Tuple(Arc::from([self.length(), self.length()]))
    }

    fn expect(&mut self, e: &'p Expr, want: &Ty) -> Ty {
        self.instance = false;
        self.check(e, want)
    }

    fn title(&mut self, title: Option<&'p Expr>) {
        if let (Some(title), Some(text)) = (title, self.std.text) {
            self.expect(title, &Ty::Struct(text, Arc::from([])));
        }
    }

    /// Notes a text that the source states, for the tables to be compared with.
    fn speaks(&mut self, e: &'p Expr) {
        if self.quiet > 0 {
            return;
        }
        let file = self.at.file;
        let of = &mut self.types[file.0 as usize];
        if of.texts.iter().all(|t| t.span != e.span) {
            of.texts.extend(text::written(self.p, &of.refs, file, e));
        }
    }

    fn duplicate(&mut self, name: &ast::Ident, first: Span) {
        self.report(super::program::duplicate(name, first));
    }
}
