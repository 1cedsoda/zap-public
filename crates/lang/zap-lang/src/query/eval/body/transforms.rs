//! Transforms (spec section 8.11): what they make of the children of an instance that is elaborated and patched.
//!
//! A step reaches the direct children here and travels on into each of them, so a scope and an instance far below it run
//! the same code. The steps of the instance itself come first, then those from outside, the innermost scope first. What
//! a step made is only seen by the steps after it.

use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::{Severity, Span};
use zap_syntax::ast::{Record, StmtKind};

use super::super::super::super::codes as front;
use super::super::super::codes;
use super::super::super::fragment::{
    Bearer, Cell, CellRole, Finding, Fragment, Link, Match, Point, PointRole, Preference, Relation, Resolved,
};
use super::super::super::patch::{At, Patch, Pattern, Selector, What};
use super::super::super::path::{Key, Path};
use super::super::super::quantity::Quantity;
use super::super::super::value::{
    Callable, CellRef, Copy, Domain, Loc, ModuleValue, Phase, PointRef, Query, Refs, Struct, Sym, Value,
};
use super::super::{Eval, named_entry};
use super::patches::Who;
use super::{Given, Kid, State};

/// The function of a transform while it runs.
#[derive(Clone)]
pub(in super::super) struct Making {
    /// What it was called for; its objects are named after it.
    base: Path,
    loc: Loc,
    /// The function whose body runs.
    pub function: Arc<str>,
    subject: Value,
    /// The subject stands alone in a statement, so it stays.
    kept: bool,
}

/// What the call of a child states in this instance. It is kept apart until the end: a transform may call again.
#[derive(Default)]
pub(super) struct Said {
    pub relations: Vec<Relation>,
    pub preferences: Vec<Preference>,
    pub links: Vec<Link>,
    pub joins: Vec<(CellRef, CellRef, Loc)>,
    pub resolved: Vec<Resolved>,
}

impl<'a> Eval<'a, '_> {
    // ---- the steps ----------------------------------------------------------------------------------------------------------

    /// The steps of this instance in the order they run.
    fn steps(&mut self) -> Vec<Rc<Patch>> {
        if let Some(steps) = &self.body.steps {
            return steps.clone();
        }
        // Whoever asks while they are found is made by one of them.
        self.body.steps = Some(Vec::new());
        let mut out: Vec<Rc<Patch>> = Vec::new();
        for i in 0..self.body.own.len() {
            if !matches!(self.body.own[i].stmt.kind, StmtKind::Transform { .. }) {
                continue;
            }
            for p in self.own(i) {
                let What::Whole(f) = &p.what else {
                    out.push(p);
                    continue;
                };
                let first = self.body.kids.len();
                let made = self.whole(f, &p);
                out.extend(
                    made.into_iter()
                        .map(|what| Rc::new(Patch { what, ..(*p).clone() })),
                );
                let from = out.len();
                self.body.kids[first..].iter_mut().for_each(|k| k.from = from);
            }
        }
        let outside = self.body.outer.iter();
        out.extend(
            outside
                .filter(|p| matches!(p.what, What::Rewrite { .. } | What::Series { .. }))
                .cloned(),
        );
        self.body.steps = Some(out.clone());
        out
    }

    /// `transform all: f`: the steps that `f` applies to the content of the scope.
    fn whole(&mut self, f: &Callable, p: &Rc<Patch>) -> Vec<What> {
        let content = Value::Content(Arc::from([]));
        let (value, kept) = self.make_with(f, content, Path::root(), p);
        match value.plain() {
            Value::Content(steps) => return steps.to_vec(),
            Value::Error => return Vec::new(),
            v if self.is_fragment(v) => self.emit(&value, p.loc),
            _ => {
                self.no_result(p);
                return Vec::new();
            }
        }
        if kept {
            return Vec::new();
        }
        vec![What::Rewrite {
            target: Selector::Domain(Domain::Instances),
            function: None,
            whole: true,
        }]
    }

    /// The steps that go on into a child.
    pub(super) fn steps_at(&mut self, child: usize) -> Vec<Rc<Patch>> {
        let steps = self.steps();
        let from = self.body.kids[child].from.min(steps.len());
        steps[from..].to_vec()
    }

    /// Runs the steps on what stands directly in this instance.
    pub(super) fn transform_all(&mut self) {
        let steps = self.steps();
        for (n, p) in steps.iter().enumerate() {
            match &p.what {
                What::Rewrite {
                    target,
                    function,
                    whole,
                } => {
                    if target.of_points() {
                        if let Some(f) = function {
                            self.transform_points(target, f, p, n);
                        }
                    } else {
                        self.transform_kids(target, function.as_ref(), *whole, p, n);
                    }
                }
                What::Series { ports, by, function } => self.insert_series(ports, by, function, p, n),
                _ => {}
            }
        }
    }

    fn transform_kids(
        &mut self,
        target: &Selector,
        f: Option<&Callable>,
        whole: bool,
        p: &Rc<Patch>,
        n: usize,
    ) {
        let mut child = 0;
        let mut end = self.body.kids.len();
        while child < end {
            let kid = &self.body.kids[child];
            if kid.from > n || kid.body.is_none() || !self.hits(target, Who::Kid(child), p) {
                child += 1;
                continue;
            }
            let all = self.patches_at(child);
            if self.is_sealed(child, p, &all) {
                let path = self.body.kids[child].path.clone();
                self.report_sealed(&path, p);
                child += 1;
                continue;
            }
            if !whole {
                self.note_overlap(child, p);
            }
            let Some(f) = f else {
                self.remove(child, p, self.out.links.len());
                end -= 1;
                continue;
            };
            let base = self.body.kids[child].path.clone();
            let subject = Value::Instance(u32::try_from(child).unwrap_or(u32::MAX));
            let links = self.out.links.len();
            let first = self.body.kids.len();
            let (value, kept) = self.make_with(f, subject.clone(), base, p);
            self.body.kids[first..].iter_mut().for_each(|k| k.from = n + 1);
            match value.plain() {
                Value::Error => {}
                v if *v == subject => {}
                Value::Copy(copy) if copy.child as usize == child => self.apply_copy(child, copy, p),
                Value::Module(by) => {
                    self.exchange(child, by, p, p.loc.part(At::By));
                    let kid = &mut self.body.kids[child];
                    kid.from = n + 1;
                    kid.made = Some(p.loc);
                    self.rebuild(child, p);
                }
                v if self.is_fragment(v) => {
                    self.emit(&value, p.loc);
                    if !kept {
                        self.remove(child, p, links);
                        end -= 1;
                        continue;
                    }
                }
                _ => self.no_result(p),
            }
            child += 1;
        }
    }

    fn transform_points(&mut self, target: &Selector, f: &Callable, p: &Rc<Patch>, n: usize) {
        let mut all: Vec<Who> = self
            .ports_before(n)
            .into_iter()
            .map(|(kid, i)| Who::Port(kid, i))
            .collect();
        let own = self.out.points.iter().enumerate();
        let own = own.filter(|(_, q)| q.role.is_named());
        all.extend(own.filter_map(|(i, _)| Some(Who::Net(u32::try_from(i).ok()?))));
        for who in all {
            if !self.hits(target, who, p) {
                continue;
            }
            let point = match who {
                Who::Port(kid, i) => PointRef::Child(u32::try_from(kid).unwrap_or(u32::MAX), i),
                Who::Net(i) => PointRef::Own(i),
                Who::Kid(_) => continue,
            };
            let base = self.point_path(point).unwrap_or_default();
            let first = self.body.kids.len();
            let subject = Value::Point(point);
            let (value, _) = self.make_with(f, subject.clone(), base, p);
            self.body.kids[first..].iter_mut().for_each(|k| k.from = n + 1);
            if *value.plain() == subject || value.is_error() {
                continue;
            }
            if self.is_fragment(&value) {
                self.emit(&value, p.loc);
            } else {
                self.no_result(p);
            }
        }
    }

    /// The ports of the children that were there before step `n`.
    fn ports_before(&self, n: usize) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        for (at, kid) in self.body.kids.iter().enumerate().filter(|(_, k)| k.from <= n) {
            let points = kid.body.iter().flat_map(|b| b.points.iter().enumerate());
            let ports = points.filter(|(_, p)| p.role == PointRole::Port);
            out.extend(ports.filter_map(|(i, _)| Some((at, u32::try_from(i).ok()?))));
        }
        out
    }

    fn note_overlap(&mut self, child: usize, p: &Patch) {
        let kid = &mut self.body.kids[child];
        let earlier = kid
            .touched
            .iter()
            .find(|(scope, loc)| *scope == p.scope() && *loc != p.loc);
        let earlier = earlier.map(|(_, loc)| *loc);
        kid.touched.push((p.scope(), p.loc));
        if let Some(earlier) = earlier {
            let message = format!(
                "`{}` is changed by an earlier transform of this scope too",
                kid.path
            );
            let finding = Finding::error(codes::TRANSFORM_OVERLAP, p.loc, message);
            let finding = finding
                .with_severity(Severity::Warning)
                .with_label(earlier, "the earlier one");
            self.out.findings.push(finding);
        }
    }

    fn no_result(&mut self, p: &Patch) {
        let message =
            "the function gives back neither the instance, a copy of it, a module call nor a fragment";
        self.out
            .findings
            .push(Finding::error(front::TYPE_MISMATCH, p.loc.part(At::By), message));
    }

    /// A block gives an empty list, a call that states facts gives them.
    fn is_fragment(&self, value: &Value) -> bool {
        match value.plain() {
            Value::List(items) => items.iter().all(|v| self.is_fragment(v)),
            Value::Map(entries) => entries.iter().all(|(_, v)| self.is_fragment(v)),
            Value::Struct(s) | Value::Fact(_, s) => self.w.facet(s.def).is_some(),
            Value::Instance(_) => true,
            _ => false,
        }
    }

    // ---- running the function -------------------------------------------------------------------------------------------------

    /// Calls the function of a transform; also whether the subject stays by a statement of its own.
    fn make_with(&mut self, f: &Callable, subject: Value, base: Path, p: &Patch) -> (Value, bool) {
        let function = match f {
            Callable::Fn(def) => self.w.name(*def).into(),
            // `transform` is a keyword: nobody could write the path of what it made.
            _ => "lambda".into(),
        };
        let making = Making {
            base,
            loc: p.loc,
            function,
            subject: subject.clone(),
            kept: false,
        };
        let outer = self.body.making.replace(making);
        let code = std::mem::replace(&mut self.body.code, true);
        let value = self.apply(f, &[subject], Span::DETACHED);
        self.body.code = code;
        let kept = std::mem::replace(&mut self.body.making, outer).is_some_and(|m| m.kept);
        (value, kept)
    }

    pub(in super::super) fn note_kept(&mut self, value: &Value) {
        if let Some(making) = &mut self.body.making {
            making.kept |= making.subject == *value;
        }
    }

    /// Where an object of a `let` stands: beside what the transform was called for.
    pub(super) fn made_path(&self, path: Path) -> Path {
        match &self.body.making {
            Some(m) => m.base.made(Arc::clone(&m.function)).join(&path),
            None => path,
        }
    }

    pub(super) fn made_by(&self) -> Option<Loc> {
        self.body.making.as_ref().map(|m| m.loc)
    }

    /// `c with { v_rated: .. }` in the function of a transform.
    pub(in super::super) fn copy(&mut self, of: &Value, record: &'a Record) -> Option<Value> {
        let loc = self.body.making.as_ref()?.loc;
        let (child, mut settings, mut inside) = match of.plain() {
            Value::Instance(child) => (*child, Vec::new(), Vec::new()),
            Value::Copy(c) => (c.child, c.settings.clone(), c.inside.clone()),
            _ => return None,
        };
        let (more, below) = self.record_patches(record, Some(&Pattern::default()), loc);
        for mut s in more {
            // The function may stand anywhere: a value is said where it is written, not at the statement.
            let entry = (s.entry.end as usize)
                .checked_sub(3)
                .and_then(|i| record.entries.get(i));
            if let Some((_, value)) = entry.and_then(named_entry) {
                s.entry = self.w.loc(self.file, value.span);
            }
            settings.retain(|old| old.name != s.name);
            settings.push(s);
        }
        inside.extend(below.into_iter().map(|(_, what)| what));
        Some(Value::Copy(Arc::new(Copy {
            child,
            settings,
            inside,
        })))
    }

    /// `f.replace(T, g)` and `f.insert_series(ps, M(..))`.
    pub(in super::super) fn content_method(&mut self, steps: &[What], name: &str, args: &[Value]) -> Value {
        let [target, by] = args else { return Value::Error };
        let target = self.selector_of(target);
        let step = match (name, by.plain()) {
            ("replace", Value::Function(f)) => What::Rewrite {
                target,
                function: Some(self.carried(f)),
                whole: true,
            },
            ("insert_series", Value::Module(by)) => What::Series {
                ports: target,
                by: (**by).clone(),
                function: match &self.body.making {
                    Some(m) => Arc::clone(&m.function),
                    None => return Value::Error,
                },
            },
            _ => return Value::Error,
        };
        Value::Content(steps.iter().cloned().chain([step]).collect())
    }

    /// The elements of a query over the pins of an instance, which a transform may ask for at once.
    pub(in super::super) fn elements_now(&mut self, value: &Value) -> Option<Vec<(Key, Value)>> {
        self.body.making.as_ref()?;
        let Value::Query(q) = value.plain() else {
            return None;
        };
        let found = self.query_now(q)?;
        Some(
            found
                .into_iter()
                .enumerate()
                .map(|(i, v)| (Key::index(i), v))
                .collect(),
        )
    }

    fn query_now(&mut self, q: &Query) -> Option<Vec<Value>> {
        match q {
            Query::Items(items) => Some(items.to_vec()),
            Query::Of(domain @ (Domain::Pins | Domain::Ports), of) => {
                let Value::Instance(child) = of.plain() else {
                    return None;
                };
                let body = self.body.kids.get(*child as usize)?.body.as_ref()?;
                // The pins of a block are those of the parts inside, which have no name here.
                if *domain == Domain::Pins && !self.w.is_component(body.module) {
                    return None;
                }
                let ports = body
                    .points
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.role == PointRole::Port);
                ports
                    .map(|(i, _)| Some(Value::Point(PointRef::Child(*child, u32::try_from(i).ok()?))))
                    .collect()
            }
            Query::Where(of, f) => {
                let mut out = Vec::new();
                for v in self.query_now(of)? {
                    let who = match &v {
                        Value::Point(PointRef::Child(kid, i)) => Who::Port(*kid as usize, *i),
                        Value::Point(PointRef::Own(i)) => Who::Net(*i),
                        Value::Instance(kid) => Who::Kid(*kid as usize),
                        _ => return None,
                    };
                    if self.matches_now(f, who) == Some(true) {
                        out.push(v);
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    // ---- other children --------------------------------------------------------------------------------------------------------

    /// Gives a child another module with its arguments.
    pub(super) fn exchange(&mut self, child: usize, by: &ModuleValue, p: &Patch, entry: Loc) {
        let kid = &mut self.body.kids[child];
        kid.module = Some(Some((by.def, Vec::new())));
        kid.known = None;
        kid.given = arguments(by, p, entry);
        kid.patched = vec![p.sets("module".into(), entry)];
        kid.patched
            .extend(kid.given.iter().map(|g| p.sets(Arc::clone(&g.name), entry)));
    }

    fn apply_copy(&mut self, child: usize, copy: &Copy, p: &Rc<Patch>) {
        let Some(def) = self.kid_module(child).map(|(def, _)| def) else {
            return;
        };
        let Some(sig) = self.w.signatures.modules.get(&def).cloned() else {
            return;
        };
        for s in &copy.settings {
            if !self.may_set(def, &sig, s) {
                continue;
            }
            let fitted = (&*s.name == "fitted" && sig.param("fitted").is_none())
                .then(|| self.cond(&s.value).and_then(|c| c.known()))
                .flatten();
            let kid = &mut self.body.kids[child];
            kid.patched.retain(|q| q.name != s.name);
            kid.patched.push(p.sets(Arc::clone(&s.name), s.entry));
            if let Some(fitted) = fitted {
                kid.fitted = fitted;
                continue;
            }
            kid.given.retain(|g| g.name != s.name);
            kid.given.push(Given {
                name: Arc::clone(&s.name),
                value: s.value.clone(),
                loc: s.entry,
                up: p.up,
            });
        }
        // The inside is relative to the child already: as if a scope around said it.
        let inside = copy.inside.iter().map(|what| Patch {
            what: what.clone(),
            up: p.up + 1,
            ..(**p).clone()
        });
        self.body.kids[child].inside.extend(inside);
        self.rebuild(child, p);
    }

    /// Elaborates a child again with its new module and arguments, and leads what names its ports to the new ones.
    fn rebuild(&mut self, child: usize, p: &Patch) {
        let Some(old) = self.body.kids[child].body.clone() else {
            return;
        };
        self.body.kids[child].state = State::Pending;
        self.build(child);
        let Some(new) = self.body.kids[child].body.clone() else {
            self.body.kids[child].body = Some(old);
            return;
        };
        let index = u32::try_from(child).unwrap_or(u32::MAX);
        let same = |a: &Fragment, b: &Fragment| {
            a.points.len() == b.points.len()
                && a.cells.len() == b.cells.len()
                && a.points
                    .iter()
                    .zip(&b.points)
                    .all(|(a, b)| (&a.path, a.role) == (&b.path, b.role))
                && a.cells
                    .iter()
                    .zip(&b.cells)
                    .all(|(a, b)| (&a.path, a.role) == (&b.path, b.role))
        };
        if same(&old, &new) {
            return;
        }
        let path = self.body.kids[child].path.clone();
        let mut lost = Vec::new();
        let mut points = Vec::with_capacity(old.points.len());
        for (i, point) in old.points.iter().enumerate() {
            let successor = |q: &Point| q.path == point.path && q.role == point.role && q.kind == point.kind;
            let found = new
                .points
                .iter()
                .position(successor)
                .filter(|_| point.role != PointRole::Stub);
            points.push(match found.and_then(|i| u32::try_from(i).ok()) {
                Some(i) => PointRef::Child(index, i),
                None => {
                    lost.push(PointRef::Child(index, u32::try_from(i).unwrap_or(u32::MAX)));
                    self.cut_point(&path, point)
                }
            });
        }
        let mut cells = Vec::with_capacity(old.cells.len());
        for cell in &old.cells {
            let successor = |q: &Cell| q.path == cell.path && q.role == cell.role;
            let found = new
                .cells
                .iter()
                .position(successor)
                .filter(|_| cell.role != CellRole::Stub);
            cells.push(match found.and_then(|i| u32::try_from(i).ok()) {
                Some(i) => CellRef::Child(index, i),
                None => self.cut_cell(&path, cell),
            });
        }
        self.unmatched(&path, &lost, p, 0..self.out.links.len());
        self.lead(&Lead {
            child: index,
            points,
            cells,
            gone: false,
        });
    }

    /// Takes a child out. What was connected to it has to be connected to something the function made, by a link from
    /// `links` on.
    fn remove(&mut self, child: usize, p: &Patch, links: usize) {
        let kid = &self.body.kids[child];
        let path = kid.path.clone();
        let Some(old) = kid.body.clone() else { return };
        let index = u32::try_from(child).unwrap_or(u32::MAX);
        let made: Vec<PointRef> = self.out.links[links..].iter().flat_map(|l| [l.a, l.b]).collect();
        let all = (0..old.points.len()).filter_map(|i| Some(PointRef::Child(index, u32::try_from(i).ok()?)));
        let lost: Vec<PointRef> = all.filter(|q| !made.contains(q)).collect();
        self.unmatched(&path, &lost, p, 0..links);
        let points = old.points.iter().map(|q| self.cut_point(&path, q)).collect();
        let cells = old.cells.iter().map(|c| self.cut_cell(&path, c)).collect();
        self.body.kids.remove(child);
        self.lead(&Lead {
            child: index,
            points,
            cells,
            gone: true,
        });
    }

    /// Reports the connected ones of these ports.
    fn unmatched(&mut self, path: &Path, lost: &[PointRef], p: &Patch, links: std::ops::Range<usize>) {
        let cut: Vec<Link> = self.out.links[links]
            .iter()
            .filter(|l| lost.contains(&l.a) || lost.contains(&l.b))
            .copied()
            .collect();
        if cut.is_empty() {
            return;
        }
        let ends = cut.iter().flat_map(|l| [l.a, l.b]);
        let mut names: Vec<String> = ends
            .clone()
            .filter(|q| lost.contains(q))
            .filter_map(|q| Some(self.point_path(q)?.below(path)?.to_string()))
            .collect();
        names.sort();
        names.dedup();
        self.out.matches.extend(ends.map(Match::Broken));
        let message = format!(
            "nothing takes over the connections of `{path}` at {}",
            names.join(", ")
        );
        self.out
            .findings
            .push(Finding::error(codes::TRANSFORM_UNMATCHED, p.loc, message));
    }

    fn cut_point(&mut self, path: &Path, of: &Point) -> PointRef {
        let index = u32::try_from(self.out.points.len()).unwrap_or(u32::MAX);
        self.out.points.push(Point {
            path: path.join(&of.path),
            role: PointRole::Cut,
            ..of.clone()
        });
        PointRef::Own(index)
    }

    fn cut_cell(&mut self, path: &Path, of: &Cell) -> CellRef {
        CellRef::Own(self.cell(path.join(&of.path), CellRole::Cut, of.loc))
    }

    fn insert_series(
        &mut self,
        ports: &Selector,
        by: &ModuleValue,
        function: &Arc<str>,
        p: &Rc<Patch>,
        n: usize,
    ) {
        for (host, i) in self.ports_before(n) {
            let port = PointRef::Child(u32::try_from(host).unwrap_or(u32::MAX), i);
            let linked = self.out.links.iter().any(|l| l.a == port || l.b == port);
            if !linked || !self.hits(ports, Who::Port(host, i), p) {
                continue;
            }
            let all = self.patches_at(host);
            let path = self.body.kids[host].path.clone();
            if self.is_sealed(host, p, &all) {
                self.report_sealed(&path, p);
                continue;
            }
            let Some(name) = self.point_path(port).and_then(|q| q.below(&path)) else {
                continue;
            };
            let Some(part) = self.add_part(host, path.made(Arc::clone(function)).join(&name), by, p, n)
            else {
                continue;
            };
            let points = self.body.kids[part]
                .body
                .iter()
                .flat_map(|b| b.points.iter().enumerate());
            let ends: Vec<u32> = points
                .filter(|(_, q)| q.role == PointRole::Port)
                .filter_map(|(i, _)| u32::try_from(i).ok())
                .collect();
            let [a, b] = ends.as_slice() else {
                let message = format!(
                    "`{}` needs exactly two ports to stand in a net",
                    self.w.name(by.def)
                );
                self.out
                    .findings
                    .push(Finding::error(front::TYPE_MISMATCH, p.loc.part(At::By), message));
                self.body.kids.truncate(part);
                return;
            };
            let part = u32::try_from(part).unwrap_or(u32::MAX);
            let (near, far) = (PointRef::Child(part, *b), PointRef::Child(part, *a));
            for link in &mut self.out.links {
                for end in [&mut link.a, &mut link.b] {
                    if *end == port {
                        *end = far;
                    }
                }
            }
            self.out.links.push(Link {
                a: near,
                b: port,
                loc: p.loc,
            });
        }
    }

    /// Creates an instance for a step, where the child `host` stands.
    fn add_part(&mut self, host: usize, path: Path, by: &ModuleValue, p: &Patch, n: usize) -> Option<usize> {
        if let Some(first) = self.body.claim(&path, p.loc) {
            let message = format!("there is already an object `{path}`");
            let finding = Finding::error(codes::GEN_DUPLICATE_PATH, p.loc, message);
            self.out.findings.push(finding.with_label(first, "the first one"));
            return None;
        }
        let of = &self.body.kids[host];
        let kid = Kid {
            path,
            stmt: p.loc,
            index: of.index.clone(),
            withs: of.withs.clone(),
            module: Some(Some((by.def, Vec::new()))),
            state: State::Pending,
            body: None,
            given: arguments(by, p, p.loc.part(At::By)),
            made: Some(p.loc),
            from: n + 1,
            written: true,
            ..super::built(Path::root(), p.loc, of.call, of.file, by.def, None)
        };
        let at = self.body.kids.len();
        self.body.kids.push(kid);
        self.build(at);
        if self.body.kids[at].body.is_none() {
            self.body.kids.pop();
            return None;
        }
        Some(at)
    }

    // ---- references -------------------------------------------------------------------------------------------------------------

    /// Follows a child that got other ports or is gone, in everything that names it.
    fn lead(&mut self, to: &Lead) {
        let mut refs = to.clone();
        let out = &mut self.out;
        for l in &mut out.links {
            (l.a, l.b) = (to.point_at(l.a), to.point_at(l.b));
        }
        for (a, b, _) in &mut out.joins {
            (*a, *b) = (to.cell_at(*a), to.cell_at(*b));
        }
        for m in &mut out.matches {
            match m {
                Match::Nc(q, _) | Match::Rest(q, _) | Match::Broken(q) => *q = to.point_at(*q),
            }
        }
        for m in &mut out.meanings {
            if let Bearer::Point(q) = &mut m.on {
                *q = to.point_at(*q);
            }
        }
        to.relations(&mut out.relations, &mut out.preferences);
        for a in &mut out.assertions {
            a.condition = a.condition.map_refs(&mut refs);
        }
        for g in &mut out.guards {
            g.condition = g.condition.map_refs(&mut refs);
        }
        out.facts
            .update(|f| f.value = Arc::new(f.value.map_refs(&mut refs)));
        for asked in &mut self.body.asked {
            asked.query = asked.query.map_refs(&mut refs);
        }
        for (_, v) in &mut out.members {
            *v = v.map_refs(&mut refs);
        }
        for v in self.locals.values_mut() {
            *v = v.map_refs(&mut refs);
        }
        for assign in &mut self.body.assigns {
            if to.gone && assign.child > to.child {
                assign.child -= 1;
            }
            assign.value = assign.value.map_refs(&mut refs);
        }
        for (at, kid) in self.body.kids.iter_mut().enumerate() {
            for g in &mut kid.given {
                g.value = g.value.map_refs(&mut refs);
            }
            // What the changed child says has been said anew.
            if !to.gone && at == to.child as usize {
                continue;
            }
            let said = &mut kid.said;
            to.relations(&mut said.relations, &mut said.preferences);
            for l in &mut said.links {
                (l.a, l.b) = (to.point_at(l.a), to.point_at(l.b));
            }
            for (a, b, _) in &mut said.joins {
                (*a, *b) = (to.cell_at(*a), to.cell_at(*b));
            }
            for r in &mut said.resolved {
                r.argument = r.argument.map_refs(&mut refs);
            }
        }
    }

    /// Adds what the calls of the children state, once no transform changes them any more.
    pub(super) fn flush_said(&mut self) {
        for kid in &mut self.body.kids {
            let said = std::mem::take(&mut kid.said);
            self.out.relations.extend(said.relations);
            self.out.preferences.extend(said.preferences);
            self.out.links.extend(said.links);
            self.out.joins.extend(said.joins);
            self.out.resolved.extend(said.resolved);
        }
    }
}

fn arguments(by: &ModuleValue, p: &Patch, loc: Loc) -> Vec<Given> {
    let given = |(name, value): &(Arc<str>, Value)| Given {
        name: Arc::clone(name),
        value: value.clone(),
        loc,
        up: p.up,
    };
    by.args.iter().map(given).collect()
}

/// Where the references to one child go.
#[derive(Clone)]
struct Lead {
    child: u32,
    /// By the old numbers.
    points: Vec<PointRef>,
    cells: Vec<CellRef>,
    /// It is taken out: those after it move up.
    gone: bool,
}

impl Lead {
    fn index(&self, child: u32) -> u32 {
        child - u32::from(self.gone && child > self.child)
    }

    fn point_at(&self, point: PointRef) -> PointRef {
        match point {
            PointRef::Child(c, i) if c == self.child => self.points.get(i as usize).copied().unwrap_or(point),
            PointRef::Child(c, i) => PointRef::Child(self.index(c), i),
            own => own,
        }
    }

    fn cell_at(&self, cell: CellRef) -> CellRef {
        match cell {
            CellRef::Child(c, i) if c == self.child => self.cells.get(i as usize).copied().unwrap_or(cell),
            CellRef::Child(c, i) => CellRef::Child(self.index(c), i),
            CellRef::Net(point, field) => CellRef::Net(self.point_at(point), field),
            own => own,
        }
    }

    fn relations(&self, relations: &mut [Relation], preferences: &mut [Preference]) {
        let mut refs = self.clone();
        for r in relations {
            r.left = r.left.map_refs(&mut refs);
            r.right = r.right.map_refs(&mut refs);
        }
        for q in preferences {
            q.cell = self.cell_at(q.cell);
            q.must = q.must.map_refs(&mut refs);
        }
    }
}

impl Refs for Lead {
    fn instance(&mut self, child: u32) -> Value {
        if self.gone && child == self.child {
            return Value::Later(Phase::Selection);
        }
        Value::Instance(self.index(child))
    }
    fn point(&mut self, point: PointRef) -> Value {
        Value::Point(self.point_at(point))
    }
    fn cell(&mut self, cell: CellRef, known: Option<&Arc<Quantity>>) -> Sym {
        Sym::Cell(self.cell_at(cell), known.cloned())
    }
    fn object(&mut self, path: &Path) -> Value {
        Value::Object(path.clone())
    }
    fn fact(&mut self, path: &Path, fact: &Arc<Struct>) -> Value {
        Value::Fact(path.clone(), Arc::new(fact.map_refs(self)))
    }
}
