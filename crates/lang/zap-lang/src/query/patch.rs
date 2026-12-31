//! Patches (spec sections 8.10 and 8.11) as data: a selector, an operation and the statement that says so.
//!
//! A patch is stated in one scope and reaches everything below it. It travels in the arguments of a module
//! ([`Args::patches`](super::eval::Args)), the outermost scope first, with its selector relative to the instance it
//! arrives at. So an instance is elaborated once with everything said about its inside, equal instances under equal
//! patches share a fragment, and a tool that wants to patch a design from outside puts patches into the arguments of
//! the root.

use std::fmt;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{Change, ExprKind, ModuleBody, Record, StmtKind};

use super::super::program::{DefId, FileIx, Program};
use super::facts::{Identity, Subject};
use super::fragment::Patched;
use super::path::{Key, Path, Seg};
use super::value::{Callable, Domain, Loc, ModuleValue, Refs, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PatchKind {
    Default,
    Override,
    Transform,
    /// An entry of a derived module.
    Preset,
}

impl PatchKind {
    pub fn name(self) -> &'static str {
        match self {
            PatchKind::Default => "default",
            PatchKind::Override => "override",
            PatchKind::Transform => "transform",
            PatchKind::Preset => "derived module",
        }
    }
}

/// One segment of a written path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Name(Arc<str>),
    /// `#decouple`: what a transform made.
    Made(Arc<str>),
    Key(Key),
    /// `[*]`.
    Any,
    /// `[1..3]`, without the end.
    Range(i64, i64),
}

/// A path with patterns for keys. A collection without a key stands for all its elements.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pattern(pub Vec<Part>);

/// How a pattern meets the path of an instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    No,
    Here,
    /// It names something inside: the rest of it.
    Below(Pattern),
}

impl Pattern {
    /// The pattern of exactly one path.
    pub fn exact(path: &Path) -> Pattern {
        let part = |seg: &Seg| match seg {
            Seg::Name(n) => Part::Name(Arc::clone(n)),
            Seg::Made(n) => Part::Made(Arc::clone(n)),
            Seg::Key(k) => Part::Key(k.clone()),
        };
        Pattern(path.segs().iter().map(part).collect())
    }

    /// How many parts the whole of `path` takes; `None` if they differ or the pattern ends before it.
    fn consume(&self, path: &Path) -> Option<usize> {
        let mut at = 0;
        for seg in path.segs() {
            let part = self.0.get(at);
            let hit = match (seg, part) {
                (Seg::Name(a), Some(Part::Name(b))) | (Seg::Made(a), Some(Part::Made(b))) => a == b,
                (Seg::Key(_), Some(Part::Any)) => true,
                (Seg::Key(a), Some(Part::Key(b))) => a == b,
                (Seg::Key(Key::Int(i)), Some(Part::Range(from, to))) => from <= i && i < to,
                (Seg::Key(_), Some(Part::Range(..))) => false,
                // `ch.led` for `ch[*].led`.
                (Seg::Key(_), _) => continue,
                _ => false,
            };
            if !hit {
                return None;
            }
            at += 1;
        }
        Some(at)
    }

    pub fn against(&self, path: &Path) -> Hit {
        match self.consume(path) {
            None => Hit::No,
            Some(at) if at == self.0.len() => Hit::Here,
            Some(at) => match self.0.get(at) {
                // What a transform made for an instance stands beside it.
                Some(Part::Name(_)) => Hit::Below(Pattern(self.0[at..].to_vec())),
                _ => Hit::No,
            },
        }
    }

    /// The one path the pattern names; `None` where a key is open.
    pub fn exact_path(&self) -> Option<Path> {
        self.0.iter().try_fold(Path::root(), |path, part| {
            Some(match part {
                Part::Name(name) => path.child(Arc::clone(name)),
                Part::Made(name) => path.made(Arc::clone(name)),
                Part::Key(key) => path.key(key.clone()),
                Part::Any | Part::Range(..) => return None,
            })
        })
    }

    /// Whether the pattern names `path` or something around it.
    pub fn covers(&self, path: &Path) -> bool {
        let mut at = 0;
        for seg in path.segs() {
            let Some(part) = self.0.get(at) else { return true };
            let hit = match (seg, part) {
                (Seg::Name(a), Part::Name(b)) | (Seg::Made(a), Part::Made(b)) => a == b,
                (Seg::Key(_), Part::Any) => true,
                (Seg::Key(a), Part::Key(b)) => a == b,
                (Seg::Key(Key::Int(i)), Part::Range(from, to)) => from <= i && i < to,
                (Seg::Key(_), Part::Range(..)) => false,
                (Seg::Key(_), _) => continue,
                _ => false,
            };
            if !hit {
                return false;
            }
            at += 1;
        }
        at == self.0.len()
    }

    /// The pattern with `old` at its start replaced by `new`.
    pub fn moved(&self, old: &Pattern, new: &Pattern) -> Option<Pattern> {
        let rest = self.0.strip_prefix(&*old.0)?;
        Some(Pattern(new.0.iter().chain(rest).cloned().collect()))
    }

    pub fn join(&self, below: Part) -> Pattern {
        Pattern(self.0.iter().cloned().chain([below]).collect())
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, part) in self.0.iter().enumerate() {
            match part {
                Part::Name(name) if i == 0 => f.write_str(name)?,
                Part::Name(name) => write!(f, ".{name}")?,
                Part::Made(name) => write!(f, "#{name}")?,
                Part::Key(key) => write!(f, "[{key}]")?,
                Part::Any => f.write_str("[*]")?,
                Part::Range(from, to) => write!(f, "[{from}..{to}]")?,
            }
        }
        Ok(())
    }
}

/// What a patch applies to, relative to one instance.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Selector {
    Nothing,
    /// `instances`, `ports`, `pins` or `nets`.
    Domain(Domain),
    /// Instances of a module and of modules derived from it.
    Module(DefId),
    Path(Pattern),
    /// The instances below a path.
    Inside(Pattern),
    Where(Arc<Selector>, Callable),
    Union(Arc<Selector>, Arc<Selector>),
    Minus(Arc<Selector>, Arc<Selector>),
    Common(Arc<Selector>, Arc<Selector>),
}

impl Selector {
    /// The selector as the instance at `path` reads it, for what is inside; [`Selector::Nothing`] if nothing is.
    pub fn below(&self, path: &Path, to: &mut dyn Refs) -> Selector {
        let two = |a: &Selector, b: &Selector, to: &mut dyn Refs| (a.below(path, to), b.below(path, to));
        match self {
            Selector::Nothing => Selector::Nothing,
            Selector::Domain(_) | Selector::Module(_) => self.clone(),
            Selector::Path(p) => match p.against(path) {
                Hit::Below(rest) => Selector::Path(rest),
                _ => Selector::Nothing,
            },
            Selector::Inside(p) => match p.against(path) {
                Hit::Below(rest) => Selector::Inside(rest),
                Hit::Here => Selector::Domain(Domain::Instances),
                Hit::No => Selector::Nothing,
            },
            Selector::Where(of, f) => match of.below(path, to) {
                Selector::Nothing => Selector::Nothing,
                of => Selector::Where(Arc::new(of), f.map_refs(to)),
            },
            Selector::Union(a, b) => match two(a, b, to) {
                (Selector::Nothing, s) | (s, Selector::Nothing) => s,
                (a, b) => Selector::Union(Arc::new(a), Arc::new(b)),
            },
            Selector::Minus(a, b) => match two(a, b, to) {
                (Selector::Nothing, _) => Selector::Nothing,
                (s, Selector::Nothing) => s,
                (a, b) => Selector::Minus(Arc::new(a), Arc::new(b)),
            },
            Selector::Common(a, b) => match two(a, b, to) {
                (Selector::Nothing, _) | (_, Selector::Nothing) => Selector::Nothing,
                (a, b) => Selector::Common(Arc::new(a), Arc::new(b)),
            },
        }
    }

    /// It names its targets, so naming nothing is a mistake; a query may match nothing.
    pub fn names(&self) -> bool {
        match self {
            Selector::Path(_) | Selector::Inside(_) => true,
            Selector::Where(..) | Selector::Domain(_) | Selector::Module(_) | Selector::Nothing => false,
            Selector::Union(a, b) => a.names() && b.names(),
            Selector::Minus(a, _) | Selector::Common(a, _) => a.names(),
        }
    }

    pub fn has_condition(&self) -> bool {
        match self {
            Selector::Where(..) => true,
            Selector::Union(a, b) | Selector::Minus(a, b) | Selector::Common(a, b) => {
                a.has_condition() || b.has_condition()
            }
            _ => false,
        }
    }

    /// It selects connection points.
    pub fn of_points(&self) -> bool {
        match self {
            Selector::Domain(d) => matches!(d, Domain::Ports | Domain::Pins | Domain::Nets),
            Selector::Where(of, _) => of.of_points(),
            Selector::Union(a, b) => a.of_points() || b.of_points(),
            Selector::Minus(a, _) | Selector::Common(a, _) => a.of_points(),
            _ => false,
        }
    }
}

/// A value for a parameter or field, with the place that says so.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Setting {
    pub name: Arc<str>,
    pub value: Value,
    pub entry: Loc,
}

/// The identity of a fact as written: `layout::place@t(b: u)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactPattern {
    pub facet: Option<Arc<str>>,
    pub name: Arc<str>,
    /// As [`Subject`] prints it: the names in it are those of the instance that states the fact.
    pub subject: Option<Arc<str>>,
    pub keys: Vec<(Arc<str>, Arc<str>)>,
}

impl FactPattern {
    pub fn matches(&self, facet: &str, identity: &Identity) -> bool {
        if self.facet.as_ref().is_some_and(|f| **f != *facet) {
            return false;
        }
        match identity {
            Identity::Named(path) => {
                self.subject.is_none() && self.keys.is_empty() && *path == Path::name(Arc::clone(&self.name))
            }
            Identity::Site(site) => {
                site.function == self.name
                    && site.subject.as_ref().map(Subject::to_string).as_deref() == self.subject.as_deref()
                    && self.keys.iter().all(|(name, value)| {
                        let same = |v: &Option<Arc<str>>| v.as_ref().is_none_or(|v| v == value);
                        site.keys.iter().any(|(n, v)| n == name && same(v))
                    })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Default {
        module: DefId,
        settings: Vec<Setting>,
        filter: Option<Callable>,
    },
    Set {
        target: Selector,
        settings: Vec<Setting>,
    },
    Replace {
        target: Selector,
        by: ModuleValue,
        entry: Loc,
    },
    /// The definition of a part in an earlier library layer of the context.
    Library {
        from: DefId,
        by: DefId,
    },
    Fact {
        /// The instance that states it.
        at: Pattern,
        fact: FactPattern,
        settings: Vec<Setting>,
    },
    Disconnect(Pattern, Pattern),
    /// Without a function what it selects is left out.
    Rewrite {
        target: Selector,
        function: Option<Callable>,
        /// A step of `transform all`, which selects the scope and not its parts.
        whole: bool,
    },
    /// `transform all`: the function gets the content of the scope, and what it gives back becomes steps of the two
    /// kinds around this one.
    Whole(Callable),
    /// Cuts the nets at ports and puts a two-port part between.
    Series {
        ports: Selector,
        by: ModuleValue,
        function: Arc<str>,
    },
    /// `waive("sealed.patch", at: ..)`.
    Unseal(Pattern),
    /// The part that selection chose for the instance at a path.
    Chosen {
        at: Pattern,
        by: DefId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Patch {
    /// The statement, by its number in its module ([`Loc::patch`]).
    pub loc: Loc,
    /// How many instances above the one that reads it the statement stands.
    pub up: u32,
    /// It came through a `sealed let` from outside.
    pub sealed: bool,
    pub kind: PatchKind,
    pub what: What,
}

impl Patch {
    /// The scope that states it: two patches of one scope have no order.
    pub fn scope(&self) -> (FileIx, u32, u32) {
        (self.loc.file, self.loc.stmt, self.up)
    }

    /// The note that the patch gives a value, by its part at `by`.
    pub fn sets(&self, name: Arc<str>, by: Loc) -> Patched {
        Patched {
            name,
            kind: self.kind,
            patch: self.loc.part(At::Whole),
            by,
            up: self.up,
        }
    }
    /// The patch as the instance at `path` gets it, for what is inside; `None` if it has nothing to say there. `part`:
    /// the instance has none of its own.
    pub fn below(&self, path: &Path, part: bool, to: &mut dyn Refs) -> Option<Patch> {
        let rest = |p: &Pattern| match p.against(path) {
            Hit::Below(rest) => Some(rest),
            _ => None,
        };
        let within = |target: &Selector, to: &mut dyn Refs| match target.below(path, to) {
            Selector::Nothing => None,
            _ if part => None,
            target => Some(target),
        };
        let what = match &self.what {
            What::Default { .. } | What::Library { .. } | What::Chosen { .. } if part => return None,
            What::Library { .. } => self.what.clone(),
            What::Chosen { at, by } => What::Chosen {
                at: rest(at)?,
                by: *by,
            },
            What::Default {
                module,
                settings,
                filter,
            } => What::Default {
                module: *module,
                settings: moved(settings, to),
                filter: filter.as_ref().map(|f| f.map_refs(to)),
            },
            What::Set { target, settings } => What::Set {
                target: within(target, to)?,
                settings: moved(settings, to),
            },
            What::Replace { target, by, entry } => What::Replace {
                target: within(target, to)?,
                by: by.map_refs(to),
                entry: *entry,
            },
            What::Fact { at, fact, settings } => What::Fact {
                at: match at.against(path) {
                    Hit::Here => Pattern::default(),
                    Hit::Below(rest) if !part => rest,
                    _ => return None,
                },
                fact: fact.clone(),
                settings: moved(settings, to),
            },
            What::Disconnect(a, b) => What::Disconnect(rest(a)?, rest(b)?),
            What::Whole(_) | What::Rewrite { function: None, .. } => return None,
            What::Rewrite {
                target,
                function,
                whole,
            } => What::Rewrite {
                target: within(target, to)?,
                function: function.as_ref().map(|f| f.map_refs(to)),
                whole: *whole,
            },
            What::Series { ports, by, function } => What::Series {
                ports: within(ports, to)?,
                by: by.map_refs(to),
                function: Arc::clone(function),
            },
            What::Unseal(p) => What::Unseal(rest(p)?),
        };
        Some(Patch {
            up: self.up + 1,
            what,
            ..self.clone()
        })
    }

    /// Whether it names something that has to exist.
    pub fn needs_target(&self) -> bool {
        match &self.what {
            What::Set { target, .. } | What::Replace { target, .. } => target.names(),
            What::Rewrite { target, whole, .. } => !whole && target.names(),
            What::Fact { .. } | What::Disconnect(..) => true,
            What::Default { .. }
            | What::Library { .. }
            | What::Chosen { .. }
            | What::Whole(_)
            | What::Series { .. }
            | What::Unseal(_) => false,
        }
    }

    /// The values the patch brings along, for keys.
    pub fn values(&self, each: &mut dyn FnMut(&Value), functions: &mut dyn FnMut(&Callable)) {
        fn conditions(s: &Selector, f: &mut dyn FnMut(&Callable)) {
            match s {
                Selector::Where(of, c) => {
                    f(c);
                    conditions(of, f);
                }
                Selector::Union(a, b) | Selector::Minus(a, b) | Selector::Common(a, b) => {
                    conditions(a, f);
                    conditions(b, f);
                }
                _ => {}
            }
        }
        match &self.what {
            What::Default { settings, filter, .. } => {
                settings.iter().for_each(|s| each(&s.value));
                filter.iter().for_each(functions);
            }
            What::Set { target, settings } => {
                settings.iter().for_each(|s| each(&s.value));
                conditions(target, functions);
            }
            What::Replace { target, by, .. } => {
                each(&Value::Module(Arc::new(by.clone())));
                conditions(target, functions);
            }
            // What the module says is part of what the patch says.
            What::Library { by, .. } | What::Chosen { by, .. } => {
                each(&Value::Module(Arc::new(ModuleValue {
                    def: *by,
                    args: Vec::new(),
                })))
            }
            What::Fact { settings, .. } => settings.iter().for_each(|s| each(&s.value)),
            What::Rewrite { target, function, .. } => {
                function.iter().for_each(&mut *functions);
                conditions(target, functions);
            }
            What::Whole(f) => functions(f),
            What::Series { ports, by, .. } => {
                each(&Value::Module(Arc::new(by.clone())));
                conditions(ports, functions);
            }
            What::Disconnect(..) | What::Unseal(_) => {}
        }
    }
}

fn moved(settings: &[Setting], to: &mut dyn Refs) -> Vec<Setting> {
    let one = |s: &Setting| Setting {
        value: s.value.map_refs(to),
        ..s.clone()
    };
    settings.iter().map(one).collect()
}

// ---- places ---------------------------------------------------------------------------------------------------------

/// The parts of a patch statement that a place can mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Whole,
    Target,
    /// The function of a `transform`, the module that replaces another.
    By,
    /// An entry of the record, an argument of a `default`.
    Entry(u32),
}

/// Marks [`Loc::start`] as the number of a patch. No file is that long.
const PATCH: u32 = 1 << 31;

impl Loc {
    /// A place in the patch with the number `n` of the declaration `stmt`. It stays the same while the text around the
    /// patch changes, so what the patch reaches need not be elaborated again.
    pub fn patch(file: FileIx, stmt: u32, n: u32, at: At) -> Loc {
        Loc {
            file,
            stmt,
            start: PATCH | n,
            end: match at {
                At::Whole => 0,
                At::Target => 1,
                At::By => 2,
                At::Entry(i) => 3 + i,
            },
        }
    }

    /// The same patch at another part.
    pub fn part(self, at: At) -> Loc {
        Loc::patch(self.file, self.stmt, self.start & !PATCH, at)
    }

    pub fn is_patch(&self) -> bool {
        self.start & PATCH != 0
    }

    /// The number of the patch in its declaration and the part of it that this place means.
    pub fn as_patch(self) -> Option<(u32, At)> {
        let at = match self.end {
            0 => At::Whole,
            1 => At::Target,
            2 => At::By,
            i => At::Entry(i - 3),
        };
        self.is_patch().then_some((self.start & !PATCH, at))
    }
    pub(super) fn patch_span(&self, program: &Program) -> Option<Span> {
        let stmt = program.file(self.file).ast.stmts.get(self.stmt as usize)?;
        if let StmtKind::Module(m) = &stmt.kind
            && let ModuleBody::Derived(e) = &m.body
        {
            let ExprKind::With { record, .. } = &e.kind else {
                return Some(e.span);
            };
            return Some(self.entry(record).unwrap_or(record.span));
        }
        let all = super::walk::patches(stmt);
        let of = all.get((self.start & !PATCH) as usize)?;
        let part = match (&of.kind, self.end) {
            (_, 0) => None,
            (StmtKind::Override { target, .. } | StmtKind::Transform { target, .. }, 1) => Some(target.span),
            (StmtKind::Override { change, .. }, 2) => match change {
                Change::Replace(e) => Some(e.span),
                Change::Set(record) => Some(record.span),
            },
            (StmtKind::Transform { function, .. }, 2) => Some(function.span),
            (
                StmtKind::Override {
                    change: Change::Set(record),
                    ..
                },
                _,
            ) => self.entry(record),
            (StmtKind::Default { call, .. }, 1) => Some(call.span),
            (StmtKind::Default { call, .. }, i) if i >= 3 => match &call.kind {
                ExprKind::Call { args, .. } => args.get(i as usize - 3).map(|a| a.span),
                _ => None,
            },
            _ => None,
        };
        Some(part.unwrap_or(of.span))
    }

    fn entry(&self, record: &Record) -> Option<Span> {
        let i = (self.end as usize).checked_sub(3)?;
        record.entries.get(i).map(|e| e.span)
    }
}
