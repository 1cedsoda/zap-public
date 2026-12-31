//! What one instance of a module contributes to the design, in its own numbering.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use zap_base::diag::{self, Code, Diagnostic, Fix, Severity, Span};

use super::super::program::{DefId, FileIx, Program};
use super::facts::Facts;
use super::outside::Reads;
use super::patch::{PatchKind, Pattern};
use super::path::Path;
use super::value::{CellRef, Cond, KernelCall, Loc, MeaningRef, PointRef, Sym, Value, Wish};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointRole {
    /// Stands for a point of the caller that an argument brought in; the caller links the two.
    Stub,
    Port,
    Net,
    /// A net of an interface value made in the body.
    Member,
    /// A net of an interface value that is written where it is connected: it is that of the port, without a name.
    InPlace,
    /// Stands for a port of an instance that a transform took out.
    Cut,
}

impl PointRole {
    /// Whether the point has a name in the design; one that stands for another point has none.
    pub fn is_named(self) -> bool {
        !matches!(self, Self::Stub | Self::Cut | Self::InPlace)
    }
}

/// A connection point. Those a caller may name come first: stubs, then ports.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub path: Path,
    /// The connection kind, whose fields the net of the point carries.
    pub kind: DefId,
    pub role: PointRole,
    pub loc: Loc,
    /// `port x: Net = nc`.
    pub unused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CellRole {
    Stub,
    Parameter,
    Out,
    /// A field of an interface value.
    Field,
    /// Stands for a field of an instance that a transform took out.
    Cut,
}

/// A field of the instance (spec 8.2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub path: Path,
    pub role: CellRole,
    pub loc: Loc,
}

/// A value that a patch set.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Patched {
    pub name: Arc<str>,
    pub kind: PatchKind,
    /// The patch as a whole.
    pub patch: Loc,
    /// The part of the patch that says the value, or the value in the function of a transform.
    pub by: Loc,
    /// How many instances above the one that holds the child the patch stands.
    pub up: u32,
}

/// `moved old -> new`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Move {
    pub old: Pattern,
    pub new: Pattern,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Child {
    pub path: Path,
    pub module: DefId,
    /// The `let`.
    pub loc: Loc,
    pub sealed: bool,
    /// Its call has an error; there is no such instance.
    pub broken: bool,
    pub body: Arc<Fragment>,
    /// `fitted: false` marks the components of the instance (spec 10.2).
    pub fitted: bool,
    /// The `SymbolStyle` that a `default Symbol` gives it (spec 14.3).
    pub style: Option<Value>,
    /// The transform that created it or put it in the place of another.
    pub made: Option<Loc>,
    /// The parameters whose value a patch gave; `fitted` and, where another module stands here, `module` are among them.
    pub patched: Vec<Patched>,
}

/// Two points that a statement makes one net.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub a: PointRef,
    pub b: PointRef,
    pub loc: Loc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Narrows {
    Both,
    Left,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Relation {
    pub left: Sym,
    pub right: Sym,
    pub narrows: Narrows,
    pub loc: Loc,
    pub guard: Option<u32>,
    pub because: Option<Arc<str>>,
    /// How many instances above this one the statement stands: more than none for a value a patch gives.
    pub up: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Preference {
    pub cell: CellRef,
    pub wish: Wish,
    /// The set its own statement gives the field.
    pub must: Sym,
    pub loc: Loc,
    pub guard: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Assertion {
    pub condition: Cond,
    pub loc: Loc,
    pub guard: Option<u32>,
    /// What a finding says besides that it does not hold.
    pub because: Option<Arc<str>>,
}

/// A sketch that waits for a later phase.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Waiting {
    pub sketch: Arc<KernelCall>,
    pub loc: Loc,
    /// Where each relation stands.
    pub relations: Vec<Loc>,
    pub guard: Option<u32>,
}
/// A `when` whose condition reads fields.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Guard {
    pub condition: Cond,
    pub loc: Loc,
    /// The guard around it.
    pub outer: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bearer {
    Point(PointRef),
    /// The instance itself: a meaning on the header of its module.
    Instance,
}

/// `is M`, or `can M`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stated {
    pub meaning: MeaningRef,
    pub on: Bearer,
    pub offer: bool,
    pub loc: Loc,
}

/// How a statement accounts for a port of a child without connecting it (spec 7.4).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Match {
    Nc(PointRef, Loc),
    /// Covered by `_: nc`, unless something else connects it.
    Rest(PointRef, Loc),
    /// Named by a statement with an error: neither matched nor open.
    Broken(PointRef),
}

/// A `resolved` parameter of a child (spec 8.1): its argument is read once the fields have settled.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Resolved {
    /// The child and the parameter.
    pub path: Path,
    pub argument: Sym,
    /// The `let` of the child.
    pub loc: Loc,
}

/// What a `title` calls something: the port, net or `out` at a path, or with an empty path the module itself.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Title {
    pub of: Path,
    /// A `Text` of std.
    pub text: Value,
    /// Where it is written, which decides its source language.
    pub file: FileIx,
}
/// The argument of an `assert.undecided` that lists the fields nothing bounds, by path.
pub const OPEN: &str = "open";
/// A finding whose places move with their statements.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Finding {
    pub code: Code,
    pub severity: Severity,
    pub loc: Loc,
    pub message: String,
    pub hint: Option<String>,
    pub labels: Vec<(Loc, String)>,
    pub fix: Option<Fix>,
    /// What a rule reports; two findings of one code at one place become one that names both.
    pub about: Option<Path>,
    /// Of `assert.undecided`: the fields that nothing bounds.
    pub open: Vec<Path>,
}

/// A module elaborated with its arguments. Equal inputs give equal fragments, whoever calls.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fragment {
    pub module: DefId,
    pub points: Vec<Point>,
    /// How many of [`Fragment::points`] a caller may name.
    pub exposed: u32,
    pub cells: Vec<Cell>,
    pub children: Vec<Child>,
    /// The interface values made here, by path: ports, and `let`s that write one.
    pub interfaces: Vec<(Path, DefId)>,
    pub links: Vec<Link>,
    /// Fields that connecting two interface values makes one.
    pub joins: Vec<(CellRef, CellRef, Loc)>,
    pub relations: Vec<Relation>,
    pub preferences: Vec<Preference>,
    pub assertions: Vec<Assertion>,
    /// Sketches that read fields or places; what is wrong with them is known once those are.
    pub sketches: Vec<Waiting>,
    pub guards: Vec<Guard>,
    pub meanings: Vec<Stated>,
    pub matches: Vec<Match>,
    pub facts: Facts,
    pub titles: Vec<Title>,
    /// The parameters, ports and `out`s by name.
    pub members: Vec<(Arc<str>, Value)>,
    /// The parameters whose value a derived module gives.
    pub presets: Vec<Patched>,
    pub findings: Vec<Finding>,
    /// Why the WebAssembly module behind the instance gives nothing. Whoever instantiates it reports this at the instance,
    /// and there is no such instance.
    pub refused: Option<Box<Finding>>,
    /// Two facts with one name: the later statement and the earlier one.
    pub repeated: Vec<(Loc, Loc)>,
    pub resolved: Vec<Resolved>,
    /// For each point the least of [`Fragment::points`] that is the same net inside this instance.
    pub classes: Vec<u32>,
    /// The parameters without a phase-1 value that decide structure, by field number.
    pub needs: Vec<u32>,
    /// Elaborated while a `resolved` parameter has no value: what it says about structure is provisional.
    pub open: bool,
    /// The steps it took (spec 8.7), those of its children included.
    pub steps: u64,
    /// The files read on the way, those of its children and of the constants it uses included.
    pub reads: Reads,
    /// The patches stated here that name a target, which has to exist.
    pub targets: Vec<Loc>,
    pub moves: Vec<Move>,
    /// The patches and moves, from here and from outside, that something in this instance answers to.
    pub used: Vec<Loc>,
    /// The positions of the facts that lowering looks for faults in; the others have none in any design.
    pub(in super::super) doubtful: Derived<Vec<usize>>,
}

/// Something that follows from the value it is kept in, made once somebody asks: no part of what that is compared by.
#[derive(Clone)]
pub(in super::super) struct Derived<T>(OnceLock<T>);

impl<T> Derived<T> {
    pub fn get_or_init(&self, make: impl FnOnce() -> T) -> &T {
        self.0.get_or_init(make)
    }

    pub fn get(&self) -> Option<&T> {
        self.0.get()
    }
}

impl<T> Default for Derived<T> {
    fn default() -> Self {
        Derived(OnceLock::new())
    }
}

impl<T> PartialEq for Derived<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T> Eq for Derived<T> {}

impl<T> Hash for Derived<T> {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

impl<T> fmt::Debug for Derived<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Derived")
    }
}

impl Fragment {
    pub fn new(module: DefId) -> Fragment {
        Fragment {
            module,
            points: Vec::new(),
            exposed: 0,
            cells: Vec::new(),
            children: Vec::new(),
            interfaces: Vec::new(),
            links: Vec::new(),
            joins: Vec::new(),
            relations: Vec::new(),
            preferences: Vec::new(),
            assertions: Vec::new(),
            sketches: Vec::new(),
            guards: Vec::new(),
            meanings: Vec::new(),
            matches: Vec::new(),
            facts: Facts::default(),
            titles: Vec::new(),
            members: Vec::new(),
            presets: Vec::new(),
            findings: Vec::new(),
            refused: None,
            repeated: Vec::new(),
            resolved: Vec::new(),
            classes: Vec::new(),
            needs: Vec::new(),
            open: false,
            steps: 0,
            reads: Reads::new(),
            targets: Vec::new(),
            moves: Vec::new(),
            used: Vec::new(),
            doubtful: Derived::default(),
        }
    }

    pub fn member(&self, name: &str) -> Option<&Value> {
        self.members.iter().find(|(n, _)| &**n == name).map(|(_, v)| v)
    }

    /// The point behind a reference, with its path from this instance.
    pub fn point(&self, point: PointRef) -> Option<(Path, &Point)> {
        match point {
            PointRef::Own(i) => {
                let point = self.points.get(i as usize)?;
                Some((point.path.clone(), point))
            }
            PointRef::Child(child, i) => {
                let child = self.children.get(child as usize)?;
                let point = child.body.points.get(i as usize)?;
                Some((child.path.join(&point.path), point))
            }
        }
    }
}

impl Loc {
    /// `span` relative to the statement of `file` that holds it.
    pub fn of(program: &Program, file: FileIx, span: Span) -> Loc {
        let stmts = &program.file(file).ast.stmts;
        let stmt = stmts.partition_point(|s| s.span.end < span.end);
        let base = stmts.get(stmt).map_or(0, |s| s.span.start);
        Loc {
            file,
            stmt: u32::try_from(stmt).unwrap_or(u32::MAX),
            start: span.start.saturating_sub(base),
            end: span.end.saturating_sub(base),
        }
    }

    pub fn span(&self, program: &Program) -> Span {
        if self.is_patch() {
            let file = program.file(self.file).id;
            return self.patch_span(program).unwrap_or(Span {
                file,
                start: 0,
                end: 0,
            });
        }
        let file = program.file(self.file);
        let base = file.ast.stmts.get(self.stmt as usize).map_or(0, |s| s.span.start);
        Span {
            file: file.id,
            start: base + self.start,
            end: base + self.end,
        }
    }
}

impl Finding {
    pub fn error(code: Code, loc: Loc, message: impl Into<String>) -> Finding {
        Finding {
            code,
            severity: Severity::Error,
            loc,
            message: message.into(),
            hint: None,
            labels: Vec::new(),
            fix: None,
            about: None,
            open: Vec::new(),
        }
    }

    pub fn with_severity(mut self, severity: Severity) -> Finding {
        self.severity = severity;
        self
    }

    pub fn with_label(mut self, loc: Loc, text: impl Into<String>) -> Finding {
        self.labels.push((loc, text.into()));
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Finding {
        self.hint = Some(hint.into());
        self
    }

    pub fn diagnostic(&self, program: &Program) -> Diagnostic {
        let mut out = Diagnostic::error(self.code, self.loc.span(program), self.message.clone());
        out.severity = self.severity;
        out.fixes.extend(self.fix.clone());
        if !self.open.is_empty() {
            let open = self.open.iter().map(|path| diag::Value::path(path.to_string()));
            out = out.with_arg(OPEN, diag::Value::List(open.collect()));
        }
        for (loc, text) in &self.labels {
            out = out.with_label(loc.span(program), text.clone());
        }
        match &self.hint {
            Some(hint) => out.with_hint(hint.clone()),
            None => out,
        }
    }
}
