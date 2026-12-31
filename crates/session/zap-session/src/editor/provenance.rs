//! From what made an item of a scene ([`zap_scene::Source`]) to the statements behind it
//! ([`Provenance`]).
//!
//! The statement of an item is always one of the project: what std, a dependency, a pattern or the function
//! of a transform makes belongs to the statement that led there, and the inner one is kept beside it. An
//! item for which nothing better is known belongs to the root component.
//!
//! Scenes do not carry this: an edit that moves lines would change it for most of the design, and people ask
//! about one item at a time. [`trace`] finds the statements of a whole view as spans, [`Traced`] turns the
//! ones somebody asks for into places in the text.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{FileId, LineIndex, Location, Span};
use zap_base::world::Root;
use zap_build::Build;
use zap_lang::Program;
use zap_lang::project::is_std;
use zap_lang::query::design;
use zap_lang::query::fragment::{Child, PointRole};
use zap_lang::query::origin;
use zap_lang::query::patch::PatchKind;
use zap_lang::query::path::Seg;
use zap_model::fast::FastMap;
use zap_model::{Design, Generated, Netlist, NodeKind, Path, TrackSpec};
use zap_protocol::query::{ItemSource, Query, QueryResult};
use zap_protocol::scene::{Change, ChangeKind, Provenance, Tool, src};
use zap_scene::{Source, SourceId};

use super::codes;
use super::query::{NoAnswer, Texts};

/// The provenance of those of `sources` that `used` names, in id order. On the sheet of a block (`sheet`)
/// a net belongs to the statement that connects it there.
pub fn provenance(
    build: &Build,
    sources: &BTreeMap<SourceId, Source>,
    used: &BTreeSet<SourceId>,
    sheet: &Path,
) -> Vec<(SourceId, Provenance)> {
    trace(build, sources, used, sheet).all(build)
}

/// The statements behind those of `sources` that `used` names. See [`provenance`].
pub fn trace(
    build: &Build,
    sources: &BTreeMap<SourceId, Source>,
    used: &BTreeSet<SourceId>,
    sheet: &Path,
) -> Traced {
    let netlist = build.elaborated().design.netlist();
    trace_in(build, &netlist, sources, used, sheet)
}

/// [`trace`] with the netlist of the design computed already.
pub(crate) fn trace_in(
    build: &Build,
    netlist: &Netlist,
    sources: &BTreeMap<SourceId, Source>,
    used: &BTreeSet<SourceId>,
    sheet: &Path,
) -> Traced {
    let statements = Statements::new(build, netlist, sheet);
    Traced(
        used.iter()
            .filter_map(|id| Some((*id, statements.of(sources.get(id)?)?)))
            .collect(),
    )
}

/// Statements in the order they apply, each once and all of the project.
type Changes = Arc<[(ChangeKind, Span)]>;

/// What is behind one item, as spans.
#[derive(Clone, Debug)]
struct Trace {
    path: String,
    statement: Span,
    inner: Option<Span>,
    tool: Option<Tool>,
    /// The statements that shaped this item, then those that shaped all of its net or part; one may be in both.
    own: Vec<(ChangeKind, Span)>,
    shared: Option<Changes>,
}

impl Trace {
    fn changes(&self) -> impl Iterator<Item = (ChangeKind, Span)> {
        let mut seen = BTreeSet::from([self.statement]);
        let all = self.own.iter().chain(self.shared.iter().flat_map(|s| s.iter()));
        all.copied().filter(move |(_, span)| seen.insert(*span))
    }
}

/// What is behind the items of one view of one build, in id order.
#[derive(Clone, Debug)]
pub struct Traced(Vec<(SourceId, Trace)>);

impl Traced {
    /// Of every item. The connections of a net are listed at each of its items, so this grows with the square of the
    /// largest net: ask for one item, or for [`Traced::sources`], where that is enough.
    pub fn all(&self, build: &Build) -> Vec<(SourceId, Provenance)> {
        let texts = Texts::of(build);
        let mut places = Places::new(&texts);
        let made = self.0.iter();
        made.filter_map(|(id, trace)| Some((*id, places.provenance(trace)?)))
            .collect()
    }

    /// Of the item with this id.
    pub fn of(&self, build: &Build, id: SourceId) -> Option<Provenance> {
        let at = self.0.binary_search_by(|(other, _)| other.cmp(&id)).ok()?;
        Places::new(&Texts::of(build)).provenance(&self.0.get(at)?.1)
    }

    /// Of the object or net called `name`: what a person stated of it before what a tool made.
    pub fn named(&self, build: &Build, name: &str) -> Option<Provenance> {
        let texts = Texts::of(build);
        let mut places = Places::new(&texts);
        let mut find = |automatic: bool| {
            let mut all = self.0.iter().map(|(_, trace)| trace);
            all.find_map(|t| {
                (t.path == name && t.tool.is_some() == automatic)
                    .then(|| places.provenance(t))
                    .flatten()
            })
        };
        find(false).or_else(|| find(true))
    }

    /// The path and the statement of every item, for a drawing that leaves the editor.
    pub fn sources(&self, build: &Build) -> Vec<ItemSource> {
        let texts = Texts::of(build);
        let mut places = Places::new(&texts);
        let mut known: FastMap<Span, Option<String>> = FastMap::default();
        let made = self.0.iter().filter_map(|(id, trace)| {
            let src = known
                .entry(trace.statement)
                .or_insert_with(|| places.location(trace.statement).map(|at| src(&at)));
            Some(ItemSource {
                id: id.0,
                path: trace.path.clone(),
                src: src.clone()?,
            })
        });
        made.collect()
    }

    /// The items that the statement around `byte` of `file` made or shaped: of all statements there the innermost,
    /// so an entry of a port block stands for its connection and the rest of the `let` for the part.
    pub fn made_by(&self, build: &Build, file: &str, byte: u32) -> Vec<SourceId> {
        let texts = Texts::of(build);
        let mut places = Places::new(&texts);
        let mut around = |span: Span| {
            if !(span.start <= byte && byte <= span.end) || texts.name(span.file) != Some(file) {
                return None;
            }
            let (start, end) = places.range(span)?;
            (start <= byte && byte <= end).then_some(end - start)
        };
        // Items of one net or part share the list: asked once.
        let mut shared: FastMap<*const (ChangeKind, Span), Option<u32>> = FastMap::default();
        let mut best = u32::MAX;
        let mut out = Vec::new();
        for (id, trace) in &self.0 {
            // An outline nobody stated belongs to the whole module: a cursor on any blank line is no question
            // about it.
            if trace.tool == Some(Tool::Outline) {
                continue;
            }
            let own = std::iter::once(trace.statement)
                .chain(trace.inner)
                .chain(trace.own.iter().map(|(_, span)| *span));
            let own = own.filter_map(&mut around).min();
            let list = trace.shared.as_ref().and_then(|list| {
                let spans = list.iter().map(|(_, span)| *span);
                *shared
                    .entry(list.as_ptr())
                    .or_insert_with(|| spans.filter_map(&mut around).min())
            });
            let Some(size) = own.into_iter().chain(list).min() else {
                continue;
            };
            if size < best {
                best = size;
                out.clear();
            }
            if size == best {
                out.push(*id);
            }
        }
        out
    }
}

/// The statement that made one thing on the board.
pub(crate) fn of_source(build: &Build, source: Source) -> Option<Provenance> {
    let id = source.id();
    let traced = trace(build, &[(id, source)].into(), &[id].into(), &Path::root());
    traced.of(build, id)
}
/// The answer to `query`, one of those about the items of a view ([`Query::view`]).
pub(crate) fn answer(traced: &Traced, build: &Build, query: &Query) -> Result<QueryResult, NoAnswer> {
    let bad = |message: &str| NoAnswer::new(codes::BAD_QUERY, message);
    Ok(match query {
        Query::Provenance { item, name, .. } => {
            let made = match (item, name) {
                (Some(item), None) => {
                    let id = item
                        .parse()
                        .map_err(|_| bad("`item` is the number of a source"))?;
                    traced.of(build, SourceId(id))
                }
                (None, Some(name)) => traced.named(build, name),
                _ => return Err(bad("either `item` or `name` says what is meant")),
            };
            QueryResult::Provenance(made.into_iter().collect())
        }
        Query::MadeBy { file, byte, .. } => {
            let made = traced.made_by(build, file, *byte);
            QueryResult::MadeBy(made.into_iter().map(|id| id.0).collect())
        }
        Query::Sources { .. } => QueryResult::Sources(traced.sources(build)),
        _ => return Err(bad("the query is not about the items of a view")),
    })
}

/// Spans as places in the texts.
pub(crate) struct Places<'a> {
    texts: &'a Texts,
    lines: BTreeMap<FileId, LineIndex<'a>>,
}

impl<'a> Places<'a> {
    pub(crate) fn new(texts: &'a Texts) -> Places<'a> {
        Places {
            texts,
            lines: BTreeMap::new(),
        }
    }

    fn lines(&mut self, file: FileId) -> Option<&LineIndex<'a>> {
        if let std::collections::btree_map::Entry::Vacant(slot) = self.lines.entry(file) {
            slot.insert(LineIndex::new(self.texts.text(file)?));
        }
        self.lines.get(&file)
    }

    /// The bytes of the statement at `span`.
    fn range(&mut self, span: Span) -> Option<(u32, u32)> {
        let index = self.lines(span.file)?;
        let bytes = |offset: u32| u32::try_from(index.clamp(offset)).unwrap_or(u32::MAX);
        let (start, end) = (bytes(span.start), bytes(span.end));
        Some((start, end.max(start)))
    }

    pub(crate) fn location(&mut self, span: Span) -> Option<Location> {
        let name = self.texts.name(span.file)?;
        let (start, end) = self.range(span)?;
        let index = self.lines(span.file)?;
        Some(Location {
            file: name.to_owned(),
            start: Some(index.line_col(start)),
            end: Some(index.line_col(end)),
            start_byte: start,
            end_byte: end,
        })
    }

    fn provenance(&mut self, trace: &Trace) -> Option<Provenance> {
        Some(Provenance {
            path: trace.path.clone(),
            statement: self.location(trace.statement)?,
            inner: trace
                .inner
                .filter(|s| *s != trace.statement)
                .and_then(|span| self.location(span)),
            tool: trace.tool.clone(),
            changes: trace
                .changes()
                .filter_map(|(kind, span)| {
                    Some(Change {
                        kind,
                        at: self.location(span)?,
                    })
                })
                .collect(),
        })
    }
}

/// A net connection of the model: its ends and its statement.
struct Joined<'a> {
    a: &'a Path,
    b: &'a Path,
    span: Span,
}

/// The connections and the statements of one net.
#[derive(Default)]
struct NetStatements<'a> {
    /// The connections, the ones that say most about the net on this sheet first.
    joined: Vec<Joined<'a>>,
    declared: Vec<Span>,
    /// The wires, then the labels.
    drawn: Vec<Span>,
}

/// The statements of one build, indexed for asking about many items.
struct Statements<'a> {
    build: &'a Build,
    design: &'a Design,
    netlist: &'a Netlist,
    sheet: &'a Path,
    /// By the index of the net.
    nets: Vec<NetStatements<'a>>,
    /// Where the connections that end at a pin are among those of its net.
    ends: FastMap<&'a Path, Vec<usize>>,
    /// The first `route .. auto` of each net that has one, by its index.
    routed: FastMap<usize, Span>,
    tracks: FastMap<&'a Path, &'a TrackSpec>,
    constraints: FastMap<&'a Path, Vec<Span>>,
    /// How the instance around each instance states it, and the instance itself.
    program: &'a Program,

    children: FastMap<Path, &'a Child>,
    instances: FastMap<Path, &'a design::Instance>,
    // What many items ask alike.
    in_project: RefCell<BTreeMap<FileId, bool>>,
    placed: RefCell<FastMap<Path, Behind>>,
    of_part: RefCell<FastMap<Path, Changes>>,
    of_net: RefCell<FastMap<usize, Changes>>,
}

/// What is behind something: the statement of the project, the inner one it led to.
type Behind = (Span, Option<Span>);

/// The net points at `path`: itself, or the members of an interface port.
fn points<'a>(design: &'a Design, path: &'a Path) -> impl Iterator<Item = &'a Path> {
    let from = design.nodes().range(path.clone()..);
    from.map(|(at, _)| at).take_while(move |at| at.starts_with(path))
}

impl<'a> Statements<'a> {
    fn new(build: &'a Build, netlist: &'a Netlist, sheet: &'a Path) -> Statements<'a> {
        let e = build.elaborated();
        let design = &e.design;
        let mut out = Statements {
            build,
            design,
            netlist,
            sheet,
            nets: Vec::new(),
            ends: FastMap::default(),
            routed: FastMap::default(),
            tracks: FastMap::default(),
            constraints: FastMap::default(),
            program: &build.checked().checked.program,
            children: FastMap::default(),
            instances: FastMap::default(),
            in_project: RefCell::default(),
            placed: RefCell::default(),
            of_part: RefCell::default(),
            of_net: RefCell::default(),
        };
        if let Some(design) = build.design() {
            for instance in &design.instances {
                let here = zap_lang::facts::model_path(&instance.path);
                for child in &instance.fragment.children {
                    let at = here.join(&zap_lang::facts::model_path(&child.path));
                    out.children.insert(at, child);
                }
                out.instances.insert(here, instance);
            }
        }
        let mut nets: Vec<NetStatements<'a>> = Vec::new();
        nets.resize_with(netlist.nets().len(), NetStatements::default);
        let mut add = |at: &Path, to: &mut dyn FnMut(&mut NetStatements<'a>)| {
            if let Some(net) = netlist.index_of(at).and_then(|i| nets.get_mut(i)) {
                to(net);
            }
        };
        for link in design.net_links() {
            add(&link.a, &mut |net| {
                net.joined.push(Joined {
                    a: &link.a,
                    b: &link.b,
                    span: link.span,
                });
            });
        }
        for (path, node) in design.nodes() {
            if matches!(node.kind, NodeKind::Net | NodeKind::Port) {
                add(path, &mut |net| net.declared.push(node.span));
            }
        }
        for wire in &e.schematic.wires {
            // A wire between interface ports draws every member.
            for point in points(design, &wire.from) {
                add(point, &mut |net| {
                    if net.drawn.last() != Some(&wire.span) {
                        net.drawn.push(wire.span);
                    }
                });
            }
        }
        for label in &e.schematic.labels {
            add(&label.target, &mut |net| net.drawn.push(label.span));
        }
        for net in &mut nets {
            net.joined.sort_by_cached_key(|j| out.rank(j));
            for (i, j) in net.joined.iter().enumerate() {
                out.ends.entry(j.a).or_default().push(i);
                out.ends.entry(j.b).or_default().push(i);
            }
        }
        out.nets = nets;
        for spec in &e.layout.autoroutes {
            if let Some(net) = spec.net.as_ref().and_then(|n| netlist.index_of(n)) {
                out.routed.entry(net).or_insert(spec.span);
            }
        }
        for track in &e.layout.tracks {
            out.tracks.entry(&track.path).or_insert(track);
        }
        for constraint in &e.layout.constraints {
            for path in constraint.rule.movable() {
                out.constraints.entry(path).or_default().push(constraint.span);
            }
        }
        out
    }

    /// Smaller is better: a statement of the project, inside the sheet, close to it.
    fn rank(&self, j: &Joined<'_>) -> (bool, bool, usize, Span) {
        let inside = j.a.starts_with(self.sheet) && j.b.starts_with(self.sheet);
        let depth = j.a.segments().len().min(j.b.segments().len());
        (!self.is_project(j.span), !inside, depth, j.span)
    }

    fn is_project(&self, span: Span) -> bool {
        let of_file = || {
            let path = self.build.world().path(span.file);
            path.is_some_and(|p| p.root == Root::Project && !is_std(&p.path))
        };
        !span.is_detached()
            && *self
                .in_project
                .borrow_mut()
                .entry(span.file)
                .or_insert_with(of_file)
    }

    /// `all` as [`Changes`]: those of the project, each once.
    fn changes(&self, all: impl Iterator<Item = (ChangeKind, Span)>) -> Changes {
        let mut seen = BTreeSet::new();
        all.filter(|(_, span)| self.is_project(*span) && seen.insert(*span))
            .collect()
    }

    // ---- what is behind an object ----------------------------------------------------------------------

    /// The instance `path` is or lies in.
    fn instance_at(&self, path: &Path) -> Path {
        let mut at = path.clone();
        while self.design.instance(&at).is_none() {
            match at.parent() {
                Some(parent) => at = parent,
                None => return Path::root(),
            }
        }
        at
    }

    /// What made the instance at `path` other than the statement that names it: a transform, or the
    /// statement that ran a pattern.
    fn made(&self, path: &Path) -> Option<Span> {
        let loc = self.children.get(path)?.made?;
        Some(origin::statement(self.program, loc).map_or(loc.span(self.program), |s| s.statement))
    }

    /// What is behind something in the instance `scope` that the statement `own` states; without one, behind
    /// the instance itself.
    fn behind(&self, scope: &Path, own: Option<Span>) -> Behind {
        let own = own.filter(|s| !s.is_detached());
        if let Some(span) = own
            && self.is_project(span)
        {
            return (span, None);
        }
        let scope = self.instance_at(scope);
        let known = self.placed.borrow().get(&scope).copied();
        let (statement, inner) = known.unwrap_or_else(|| {
            let found = self.behind_instance(&scope);
            self.placed.borrow_mut().insert(scope, found);
            found
        });
        (statement, own.or(inner))
    }

    /// What is behind the instance at `scope`.
    fn behind_instance(&self, scope: &Path) -> Behind {
        let mut inner = None;
        let mut at = Some(scope.clone());
        while let Some(path) = at {
            let said = self.design.instance(&path).map(|i| i.span);
            for span in self.made(&path).into_iter().chain(said) {
                if self.is_project(span) {
                    let named = said.filter(|s| *s != span && !s.is_detached());
                    return (span, inner.or(named));
                }
                if !span.is_detached() {
                    inner = inner.or(said);
                }
            }
            at = path.parent().map(|p| self.instance_at(&p));
            if path.is_root() {
                break;
            }
        }
        // A root out of std, like a panel: the context names it.
        let context = self.build.context_statement().filter(|s| self.is_project(*s));
        let start = || Span::new(self.build.root(), 0, 0);
        (context.unwrap_or_else(start), inner)
    }

    /// The innermost instance around both ends of a connection, whose body may state it.
    fn around(&self, j: &Joined<'_>) -> Path {
        let mut at = self.instance_at(j.a);
        while !j.b.starts_with(&at) {
            match at.parent() {
                Some(parent) => at = parent,
                None => return Path::root(),
            }
        }
        self.instance_at(&at)
    }

    /// What declares the port of a sheet's component.
    fn port(&self, path: &Path) -> Option<Span> {
        let owner = self.instance_at(&path.parent()?);
        if let Some(instance) = self.instances.get(&owner) {
            let name = path.segments().get(owner.segments().len())?.to_string();
            let mut points = instance.fragment.points.iter();
            let point = points.find(|p| {
                p.role == PointRole::Port
                    && matches!(p.path.segs().first(), Some(Seg::Name(n)) if **n == *name)
            })?;
            return Some(point.loc.span(self.program));
        }
        let mut at = Some(path.clone());
        while let Some(path) = at.filter(|p| *p != owner) {
            if let Some(object) = self.design.objects().get(&path) {
                return Some(object.span);
            }
            at = path.parent();
        }
        None
    }

    // ---- what changed it -------------------------------------------------------------------------------

    /// The statements that place, patch or override the instance at `path`.
    fn changes_of(&self, path: &Path) -> Changes {
        if let Some(known) = self.of_part.borrow().get(path) {
            return Arc::clone(known);
        }
        let e = self.build.elaborated();
        let mut out = Vec::new();
        if let Some(child) = self.children.get(path) {
            for patched in &child.patched {
                if let Some(stated) = origin::stated(self.program, patched) {
                    let kind = match stated.kind {
                        PatchKind::Default => ChangeKind::Default,
                        PatchKind::Preset => ChangeKind::Preset,
                        PatchKind::Transform => ChangeKind::Transform,
                        PatchKind::Override => ChangeKind::Override,
                    };
                    out.push((kind, stated.statement));
                }
            }
        }
        let board = e.placements.get(path).map(|p| p.span);
        let pose = e.layout.poses.get(path).map(|p| p.span);
        let rules = self.constraints.get(path).into_iter().flatten().copied();
        let symbol = e.schematic.placements.get(path).map(|p| p.span);
        let near = e.schematic.near.get(path).map(|n| n.span);
        let placed = board
            .into_iter()
            .chain(pose)
            .chain(rules)
            .chain(symbol)
            .chain(near);
        out.extend(placed.map(|span| (ChangeKind::Place, span)));
        let found = self.changes(out.into_iter());
        self.of_part.borrow_mut().insert(path.clone(), Arc::clone(&found));
        found
    }

    /// The statements that declare, join and draw the net with this index.
    fn changes_of_net(&self, net: usize) -> Option<Changes> {
        if let Some(known) = self.of_net.borrow().get(&net) {
            return Some(Arc::clone(known));
        }
        let of = self.nets.get(net)?;
        let declared = of.declared.iter().map(|span| (ChangeKind::Declare, *span));
        let joined = of.joined.iter().map(|j| (ChangeKind::Connect, j.span));
        let drawn = of.drawn.iter().map(|span| (ChangeKind::Place, *span));
        let found = self.changes(declared.chain(joined).chain(drawn));
        self.of_net.borrow_mut().insert(net, Arc::clone(&found));
        Some(found)
    }

    // ---- items -----------------------------------------------------------------------------------------

    /// The index of the net a sheet calls `name`: by its own name, or by the port it comes in through.
    fn net_index(&self, name: &str) -> Option<usize> {
        self.netlist
            .index_named(name)
            .or_else(|| self.netlist.index_of(&Path::parse(name)?))
    }

    fn net(&self, found: Option<usize>) -> Behind {
        if let Some(j) = found.and_then(|n| self.nets.get(n)?.joined.first()) {
            return self.behind(&self.around(j), Some(j.span));
        }
        let net = found.and_then(|n| self.netlist.nets().get(n));
        let Some(path) = net.map(|n| n.pins.first().unwrap_or(&n.name_path)) else {
            return self.behind(&Path::root(), None);
        };
        self.behind(path, self.design.nodes().get(path).map(|n| n.span))
    }

    fn autoroute(&self, net: Option<usize>) -> Behind {
        let specs = &self.build.elaborated().layout.autoroutes;
        let own = net.and_then(|n| self.routed.get(&n)).copied();
        let spec = own.or_else(|| {
            let any = specs.iter().find(|s| s.net.is_none());
            any.or_else(|| specs.first()).map(|s| s.span)
        });
        self.behind(&Path::root(), spec)
    }

    /// The nets the interface port `port` carries, in the order of their names.
    fn carried(&self, port: &Path) -> Vec<usize> {
        let mut nets: Vec<usize> = points(self.design, port)
            .filter_map(|p| self.netlist.index_of(p))
            .collect();
        nets.sort_by_key(|n| self.netlist.nets().get(*n).map(|net| net.name.as_str()));
        nets.dedup();
        nets
    }

    /// The connections of its net that end at `pin`.
    fn joined_at(&self, pin: &Path) -> impl Iterator<Item = &Joined<'a>> {
        let net = self.netlist.index_of(pin).and_then(|i| self.nets.get(i));
        let at = self.ends.get(pin).into_iter().flatten();
        at.filter_map(move |i| net?.joined.get(*i))
    }

    fn of(&self, source: &Source) -> Option<Trace> {
        let e = self.build.elaborated();
        let mut tool = None;
        let mut own = Vec::new();
        let mut shared = None;
        let (path, behind) = match source {
            Source::Instance(path) => {
                let at = self.instance_at(path);
                shared = Some(self.changes_of(&at));
                (path.to_string(), self.behind(&at, None))
            }
            Source::Pin(path) => {
                let at = self.instance_at(path);
                let here = self.joined_at(path).filter(|j| self.is_project(j.span));
                own.extend(here.map(|j| (ChangeKind::Connect, j.span)));
                shared = Some(self.changes_of(&at));
                (path.to_string(), self.behind(&at, None))
            }
            Source::Port(path) => {
                let owner = path.parent().unwrap_or_else(Path::root);
                let declared = self.port(path);
                shared = self.netlist.index_of(path).and_then(|n| self.changes_of_net(n));
                (path.to_string(), self.behind(&owner, declared))
            }
            Source::Net(name) => {
                let net = self.net_index(name);
                shared = net.and_then(|n| self.changes_of_net(n));
                (name.clone(), self.net(net))
            }
            Source::Bus(port) => {
                let nets = self.carried(port);
                let of_nets = nets.iter().filter_map(|n| self.changes_of_net(*n));
                own.extend(of_nets.flat_map(|changes| changes.to_vec()));
                let behind = match nets.first() {
                    Some(net) => self.net(Some(*net)),
                    None => self.behind(port, None),
                };
                (port.to_string(), behind)
            }
            Source::Joint { pin, net: name } => {
                let net = self.netlist.index_named(name);
                let same = net.is_some() && self.netlist.index_of(pin) == net;
                let behind = match self.joined_at(pin).next().filter(|_| same) {
                    Some(j) => self.behind(&self.around(j), Some(j.span)),
                    None => self.net(self.net_index(name)),
                };
                shared = net.and_then(|n| self.changes_of_net(n));
                (name.clone(), behind)
            }
            Source::Open(pin) => {
                let marked = self.design.nodes().get(pin).and_then(|n| n.nc);
                (pin.to_string(), self.behind(pin, marked))
            }
            Source::Board => {
                let stated = e.layout.outline.as_ref().map(|(_, span)| *span);
                if stated.is_none() {
                    tool = Some(Tool::Outline);
                }
                (String::new(), self.behind(&Path::root(), stated))
            }
            Source::Track(path) => {
                let track = self.tracks.get(path)?;
                (path.to_string(), self.behind(&track.instance, Some(track.span)))
            }
            Source::Zone(index) => {
                let zone = e.layout.zones.get(*index)?;
                let net = self.netlist.net_of(&zone.net);
                let name = net.map_or_else(|| zone.net.to_string(), |n| n.name.clone());
                (name, self.behind(&zone.instance, Some(zone.span)))
            }
            Source::Artwork(index) => {
                let shape = e.layout.artwork.get(*index)?;
                (
                    shape.instance.to_string(),
                    self.behind(&shape.instance, Some(shape.span)),
                )
            }
            Source::Generated(index) => {
                let of = e.layout.generated.get(*index)?;
                let name = |net: &Path| {
                    let known = self.netlist.net_of(net);
                    known.map_or_else(|| net.to_string(), |n| n.name.clone())
                };
                tool = Some(match &of.makes {
                    Generated::Teardrops(_) => Tool::Teardrops,
                    Generated::Fence(spec) => Tool::Fence { net: name(&spec.net) },
                    Generated::Stitching(spec) => Tool::Stitching { net: name(&spec.net) },
                });
                (of.instance.to_string(), self.behind(&of.instance, Some(of.span)))
            }
            Source::Dimension(index) => {
                let of = e.dimensions.get(*index)?;
                (of.instance.to_string(), self.behind(&of.instance, Some(of.span)))
            }
            Source::Room(index) => {
                let of = e.layout.rooms.get(*index)?;
                (of.subject.to_string(), self.behind(&of.instance, Some(of.span)))
            }
            Source::Router(name) | Source::FanOut(name) => {
                let net = self.netlist.index_named(name);
                tool = Some(match source {
                    Source::Router(_) => Tool::Router { net: name.clone() },
                    _ => Tool::FanOut { net: name.clone() },
                });
                shared = net.and_then(|n| self.changes_of_net(n));
                (name.clone(), self.autoroute(net))
            }
            Source::Copper(name) => (name.clone(), self.net(self.net_index(name))),
            Source::Affinity(index) => {
                let affinity = e.affinities.get(*index)?;
                let purpose = affinity.purpose.and_then(|i| e.purposes.get(i));
                let subject = affinity
                    .subjects()
                    .first()
                    .map_or_else(String::new, |p| p.to_string());
                let own = purpose.map_or(affinity.span, |p| p.span);
                let (statement, inner) = self.behind(&affinity.scope, Some(own));
                let implied = purpose.map(|_| affinity.span).filter(|s| *s != statement);
                (subject, (statement, inner.or(implied)))
            }
            // Its finding says where it is.
            Source::Finding(_) => return None,
        };
        let (statement, inner) = behind;
        Some(Trace {
            path,
            statement,
            inner,
            tool,
            own,
            shared,
        })
    }
}
