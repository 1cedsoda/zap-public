//! What changed since the release a context names, against what it and the design allow (spec section 10.6): the
//! findings `change.class` and `change.no_release`.
//!
//! The release is built like the build itself and both designs are compared part by part, by instance path and through
//! `moved`. What counts is what is made and bought: a drawing, a name of a net or a comment is no change.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_geom::board::{self, Board, PACKAGE_PARAM, PartFootprint, copper::CopperGeometry};
use zap_lang::facts::production::{Allowance, ChangeClass};
use zap_lang::outcome::DerivedNet;
use zap_model::{BoardLayout, Design, Path};
use zap_solvers::supply::LockedPart;

use crate::Build;
use crate::release::NoRelease;

#[cfg(test)]
mod tests;

/// More differs from the release than is allowed (error, at the `let` of the instance).
pub const CHANGE_CLASS: Code = Code("change.class");
/// There is no such release, or nothing in it to compare with (error, at the `base`).
pub const NO_RELEASE: Code = Code("change.no_release");

/// From how many parts on a module whose parts all changed alike gets one finding in place of theirs.
const SEVERAL: usize = 4;
/// How many differences of one instance a message spells out.
const TOLD: usize = 3;

impl Build {
    /// The build of the release the context names, or why there is none; `None` where nothing is compared.
    pub(crate) fn base(&self) -> Option<&Result<Arc<Build>, Diagnostic>> {
        self.base
            .get_or_init(|| {
                let production = self.production()?;
                let base = production.base.as_ref()?;
                let tag = &base.tag;
                let none = |why: String| Diagnostic::error(NO_RELEASE, base.span, why);
                let release = match &self.options().releases {
                    Some(releases) => releases.release(tag),
                    None => Err(NoRelease::NoRepository),
                };
                let release = match release {
                    Ok(release) => release,
                    Err(NoRelease::NoRepository) => {
                        let why =
                            format!("the release `{tag}` cannot be looked up: there is no Git repository");
                        return Some(Err(
                            none(why).with_hint("a release is a tag of the repository of the project")
                        ));
                    }
                    Err(NoRelease::UnknownTag) => {
                        return Some(Err(none(format!("there is no release `{tag}`")).with_hint(
                            format!("a release is a tag: `git tag {tag} <commit>`, or `git fetch --tags`"),
                        )));
                    }
                    Err(NoRelease::Unreadable(why)) => {
                        return Some(Err(none(format!("the release `{tag}` cannot be read: {why}"))));
                    }
                };
                let context = production.context.as_deref()?;
                let built = release.build_like(self, Some(context));
                let Some(built) = built else {
                    return Some(Err(none(format!(
                        "the release `{tag}` does not have this root file"
                    ))));
                };
                if !built.context_names().iter().any(|c| c == context) {
                    let hint = "compare with a release that has it, or leave `base` out";
                    let why = format!("the release `{tag}` has no context `{context}`");
                    return Some(Err(none(why).with_hint(hint)));
                }
                let design = built.elaborated();
                let error = design.diagnostics.errors().next().map(|e| e.message.clone());
                let elaborated = design.elaborated;
                Some(match error {
                    Some(error) => Err(none(format!(
                        "the release `{tag}` does not build any more: {error}"
                    ))),
                    None if !elaborated => {
                        Err(none(format!("the release `{tag}` has no design to compare with")))
                    }
                    None => Ok(built),
                })
            })
            .as_ref()
    }

    /// `change.class` and `change.no_release`. Lays both boards out where their geometry is limited.
    pub fn change_findings(&self) -> Vec<Diagnostic> {
        let Some(production) = self.production().filter(|_| self.elaborated().elaborated) else {
            return Vec::new();
        };
        match (self.base(), &production.base) {
            (Some(Ok(old)), Some(base)) => {
                let limits = Limits {
                    context: production.allow,
                    design: &production.allowances,
                };
                Comparison::new(old, self, limits).findings(&base.tag)
            }
            (Some(Err(problem)), _) => vec![problem.clone()],
            _ => Vec::new(),
        }
    }

    /// Whether the design says anything about its board. One that does not is laid out for the eye only.
    fn has_board(&self) -> bool {
        let e = self.elaborated();
        !e.placements.is_empty()
            || e.layout != BoardLayout::default()
            || self.pins().is_some_and(|p| !p.is_empty())
    }
}

#[derive(Clone, Copy)]
struct Limits<'a> {
    context: ChangeClass,
    design: &'a [Allowance],
}

impl<'a> Limits<'a> {
    /// The class allowed at `path`, and the statement it comes from if that is not the context.
    fn at(&self, path: &Path) -> (ChangeClass, Option<&'a Allowance>) {
        let around = self.design.iter().filter(|a| path.starts_with(&a.subject));
        let strictest = around.min_by_key(|a| a.class).filter(|a| a.class < self.context);
        (strictest.map_or(self.context, |a| a.class), strictest)
    }

    /// Whether a change of `class` is too much anywhere.
    fn forbid(&self, class: ChangeClass) -> bool {
        self.context < class || self.design.iter().any(|a| a.class < class)
    }
}

/// The part of the release and the same part now.
pub(crate) struct Pair {
    pub old: Path,
    pub new: Path,
}

/// A connection point of a part that both designs have: the part as it is called now, and its pin, or its pad where
/// another component took the place on the same land pattern and may call its pins differently.
pub(crate) type Terminal = (Path, String);

/// What is on which net in two designs, by the connection points that both have.
pub(crate) struct Connections {
    /// The net of each connection point, as its index among the nets of the old design.
    pub was: BTreeMap<Terminal, usize>,
    /// The same in the new one.
    pub is: BTreeMap<Terminal, usize>,
    /// The connection points of each pin, by the path of the pin in its own design.
    pub before: BTreeMap<Path, Vec<Terminal>>,
    pub after: BTreeMap<Path, Vec<Terminal>>,
    /// The new net each old one goes on as: the one it shares most connection points with.
    pub goes_on: BTreeMap<usize, usize>,
    /// The pins only the old part has, and those only the new one has.
    pub gone: Vec<Terminal>,
    pub added: Vec<Terminal>,
}

impl Connections {
    pub(crate) fn of(old_build: &Build, new_build: &Build, pairs: &[Pair]) -> Connections {
        let (old, new) = (&old_build.elaborated().design, &new_build.elaborated().design);
        let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
        let (mut gone, mut added) = (Vec::new(), Vec::new());
        for pair in pairs {
            let (was, is) = (pins(old, &pair.old), pins(new, &pair.new));
            let (was, is) = if was.keys().eq(is.keys()) {
                (was, is)
            } else {
                let (old_pads, new_pads) = footprints(old_build, new_build, pair);
                let pads = (pads(&old_pads), pads(&new_pads));
                match pads.0.keys().eq(pads.1.keys()) {
                    true => pads,
                    false => (was, is),
                }
            };
            let only = |a: &BTreeMap<String, Path>, b: &BTreeMap<String, Path>| -> Vec<Terminal> {
                let names = a.keys().filter(|n| !b.contains_key(*n));
                names.map(|n| (pair.new.clone(), n.clone())).collect()
            };
            gone.extend(only(&was, &is));
            added.extend(only(&is, &was));
            let add = |to: &mut BTreeMap<Path, Vec<Terminal>>,
                       from: &BTreeMap<String, Path>,
                       other: &BTreeMap<String, Path>| {
                for (name, pin) in from.iter().filter(|(n, _)| other.contains_key(*n)) {
                    let terminal = (pair.new.clone(), name.clone());
                    to.entry(pin.clone()).or_default().push(terminal);
                }
            };
            add(&mut before, &was, &is);
            add(&mut after, &is, &was);
        }
        let was = on_nets(&old_build.elaborated().nets, &before);
        let is = on_nets(&new_build.elaborated().nets, &after);
        let shared = was.iter().filter_map(|(t, net)| Some((*net, *is.get(t)?)));
        let goes_on = matched(shared);
        Connections {
            was,
            is,
            before,
            after,
            goes_on,
            gone,
            added,
        }
    }
}

/// Pairs the groups of two sides one to one, those with the most members in common first. `shared` has the group on
/// either side of every member that both sides have.
pub(crate) fn matched(shared: impl Iterator<Item = (usize, usize)>) -> BTreeMap<usize, usize> {
    let mut count: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for groups in shared {
        *count.entry(groups).or_default() += 1;
    }
    let mut most: Vec<_> = count.into_iter().collect();
    most.sort_by_key(|(groups, count)| (std::cmp::Reverse(*count), *groups));
    let (mut goes_on, mut taken) = (BTreeMap::new(), BTreeSet::new());
    for ((from, to), _) in most {
        if !goes_on.contains_key(&from) && taken.insert(to) {
            goes_on.insert(from, to);
        }
    }
    goes_on
}

/// The land patterns of a part in both designs.
pub(crate) fn footprints(old: &Build, new: &Build, pair: &Pair) -> (PartFootprint, PartFootprint) {
    (
        board::resolve(&old.elaborated().design, &pair.old, &old.setup().footprints),
        board::resolve(&new.elaborated().design, &pair.new, &new.setup().footprints),
    )
}
struct Comparison<'b> {
    old: &'b Build,
    new: &'b Build,
    limits: Limits<'b>,
    /// What is more than allowed, by instance.
    found: BTreeMap<Path, Vec<(ChangeClass, String)>>,
}

impl<'b> Comparison<'b> {
    fn new(old: &'b Build, new: &'b Build, limits: Limits<'b>) -> Comparison<'b> {
        Comparison {
            old,
            new,
            limits,
            found: BTreeMap::new(),
        }
    }

    fn findings(mut self, tag: &str) -> Vec<Diagnostic> {
        if !self.limits.forbid(ChangeClass::Structural) {
            return Vec::new();
        }
        let pairs = self.instances();
        self.parts(&pairs);
        let nets = self.connections(&pairs);
        if self.limits.forbid(ChangeClass::Geometry) && (self.old.has_board() || self.new.has_board()) {
            self.geometry(&pairs, &nets);
        }
        self.supply(&pairs);
        self.gather();
        self.told(tag)
    }

    /// Notes a difference of the instance `at`, if it is more than allowed there.
    fn note(&mut self, at: &Path, class: ChangeClass, what: impl FnOnce() -> String) {
        if class > self.limits.at(at).0 {
            self.found.entry(at.clone()).or_default().push((class, what()));
        }
    }

    fn designs(&self) -> (&'b Design, &'b Design) {
        (&self.old.elaborated().design, &self.new.elaborated().design)
    }

    /// The parts both designs have; notes the instances only one of them has.
    fn instances(&mut self) -> Vec<Pair> {
        let (old, new) = self.designs();
        let mut pairs = Vec::new();
        let mut known: BTreeSet<Path> = BTreeSet::new();
        let mut gone: BTreeSet<&Path> = BTreeSet::new();
        for path in old.instances().keys() {
            let now = new.current_path(path);
            if new.instance(&now).is_none() || !known.insert(now.clone()) {
                gone.insert(path);
                // What was in it went with it.
                if !around(path).any(|p| gone.contains(&p)) {
                    let at = around(&now).find(|p| new.instance(p).is_some());
                    self.note(&at.unwrap_or_else(Path::root), ChangeClass::Structural, || {
                        format!("`{path}` is gone")
                    });
                }
                continue;
            }
            match (is_part(old, path), is_part(new, &now)) {
                (true, true) => pairs.push(Pair {
                    old: path.clone(),
                    new: now,
                }),
                (false, false) => {}
                _ => self.note(&now, ChangeClass::Structural, || {
                    "a part became a module, or the other way round".to_owned()
                }),
            }
        }
        for path in new.instances().keys() {
            if !known.contains(path) && around(path).all(|p| known.contains(&p)) {
                self.note(path, ChangeClass::Structural, || "it is new".to_owned());
            }
        }
        pairs
    }

    fn footprints(&self, pair: &Pair) -> (PartFootprint, PartFootprint) {
        footprints(self.old, self.new, pair)
    }

    /// The parts themselves: whether they are fitted, what they are, on which land pattern and by what name.
    fn parts(&mut self, pairs: &[Pair]) {
        let (old, new) = self.designs();
        for pair in pairs {
            match (old.is_fitted(&pair.old), new.is_fitted(&pair.new)) {
                (true, false) => self.note(&pair.new, ChangeClass::Structural, || {
                    "it is not fitted any more".to_owned()
                }),
                (false, true) => self.note(&pair.new, ChangeClass::Structural, || {
                    "it was not fitted".to_owned()
                }),
                _ => {}
            }
            let (was, is) = (values(old, &pair.old), values(new, &pair.new));
            let names: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
            for name in names {
                let (was, is) = (was.get(name), is.get(name));
                if was != is {
                    let shown =
                        |v: Option<&String>| v.map_or_else(|| "nothing".to_owned(), |v| format!("`{v}`"));
                    self.note(&pair.new, ChangeClass::Value, || {
                        format!("{name} was {} and is {}", shown(was), shown(is))
                    });
                }
            }
            if !self.limits.forbid(ChangeClass::Geometry) {
                continue;
            }
            let (was, is) = self.footprints(pair);
            if was.footprint != is.footprint {
                self.note(&pair.new, ChangeClass::Geometry, || {
                    match was.footprint.name == is.footprint.name {
                        true => format!("the land pattern `{}` is another one", is.footprint.name),
                        false => format!(
                            "the land pattern was `{}` and is `{}`",
                            was.footprint.name, is.footprint.name
                        ),
                    }
                });
            }
            let designator = |build: &Build, path: &Path| {
                let all = build.setup().designators.as_ref();
                all.and_then(|d| d.get(path)).map(str::to_owned)
            };
            if let (Some(was), Some(is)) = (designator(self.old, &pair.old), designator(self.new, &pair.new))
                && was != is
            {
                self.note(&pair.new, ChangeClass::Geometry, || {
                    format!("its designator was `{was}` and is `{is}`")
                });
            }
        }
    }

    /// Notes the pins that are on another net, and gives each net of now with the one of the release it is, as indices.
    fn connections(&mut self, pairs: &[Pair]) -> Vec<(usize, usize)> {
        let found = Connections::of(self.old, self.new, pairs);
        for (part, name) in &found.gone {
            self.note(part, ChangeClass::Structural, || {
                format!("its pin `{name}` is gone")
            });
        }
        for (part, name) in &found.added {
            self.note(part, ChangeClass::Structural, || {
                format!("its pin `{name}` is new")
            });
        }
        let (old_nets, new_nets) = (&self.old.elaborated().nets, &self.new.elaborated().nets);
        let name = |nets: &[DerivedNet], at: Option<&usize>| {
            let net = at.and_then(|at| nets.get(*at));
            net.map_or_else(|| "no net".to_owned(), |n| format!("`{}`", n.name))
        };
        let terminals: BTreeSet<&Terminal> = found.was.keys().chain(found.is.keys()).collect();
        for terminal in terminals {
            let (from, to) = (found.was.get(terminal), found.is.get(terminal));
            if from.and_then(|from| found.goes_on.get(from)) != to || from.is_some() != to.is_some() {
                self.note(&terminal.0, ChangeClass::Structural, || {
                    let (from, to) = (name(old_nets, from), name(new_nets, to));
                    format!("`{}` was on {from} and is on {to}", terminal.1)
                });
            }
        }
        found.goes_on.into_iter().collect()
    }

    /// Where the parts are, the shape of the board and its copper.
    fn geometry(&mut self, pairs: &[Pair], nets: &[(usize, usize)]) {
        let (old, new) = (&self.old.layout().board, &self.new.layout().board);
        for pair in pairs {
            let was = old.placements.world(&pair.old).map(|w| (w.frame, w.side));
            let is = new.placements.world(&pair.new).map(|w| (w.frame, w.side));
            if was != is {
                self.note(&pair.new, ChangeClass::Geometry, || {
                    "it is at another place".to_owned()
                });
            }
        }
        if old.stackup != new.stackup {
            self.note(&Path::root(), ChangeClass::Structural, || {
                "the board has other layers".to_owned()
            });
        }
        if old.outline != new.outline {
            self.note(&Path::root(), ChangeClass::Geometry, || {
                "the board has another outline".to_owned()
            });
        }
        let (was, is) = (copper(old), copper(new));
        let (old_nets, new_nets) = (&self.old.elaborated().nets, &self.new.elaborated().nets);
        let mut differ: BTreeMap<Path, Vec<String>> = BTreeMap::new();
        for (from, to) in nets {
            let (Some(from), Some(to)) = (old_nets.get(*from), new_nets.get(*to)) else {
                continue;
            };
            let name = to.name.to_string();
            if was.get(&Some(from.name.to_string())) != is.get(&Some(name.clone())) {
                differ
                    .entry(self.owner(to))
                    .or_default()
                    .push(format!("`{name}`"));
            }
        }
        if was.get(&None) != is.get(&None) {
            differ.entry(Path::root()).or_default().push("no net".to_owned());
        }
        for (at, names) in differ {
            self.note(&at, ChangeClass::Geometry, || {
                format!("the copper of {} is another one", some(&names))
            });
        }
    }

    /// The innermost instance with all pins of `net` in it: who the copper of the net belongs to.
    fn owner(&self, net: &DerivedNet) -> Path {
        let design = &self.new.elaborated().design;
        let mut pins = net.pins.iter();
        let Some(first) = pins.next() else {
            return Path::root();
        };
        let mut owner = first.clone();
        for pin in pins {
            while !pin.starts_with(&owner) {
                let Some(outer) = owner.parent() else { break };
                owner = outer;
            }
        }
        std::iter::once(owner.clone())
            .chain(around(&owner))
            .find(|p| design.instance(p).is_some())
            .unwrap_or_else(Path::root)
    }

    /// What the locks buy for the parts both have an entry for.
    fn supply(&mut self, pairs: &[Pair]) {
        // A lock that cannot be read is a finding of its own.
        let (Ok(Some(old)), Ok(Some(new))) = (self.old.supplier(), self.new.supplier()) else {
            return;
        };
        for pair in pairs {
            let was = old.lock.parts.get(&pair.old.to_string());
            let is = new.lock.moved(self.new.elaborated().design.moves());
            let Some((was, is)) = was.zip(is.parts.get(&pair.new.to_string())) else {
                continue;
            };
            let named = |p: &LockedPart| format!("`{} {}`", p.manufacturer, p.mpn);
            if !is_same_part(was, is) {
                self.note(&pair.new, ChangeClass::Value, || {
                    format!("the part was {} and is {}", named(was), named(is))
                });
                continue;
            }
            if let (Some(a), Some(b)) = (&was.offer, &is.offer)
                && (&a.distributor, &a.sku) != (&b.distributor, &b.sku)
            {
                self.note(&pair.new, ChangeClass::Sourcing, || {
                    format!(
                        "it was bought as `{}` from {} and is bought as `{}` from {}",
                        a.sku, a.distributor, b.sku, b.distributor
                    )
                });
            }
        }
    }

    /// Puts one finding at a module in place of those of its parts when all of them changed by the same class.
    fn gather(&mut self) {
        let design = &self.new.elaborated().design;
        let modules = design.instances().keys().filter(|p| !is_part(design, p));
        // The outer ones come first.
        for module in modules {
            let parts: Vec<&Path> = design
                .instances()
                .keys()
                .filter(|p| p.starts_with(module) && is_part(design, p))
                .collect();
            let class = |p: &Path| {
                let notes = self.found.get(p)?;
                notes.iter().map(|(class, _)| *class).max()
            };
            let Some(first) = parts.first().and_then(|p| class(p)) else {
                continue;
            };
            let limit = self.limits.at(module);
            let alike = |p: &&Path| class(p) == Some(first) && self.limits.at(p).0 == limit.0;
            if parts.len() < SEVERAL || !parts.iter().all(alike) {
                continue;
            }
            let example = parts
                .first()
                .and_then(|p| Some((p, self.found.get(*p)?.first()?)));
            let Some(example) = example.map(|(p, (_, what))| format!("of `{p}`, {what}")) else {
                continue;
            };
            let count = parts.len();
            for part in &parts {
                self.found.remove(*part);
            }
            let text = format!("all {count} parts of it changed, for example {example}");
            self.found.entry(module.clone()).or_default().push((first, text));
        }
    }

    fn told(self, tag: &str) -> Vec<Diagnostic> {
        let design = &self.new.elaborated().design;
        let mut out = Vec::new();
        for (path, mut notes) in self.found {
            // The largest difference first.
            notes.sort_by_key(|(class, _)| std::cmp::Reverse(*class));
            let Some(largest) = notes.first().map(|(class, _)| *class) else {
                continue;
            };
            let (allowed, stated) = self.limits.at(&path);
            let what: Vec<String> = notes.into_iter().map(|(_, what)| what).collect();
            let subject = match path.is_root() {
                true => "the design".to_owned(),
                false => format!("`{path}`"),
            };
            let message = format!(
                "{subject} differs from `{tag}` by more than `{}`: {}",
                allowed.name(),
                some(&what)
            );
            let span = design.instance(&path).map_or(Span::DETACHED, |i| i.span);
            let mut finding = Diagnostic::error(CHANGE_CLASS, span, message).with_path(path.to_string());
            let largest = largest.name();
            finding = match stated {
                Some(allowance) => finding
                    .with_label(
                        allowance.span,
                        format!("only `{}` is allowed here", allowed.name()),
                    )
                    .with_hint(format!("take the change back, or allow `{largest}` there")),
                None => finding.with_hint(format!(
                    "take the change back, or allow it: `allow: {largest}` in the context"
                )),
            };
            out.push(finding);
        }
        out
    }
}

/// The first of `all` in a sentence, with how many more there are.
fn some(all: &[String]) -> String {
    let mut told: Vec<String> = all.iter().take(TOLD).cloned().collect();
    if all.len() > told.len() {
        told.push(format!("{} more", all.len() - told.len()));
    }
    told.join(", ")
}

/// The paths around `path`, from the inside out.
fn around(path: &Path) -> impl Iterator<Item = Path> + use<> {
    std::iter::successors(path.parent(), Path::parent)
}

pub(crate) fn is_part(design: &Design, path: &Path) -> bool {
    let of = design.instance(path).and_then(|i| design.component(&i.def));
    of.is_some_and(|d| d.part)
}

/// What a part is: its component, its parameters and its own fields as they settled. The package is not among them: it
/// counts as the land pattern it makes.
pub(crate) fn values(design: &Design, path: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(instance) = design.instance(path) else {
        return out;
    };
    for (name, value) in &instance.params {
        if name != PACKAGE_PARAM {
            out.insert(name.clone(), value.to_string());
        }
    }
    let below = design.fields().range(path.clone()..);
    for (at, field) in below.take_while(|(p, _)| p.starts_with(path)) {
        if let Some(name) = at.last().filter(|_| at.parent().as_ref() == Some(path)) {
            out.insert(name.to_string(), field.value().to_string());
        }
    }
    out.insert("the component".to_owned(), instance.type_name().to_owned());
    out
}

/// The pins of the part at `path` by their names in it.
fn pins(design: &Design, path: &Path) -> BTreeMap<String, Path> {
    let depth = path.segments().len();
    let named = board::pins_of(design, path).into_iter().map(|pin| {
        let own = pin.segments().iter().skip(depth).cloned().collect();
        (Path::from_segments(own).to_string(), pin)
    });
    named.collect()
}

/// The pins of a part by the numbers of their pads.
fn pads(part: &PartFootprint) -> BTreeMap<String, Path> {
    let pads = part.footprint.pads.iter().zip(&part.pins);
    pads.filter_map(|(pad, pin)| Some((pad.number.clone(), pin.clone()?)))
        .collect()
}

/// The net of every connection point, as its index.
fn on_nets(nets: &[DerivedNet], terminals: &BTreeMap<Path, Vec<Terminal>>) -> BTreeMap<Terminal, usize> {
    let mut out = BTreeMap::new();
    for (at, net) in nets.iter().enumerate() {
        for terminal in net.pins.iter().filter_map(|pin| terminals.get(pin)).flatten() {
            out.insert(terminal.clone(), at);
        }
    }
    out
}

/// The copper of a board by net, in an order that does not depend on who laid it when.
fn copper(board: &Board) -> BTreeMap<Option<String>, BTreeSet<String>> {
    let mut out: BTreeMap<Option<String>, BTreeSet<String>> = BTreeMap::new();
    for item in &board.copper {
        let shape = match &item.geometry {
            CopperGeometry::Track { points, width } => {
                // A track has no direction.
                let back: Vec<_> = points.iter().rev().copied().collect();
                format!("{:?} {width:?}", points.min(&back))
            }
            CopperGeometry::Area(shape) => format!("{shape:?}"),
        };
        let of = out.entry(item.net.clone()).or_default();
        of.insert(format!("{} {shape}", item.layer));
    }
    for via in &board.vias {
        let of = out.entry(via.net.clone()).or_default();
        of.insert(format!(
            "{:?} {:?} {:?} {} {}",
            via.at, via.drill, via.diameter, via.from, via.to
        ));
    }
    out
}

/// Whether two entries of a lock name one part. Without an offer the lock has the number of the part, with one the
/// orderable number, which goes on where that ends.
pub(crate) fn is_same_part(a: &LockedPart, b: &LockedPart) -> bool {
    let is_one_number = match a.offer.is_some() == b.offer.is_some() {
        true => a.mpn == b.mpn,
        false => a.mpn.starts_with(&b.mpn) || b.mpn.starts_with(&a.mpn),
    };
    a.manufacturer == b.manufacturer && is_one_number
}
