//! What is different between two builds, object by object, for people who review a change: two revisions of a project, the
//! texts and a revision, or two contexts.
//!
//! Both sides are laid out from their own pins, so nothing is compared that was only solved for the comparison. What a
//! tool arranged or routed anew, though nobody changed a statement about it, is told as [`Nature::Solved`] and apart from
//! what is another circuit, another part to buy or another layout.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_base::units::DisplayOptions;
use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_geom::layers::{LayerKind, Side as BoardSide};
use zap_io::gerber::bom::BomLine;
use zap_lang::outcome::{DerivedNet, Elaborated};
use zap_model::{
    ArtworkSpec, Design, GeneratedSpec, KeepoutSpec, LayoutRule, Path, Placed, Pose, TrackSpec, ZoneSpec,
};

use crate::Build;
use crate::change::{Connections, Pair, footprints, is_part, is_same_part, matched, values};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Added,
    Removed,
    Moved,
    Changed,
}

/// What a change means, the weightiest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Nature {
    /// Another circuit: parts, values, connections.
    Electrical,
    /// The same circuit from other parts of the shelf.
    Supply,
    /// Somebody stated another place, track, zone or outline.
    Layout,
    /// Only a name: a net, a designator.
    Naming,
    /// A tool placed, arranged, routed or poured it differently; no statement about it changed.
    Solved,
}

/// What a change is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    /// An instance: a part, or a module that came or went with all it holds.
    Part,
    Net,
    /// A line of the bill of materials.
    Bom,
    /// The board itself: outline and layers.
    Board,
    /// Where a part lies on the board.
    Placement,
    /// The tracks, vias and areas of a net.
    Copper,
    /// Where a symbol stands on its sheet.
    Symbol,
}

/// One property on both sides. `what` is one of the words of this module (`component`, `position`, `pins_joined`, ..) or the
/// name of a parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub what: String,
    pub was: Option<String>,
    pub is: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub subject: Subject,
    pub kind: Kind,
    pub nature: Nature,
    /// The design path, net name or designators in the old design; `None` for what is new.
    pub was: Option<String>,
    /// The same in the new one; `None` for what is gone.
    pub is: Option<String>,
    /// The designator of a part.
    pub designator: Option<String>,
    /// The sheets that show it, by the path of their instance; those of the old design for what is gone.
    pub sheets: BTreeSet<String>,
    /// The copper layers it is on.
    pub layers: BTreeSet<String>,
    pub details: Vec<Detail>,
}

impl Change {
    pub fn new(subject: Subject, kind: Kind, nature: Nature) -> Change {
        Change {
            subject,
            kind,
            nature,
            was: None,
            is: None,
            designator: None,
            sheets: BTreeSet::new(),
            layers: BTreeSet::new(),
            details: Vec::new(),
        }
    }

    fn named(mut self, was: Option<String>, is: Option<String>) -> Change {
        (self.was, self.is) = (was, is);
        self
    }

    /// Its name now, else the one it had.
    pub fn name(&self) -> &str {
        self.is.as_deref().or(self.was.as_deref()).unwrap_or_default()
    }

    pub fn detail(&mut self, what: &str, was: Option<String>, is: Option<String>) {
        if was != is {
            self.details.push(Detail {
                what: what.to_owned(),
                was,
                is,
            });
        }
    }
}

/// Everything that is different but the symbols: those are compared as they are drawn. By subject, nature and name.
pub fn compare(old: &Build, new: &Build) -> Vec<Change> {
    let sides = Sides::new(old, new);
    let mut out = sides.instances();
    out.extend(sides.nets());
    out.extend(sides.bom());
    if has_board(old) || has_board(new) {
        out.extend(sides.board());
        out.extend(sides.placements());
        out.extend(sides.copper());
    }
    sort(&mut out);
    out
}

pub fn sort(changes: &mut [Change]) {
    changes.sort_by(|a, b| {
        let key = |c: &Change| (c.subject, c.nature, c.kind);
        key(a).cmp(&key(b)).then_with(|| a.name().cmp(b.name()))
    });
}

/// Whether the design says anything about its board; else its parts lie in a grid for the eye only.
pub fn has_board(build: &Build) -> bool {
    let e = build.elaborated();
    !e.placements.is_empty()
        || e.layout != zap_model::BoardLayout::default()
        || build.pins().is_some_and(|p| !p.is_empty())
}

/// The instance whose sheet shows `path`: the innermost module around it that is not drawn inline.
pub fn sheet_of(e: &Elaborated, path: &Path) -> Path {
    std::iter::successors(path.parent(), Path::parent)
        .find(|p| p.is_root() || !e.schematic.expanded.contains(p))
        .unwrap_or_else(Path::root)
}

/// Whether both designs state the same about where the symbol lies (`old` is its path there).
pub fn is_symbol_stated_alike(old: (&Elaborated, &Path), new: (&Elaborated, &Path)) -> bool {
    let of = |(e, path): (&Elaborated, &Path)| {
        let sch = &e.schematic;
        let near = sch
            .near
            .get(path)
            .map(|n| (n.anchor.clone(), n.rotation, n.mirror));
        let rules = sch
            .relations
            .iter()
            .filter(|(rule, _)| rule.parts().contains(&path));
        (
            sch.placements.get(path).copied().map(bare),
            sch.turned.contains(path),
            near,
            rules.map(|(rule, _)| rule.clone()).collect::<Vec<_>>(),
        )
    };
    of(old) == of(new)
}

fn bare(placed: Placed) -> Placed {
    Placed {
        span: Span::DETACHED,
        ..placed
    }
}

/// `(12.5mm, -3mm)`.
pub fn point(at: Point2) -> String {
    format!("({}, {})", length(at.x), length(at.y))
}

fn length(nm: Nm) -> String {
    let (whole, rest) = (nm.0.unsigned_abs() / 1_000_000, nm.0.unsigned_abs() % 1_000_000);
    let sign = if nm.0 < 0 { "-" } else { "" };
    let rest = format!("{rest:06}");
    match rest.trim_end_matches('0') {
        "" => format!("{sign}{whole}mm"),
        rest => format!("{sign}{whole}.{rest}mm"),
    }
}

/// `90°`.
pub fn turn(angle: Angle) -> String {
    let micro = angle.0.rem_euclid(360_000_000);
    let rest = format!("{:06}", micro % 1_000_000);
    match rest.trim_end_matches('0') {
        "" => format!("{}°", micro / 1_000_000),
        rest => format!("{}.{rest}°", micro / 1_000_000),
    }
}

struct Sides<'b> {
    old: &'b Build,
    new: &'b Build,
    /// The parts that both have.
    pairs: Vec<Pair>,
    /// The new path of every old instance that is still there.
    now: BTreeMap<Path, Path>,
}

impl<'b> Sides<'b> {
    fn new(old: &'b Build, new: &'b Build) -> Sides<'b> {
        let (was, is) = (&old.elaborated().design, &new.elaborated().design);
        let (mut pairs, mut now, mut taken) = (Vec::new(), BTreeMap::new(), BTreeSet::new());
        for path in was.instances().keys() {
            let to = is.current_path(path);
            if is.instance(&to).is_none()
                || is_part(was, path) != is_part(is, &to)
                || !taken.insert(to.clone())
            {
                continue;
            }
            if is_part(was, path) {
                pairs.push(Pair {
                    old: path.clone(),
                    new: to.clone(),
                });
            }
            now.insert(path.clone(), to);
        }
        Sides { old, new, pairs, now }
    }

    fn designs(&self) -> (&'b Design, &'b Design) {
        (&self.old.elaborated().design, &self.new.elaborated().design)
    }

    fn instances(&self) -> Vec<Change> {
        let (old, new) = self.designs();
        let mut out = Vec::new();
        let kept: BTreeSet<&Path> = self.now.values().collect();
        let sides: [Side<'_>; 2] = [
            (Kind::Removed, self.old, &|p: &Path| self.now.contains_key(p)),
            (Kind::Added, self.new, &|p: &Path| kept.contains(p)),
        ];
        for (kind, build, is_kept) in sides {
            let design = &build.elaborated().design;
            for path in design.instances().keys().filter(|p| !is_kept(p)) {
                // What is in it came or went with it.
                if path.parent().is_some_and(|p| !is_kept(&p)) {
                    continue;
                }
                let of = |b: bool| b.then(|| path.to_string());
                let mut change = Change::new(Subject::Part, kind, Nature::Electrical)
                    .named(of(kind == Kind::Removed), of(kind == Kind::Added));
                change.designator = designator(build, path);
                change
                    .sheets
                    .insert(sheet_of(build.elaborated(), path).to_string());
                let component = design.instance(path).map(|i| i.type_name().to_owned());
                let parts = || {
                    let inside = design.instances().keys().filter(|p| p.starts_with(path));
                    inside.filter(|p| is_part(design, p)).count().to_string()
                };
                let parts = (!is_part(design, path)).then(parts);
                match kind {
                    Kind::Removed => {
                        change.detail("component", component, None);
                        change.detail("parts", parts, None);
                    }
                    _ => {
                        change.detail("component", None, component);
                        change.detail("parts", None, parts);
                    }
                }
                out.push(change);
            }
        }
        // What the locks buy; one that cannot be read is a finding of its own.
        let locks = match (self.old.supplier(), self.new.supplier()) {
            (Ok(Some(old)), Ok(Some(new))) => Some((&old.lock, new.lock.moved(new_moves(self.new)))),
            _ => None,
        };
        for pair in &self.pairs {
            let mut change = Change::new(Subject::Part, Kind::Changed, Nature::Naming)
                .named(Some(pair.old.to_string()), Some(pair.new.to_string()));
            let mut nature = Nature::Naming;
            let fitted = |design: &Design, path| design.is_fitted(path).to_string();
            change.detail(
                "fitted",
                Some(fitted(old, &pair.old)),
                Some(fitted(new, &pair.new)),
            );
            let (was, is) = (values(old, &pair.old), values(new, &pair.new));
            let names: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
            for name in names {
                let what = match name.as_str() {
                    "the component" => "component",
                    name => name,
                };
                change.detail(what, was.get(name).cloned(), is.get(name).cloned());
            }
            let (was, is) = footprints(self.old, self.new, pair);
            if was.footprint != is.footprint {
                let (was, mut is) = (was.footprint.name.clone(), is.footprint.name.clone());
                if was == is {
                    is.push_str(" *");
                }
                change.detail("footprint", Some(was), Some(is));
            }
            if !change.details.is_empty() {
                nature = Nature::Electrical;
            }
            let locked = locks.as_ref().and_then(|(old, new)| {
                Some((
                    old.parts.get(&pair.old.to_string())?,
                    new.parts.get(&pair.new.to_string())?,
                ))
            });
            if let Some((was, is)) = locked {
                let before = change.details.len();
                if !is_same_part(was, is) {
                    let name = |m: &str, n: &str| Some(format!("{m} {n}"));
                    change.detail(
                        "part",
                        name(&was.manufacturer, &was.mpn),
                        name(&is.manufacturer, &is.mpn),
                    );
                }
                let number = |p: &zap_solvers::supply::LockedPart| {
                    p.offer.as_ref().map(|o| format!("{} {}", o.distributor, o.sku))
                };
                change.detail("order_number", number(was), number(is));
                if change.details.len() > before {
                    nature = nature.min(Nature::Supply);
                }
            }
            change.detail(
                "designator",
                designator(self.old, &pair.old),
                designator(self.new, &pair.new),
            );
            if pair.old != pair.new {
                change.detail("path", Some(pair.old.to_string()), Some(pair.new.to_string()));
            }
            if change.details.is_empty() {
                continue;
            }
            change.nature = nature;
            change.designator = designator(self.new, &pair.new);
            change
                .sheets
                .insert(sheet_of(self.new.elaborated(), &pair.new).to_string());
            out.push(change);
        }
        out
    }

    fn nets(&self) -> Vec<Change> {
        let found = Connections::of(self.old, self.new, &self.pairs);
        let (old, new) = (&self.old.elaborated().nets, &self.new.elaborated().nets);
        let came_from: BTreeMap<usize, usize> = found.goes_on.iter().map(|(a, b)| (*b, *a)).collect();
        // The pins of `net` that were not, or are no longer, on the net it goes on as.
        let others = |net: &DerivedNet,
                      own: &BTreeMap<Path, Vec<(Path, String)>>,
                      other: &BTreeMap<(Path, String), usize>,
                      partner: usize| {
            let is_there = |pin: &Path| {
                own.get(pin)
                    .is_some_and(|all| all.iter().any(|t| other.get(t) == Some(&partner)))
            };
            let list: Vec<String> = net
                .pins
                .iter()
                .filter(|p| !is_there(p))
                .map(ToString::to_string)
                .collect();
            (!list.is_empty()).then(|| list.join(", "))
        };
        let mut out = Vec::new();
        let sheets = |build: &Build, net: &DerivedNet| -> BTreeSet<String> {
            let parts = net.pins.iter().filter_map(|pin| instance_of(build, pin));
            parts
                .map(|p| sheet_of(build.elaborated(), &p).to_string())
                .collect()
        };
        for (at, net) in old.iter().enumerate() {
            let Some(to) = found.goes_on.get(&at) else {
                // A pin alone on its net is no connection.
                if net.pins.len() > 1 {
                    let mut change = Change::new(Subject::Net, Kind::Removed, Nature::Electrical)
                        .named(Some(net.name.to_string()), None);
                    change.detail("pins", Some(listed(net)), None);
                    change.sheets = sheets(self.old, net);
                    out.push(change);
                }
                continue;
            };
            let Some(now) = new.get(*to) else { continue };
            let left = others(net, &found.before, &found.is, *to);
            let joined = others(now, &found.after, &found.was, at);
            let name = self.now_of_net(&net.name);
            let nature = match (left.is_some() || joined.is_some(), name == now.name) {
                (true, _) => Nature::Electrical,
                (false, false) => Nature::Naming,
                (false, true) => continue,
            };
            let mut change = Change::new(Subject::Net, Kind::Changed, nature)
                .named(Some(net.name.to_string()), Some(now.name.to_string()));
            change.detail("pins_joined", None, joined);
            change.detail("pins_left", left, None);
            change.detail("name", Some(net.name.to_string()), Some(now.name.to_string()));
            change.sheets = sheets(self.new, now);
            out.push(change);
        }
        for (at, net) in new.iter().enumerate() {
            if !came_from.contains_key(&at) && net.pins.len() > 1 {
                let mut change = Change::new(Subject::Net, Kind::Added, Nature::Electrical)
                    .named(None, Some(net.name.to_string()));
                change.detail("pins", None, Some(listed(net)));
                change.sheets = sheets(self.new, net);
                out.push(change);
            }
        }
        out
    }

    /// What a net of the old design is called where only the instance it is in got another name.
    fn now_of_net(&self, name: &Path) -> Path {
        let owner = std::iter::successors(name.parent(), Path::parent).find(|p| self.now.contains_key(p));
        let Some((owner, now)) = owner.and_then(|o| Some((o.clone(), self.now.get(&o)?))) else {
            return name.clone();
        };
        let own = name.segments().iter().skip(owner.segments().len()).cloned();
        Path::from_segments(now.segments().iter().cloned().chain(own).collect())
    }

    fn bom(&self) -> Vec<Change> {
        let options = DisplayOptions::default();
        let (old, new) = (self.old.purchase(&options), self.new.purchase(&options));
        let now = |reference: &String| {
            let path = Path::parse(reference);
            path.and_then(|p| self.now.get(&p)).map(ToString::to_string)
        };
        let mut line_of: BTreeMap<&String, usize> = BTreeMap::new();
        for (at, line) in new.iter().enumerate() {
            line_of.extend(line.references.iter().map(|r| (r, at)));
        }
        let shared = old.iter().enumerate().flat_map(|(at, line)| {
            let to = line.references.iter().filter_map(&now);
            to.filter_map(|r| line_of.get(&r).copied())
                .map(move |to| (at, to))
                .collect::<Vec<_>>()
        });
        let goes_on = matched(shared);
        let taken: BTreeSet<usize> = goes_on.values().copied().collect();
        let mut out = Vec::new();
        for (at, line) in old.iter().enumerate() {
            let Some(to) = goes_on.get(&at).and_then(|to| new.get(*to)) else {
                let mut change = Change::new(Subject::Bom, Kind::Removed, Nature::Electrical)
                    .named(Some(references(self.old, &line.references)), None);
                facts(line, None, &mut change);
                out.push(change);
                continue;
            };
            let mut change = Change::new(Subject::Bom, Kind::Changed, Nature::Supply).named(
                Some(references(self.old, &line.references)),
                Some(references(self.new, &to.references)),
            );
            let was: BTreeSet<String> = line.references.iter().filter_map(&now).collect();
            let is: BTreeSet<String> = to.references.iter().cloned().collect();
            let gone: Vec<String> = line
                .references
                .iter()
                .filter(|r| now(r).is_none_or(|r| !is.contains(&r)))
                .cloned()
                .collect();
            let came: Vec<String> = is.difference(&was).cloned().collect();
            let told = |build, all: &[String]| (!all.is_empty()).then(|| references(build, all));
            change.detail("parts_added", None, told(self.new, &came));
            change.detail("parts_removed", told(self.old, &gone), None);
            facts(line, Some(to), &mut change);
            if change.details.is_empty() {
                continue;
            }
            let supply = ["part", "order_number", "unit_price"];
            if change.details.iter().any(|d| !supply.contains(&d.what.as_str())) {
                change.nature = Nature::Electrical;
            }
            out.push(change);
        }
        for (_, line) in new.iter().enumerate().filter(|(at, _)| !taken.contains(at)) {
            let mut change = Change::new(Subject::Bom, Kind::Added, Nature::Electrical)
                .named(None, Some(references(self.new, &line.references)));
            facts(line, None, &mut change);
            for detail in &mut change.details {
                std::mem::swap(&mut detail.was, &mut detail.is);
            }
            out.push(change);
        }
        out
    }

    fn board(&self) -> Option<Change> {
        let (old, new) = (&self.old.layout().board, &self.new.layout().board);
        let mut change = Change::new(Subject::Board, Kind::Changed, Nature::Solved)
            .named(Some(String::new()), Some(String::new()));
        let spec = |build: &Build| {
            let outline = &build.elaborated().layout.outline;
            outline.as_ref().map(|(spec, _)| spec.clone())
        };
        if old.outline != new.outline {
            if spec(self.old) != spec(self.new) {
                change.nature = Nature::Layout;
            }
            let size = |outline: &zap_geom::sketch::Polygon| {
                let shape = zap_geom::poly::Shape::polygon(&outline.outer).ok();
                let of = shape.and_then(|s| s.bbox()).map(|r| {
                    let (w, h) = (r.max.x.0 - r.min.x.0, r.max.y.0 - r.min.y.0);
                    format!("{} × {}", length(Nm(w)), length(Nm(h)))
                });
                of.unwrap_or_default()
            };
            let (was, mut is) = (size(&old.outline), size(&new.outline));
            if was == is {
                is.push_str(" *");
            }
            change.detail("outline", Some(was), Some(is));
        }
        if old.stackup != new.stackup {
            change.nature = Nature::Electrical;
            let layers = |board: &zap_geom::board::Board| {
                let all = board.stackup.layers().iter();
                all.filter(|l| l.kind == LayerKind::Copper).count().to_string()
            };
            let (was, mut is) = (layers(old), layers(new));
            if was == is {
                is.push_str(" *");
            }
            change.detail("layers", Some(was), Some(is));
        }
        (!change.details.is_empty()).then_some(change)
    }

    fn placements(&self) -> Vec<Change> {
        let (old, new) = (&self.old.layout().board, &self.new.layout().board);
        let (was, is) = (Stated::of(self.old), Stated::of(self.new));
        let mut out = Vec::new();
        for pair in &self.pairs {
            let from = old.placements.world(&pair.old).map(|w| (w.frame, w.side));
            let to = new.placements.world(&pair.new).map(|w| (w.frame, w.side));
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            if from == to {
                continue;
            }
            let nature = match was.at(&pair.old) == is.at(&pair.new) {
                true => Nature::Solved,
                false => Nature::Layout,
            };
            let mut change = Change::new(Subject::Placement, Kind::Moved, nature)
                .named(Some(pair.old.to_string()), Some(pair.new.to_string()));
            change.designator = designator(self.new, &pair.new);
            let side = |side: BoardSide| Some(if side.is_bottom() { "bottom" } else { "top" }.to_owned());
            change.detail("position", Some(point(origin(from.0))), Some(point(origin(to.0))));
            change.detail("rotation", Some(turn(from.0.rotation)), Some(turn(to.0.rotation)));
            change.detail("side", side(from.1), side(to.1));
            out.push(change);
        }
        out
    }

    /// The nets whose copper is another one. A net that goes on under another name is the same net.
    fn copper(&self) -> Vec<Change> {
        let found = Connections::of(self.old, self.new, &self.pairs);
        let (old, new) = (&self.old.elaborated().nets, &self.new.elaborated().nets);
        let renamed: BTreeMap<String, String> = found
            .goes_on
            .iter()
            .filter_map(|(from, to)| Some((old.get(*from)?.name.to_string(), new.get(*to)?.name.to_string())))
            .collect();
        let was = Copper::of(self.old, &|net| {
            renamed.get(net).cloned().unwrap_or_else(|| net.to_owned())
        });
        let is = Copper::of(self.new, &str::to_owned);
        let back: BTreeMap<&String, &String> = renamed.iter().map(|(a, b)| (b, a)).collect();
        let (specs, now) = (Specs::of(self.old), Specs::of(self.new));
        let nets: BTreeSet<&Option<String>> = was.0.keys().chain(is.0.keys()).collect();
        let mut out = Vec::new();
        let none = BTreeMap::new();
        for net in nets {
            let (from, to) = (was.0.get(net).unwrap_or(&none), is.0.get(net).unwrap_or(&none));
            let gone: Vec<(&Piece, &LaidBy)> = only(from, to);
            let came: Vec<(&Piece, &LaidBy)> = only(to, from);
            if gone.is_empty() && came.is_empty() {
                continue;
            }
            let kind = match (from.is_empty(), to.is_empty()) {
                (true, _) => Kind::Added,
                (_, true) => Kind::Removed,
                _ => Kind::Changed,
            };
            let is_stated = gone.iter().any(|(_, by)| specs.is_other(by, &now))
                || came.iter().any(|(_, by)| now.is_other(by, &specs));
            let nature = if is_stated { Nature::Layout } else { Nature::Solved };
            let name = net.clone().unwrap_or_default();
            let before = back.get(&name).map_or(&name, |n| *n).clone();
            let mut change = Change::new(Subject::Copper, kind, nature).named(
                (kind != Kind::Added).then_some(before),
                (kind != Kind::Removed).then_some(name),
            );
            let layers = |build: &Build, pieces: &[(&Piece, &LaidBy)]| -> Vec<String> {
                let stackup = &build.layout().board.stackup;
                let on = pieces.iter().filter_map(|(piece, _)| piece.layer());
                let on: BTreeSet<usize> = on.collect();
                on.into_iter()
                    .filter_map(|l| Some(stackup.layers().get(l)?.name.clone()))
                    .collect()
            };
            change.layers.extend(layers(self.old, &gone));
            change.layers.extend(layers(self.new, &came));
            for (what, wanted) in [("tracks", 0), ("vias", 1), ("areas", 2)] {
                let count = |all: &BTreeMap<Piece, &LaidBy>| {
                    all.keys().filter(|p| p.kind() == wanted).count().to_string()
                };
                let count = (count(from), count(to));
                let differs = gone.iter().chain(&came).any(|(p, _)| p.kind() == wanted);
                if differs {
                    let (was, mut is) = count;
                    if was == is {
                        is.push_str(" *");
                    }
                    change.detail(what, Some(was), Some(is));
                }
            }
            out.push(change);
        }
        out
    }
}

/// A side of the comparison: what an instance only it has is, and which ones the other has too.
type Side<'a> = (Kind, &'a Build, &'a dyn Fn(&Path) -> bool);

fn origin(frame: zap_geom::sketch::Frame) -> Point2 {
    Point2::new(frame.translation.x, frame.translation.y)
}
fn new_moves(build: &Build) -> &zap_model::Moves {
    build.elaborated().design.moves()
}

/// The part or module whose pin `pin` is.
fn instance_of(build: &Build, pin: &Path) -> Option<Path> {
    let design = &build.elaborated().design;
    std::iter::successors(pin.parent(), Path::parent).find(|p| design.instance(p).is_some())
}

fn listed(net: &DerivedNet) -> String {
    let pins: Vec<String> = net.pins.iter().map(ToString::to_string).collect();
    pins.join(", ")
}

pub fn designator(build: &Build, path: &Path) -> Option<String> {
    let all = build.setup().designators.as_ref()?;
    all.get(path).map(str::to_owned)
}

/// The designators of the parts at these paths; the path of one that has none.
fn references(build: &Build, paths: &[String]) -> String {
    let assembly = &build.designators().assembly;
    let mut all: Vec<String> = paths
        .iter()
        .map(|p| Path::parse(p).map_or_else(|| p.clone(), |path| assembly.reference(&path)))
        .collect();
    all.sort_by(|a, b| zap_model::refdes::compare(a, b));
    all.join(", ")
}

/// What a line says, against what `other` says; alone, everything it says.
fn facts(line: &BomLine, other: Option<&BomLine>, change: &mut Change) {
    let bought = |l: &BomLine| {
        let maker = l.manufacturer.as_deref().unwrap_or_default();
        l.mpn.as_ref().map(|n| format!("{maker} {n}").trim().to_owned())
    };
    let sold = |l: &BomLine| {
        let supply = l.supply.as_ref().filter(|s| !s.sku.is_empty());
        supply.map(|s| format!("{} {}", s.distributor, s.sku))
    };
    let price = |l: &BomLine| {
        let supply = l.supply.as_ref()?;
        Some(format!("{} {}", supply.unit_price.as_ref()?, supply.currency))
    };
    let text = |t: &str| (!t.is_empty()).then(|| t.to_owned());
    let mut tell = |what: &str, of: &dyn Fn(&BomLine) -> Option<String>| {
        change.detail(what, of(line), other.and_then(of));
    };
    tell("quantity", &|l| Some(l.quantity().to_string()));
    tell("component", &|l| text(&l.part));
    tell("value", &|l| l.value.as_ref().map(|v| v.text.clone()));
    tell("package", &|l| text(&l.package));
    tell("footprint", &|l| text(&l.footprint));
    tell("part", &bought);
    tell("order_number", &sold);
    tell("unit_price", &price);
    if let Some(other) = other {
        let names: BTreeSet<&String> = line.params.keys().chain(other.params.keys()).collect();
        for name in names {
            change.detail(
                name,
                line.params.get(name).cloned(),
                other.params.get(name).cloned(),
            );
        }
    }
}

/// What a design states about where its parts lie.
struct Stated<'b> {
    e: &'b Elaborated,
    rules: BTreeMap<&'b Path, Vec<&'b LayoutRule>>,
}

impl<'b> Stated<'b> {
    fn of(build: &'b Build) -> Stated<'b> {
        let e = build.elaborated();
        let mut rules: BTreeMap<&Path, Vec<&LayoutRule>> = BTreeMap::new();
        for constraint in &e.layout.constraints {
            for part in constraint.rule.involved() {
                rules.entry(part).or_default().push(&constraint.rule);
            }
        }
        Stated { e, rules }
    }

    /// The statements about the part and the modules it is in, from the inside out.
    fn at(&self, path: &Path) -> Vec<(Option<Placed>, Option<Pose>, &[&'b LayoutRule])> {
        let around = std::iter::successors(Some(path.clone()), Path::parent);
        around
            .map(|p| {
                let pose = self.e.layout.poses.get(&p).map(|pose| Pose {
                    span: Span::DETACHED,
                    ..*pose
                });
                (
                    self.e.placements.get(&p).copied().map(bare),
                    pose,
                    self.rules.get(&p).map_or(&[][..], Vec::as_slice),
                )
            })
            .collect()
    }
}

/// A piece of copper by its shape.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    Track(usize, Vec<Point2>, Nm),
    Via(Point2, Nm, Nm, usize, usize),
    Area(usize, String),
}

impl Piece {
    fn layer(&self) -> Option<usize> {
        match self {
            Piece::Track(layer, ..) | Piece::Area(layer, _) => Some(*layer),
            Piece::Via(..) => None,
        }
    }

    fn kind(&self) -> usize {
        match self {
            Piece::Track(..) => 0,
            Piece::Via(..) => 1,
            Piece::Area(..) => 2,
        }
    }
}

/// The pieces only `a` has.
fn only<'a>(
    a: &'a BTreeMap<Piece, &'a LaidBy>,
    b: &BTreeMap<Piece, &LaidBy>,
) -> Vec<(&'a Piece, &'a LaidBy)> {
    let own = a.iter().filter(|(piece, _)| !b.contains_key(*piece));
    own.map(|(piece, by)| (piece, *by)).collect()
}

/// The copper of a board by net.
struct Copper<'b>(BTreeMap<Option<String>, BTreeMap<Piece, &'b LaidBy>>);

impl<'b> Copper<'b> {
    fn of(build: &'b Build, name: &dyn Fn(&str) -> String) -> Copper<'b> {
        let board = &build.layout().board;
        let mut out: BTreeMap<Option<String>, BTreeMap<Piece, &LaidBy>> = BTreeMap::new();
        let mut add = |net: &Option<String>, piece, by| {
            let net = net.as_deref().map(name);
            out.entry(net).or_default().insert(piece, by);
        };
        for item in &board.copper {
            let piece = match &item.geometry {
                CopperGeometry::Track { points, width } => {
                    // A track has no direction.
                    let back: Vec<Point2> = points.iter().rev().copied().collect();
                    Piece::Track(item.layer, points.clone().min(back), *width)
                }
                CopperGeometry::Area(shape) => Piece::Area(item.layer, format!("{shape:?}")),
            };
            add(&item.net, piece, &item.by);
        }
        for via in &board.vias {
            let piece = Piece::Via(via.at, via.drill, via.diameter, via.from, via.to);
            add(&via.net, piece, &via.by);
        }
        Copper(out)
    }
}

/// The statements that lay copper, without their places in the text.
struct Specs {
    tracks: BTreeMap<Path, TrackSpec>,
    zones: Vec<ZoneSpec>,
    artwork: Vec<ArtworkSpec>,
    generated: Vec<GeneratedSpec>,
}

impl Specs {
    fn of(build: &Build) -> Specs {
        let layout = &build.elaborated().layout;
        let track = |spec: &TrackSpec| {
            let mut spec = spec.clone();
            spec.span = Span::DETACHED;
            spec.nodes.iter_mut().for_each(|n| n.span = Span::DETACHED);
            spec.spans.iter_mut().for_each(|s| s.span = Span::DETACHED);
            spec
        };
        let zone = |spec: &ZoneSpec| {
            let mut spec = spec.clone();
            spec.span = Span::DETACHED;
            let bare = |k: &mut KeepoutSpec| k.span = Span::DETACHED;
            spec.keepouts.iter_mut().for_each(bare);
            spec
        };
        let art = |spec: &ArtworkSpec| ArtworkSpec {
            span: Span::DETACHED,
            ..spec.clone()
        };
        let generated = |spec: &GeneratedSpec| GeneratedSpec {
            span: Span::DETACHED,
            ..spec.clone()
        };
        Specs {
            tracks: layout.tracks.iter().map(|t| (t.path.clone(), track(t))).collect(),
            zones: layout.zones.iter().map(zone).collect(),
            artwork: layout.artwork.iter().map(art).collect(),
            generated: layout.generated.iter().map(generated).collect(),
        }
    }

    /// Whether `other` lacks the statement that laid a piece of this side. The tools fill in what a statement leaves
    /// open: such a piece differs although the statement does not.
    fn is_other(&self, by: &LaidBy, other: &Specs) -> bool {
        match by {
            LaidBy::Hand => true,
            LaidBy::Track { path, .. } => self.tracks.get(path) != other.tracks.get(path),
            LaidBy::Zone(at) => self.zones.get(*at).is_none_or(|z| !other.zones.contains(z)),
            LaidBy::Artwork(at) => self.artwork.get(*at).is_none_or(|a| !other.artwork.contains(a)),
            LaidBy::Generated(at) => self
                .generated
                .get(*at)
                .is_none_or(|g| !other.generated.contains(g)),
            LaidBy::Router { .. } | LaidBy::FanOut { .. } => false,
        }
    }
}
