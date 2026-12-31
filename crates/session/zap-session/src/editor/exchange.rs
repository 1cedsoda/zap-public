//! What a message from mechanical design (IDX, IDF) asks for, as operations on the statements behind it
//! ([`zap_protocol::Request::Exchange`]).
//!
//! The message is compared with the board both sides last had, which is the file [`BOARD_FILE`] of the project: what
//! differs there is what the other side changed, and what the design changed since stays. A statement that reads its
//! shape from that file follows it, so nothing is written for it.

use std::collections::BTreeSet;

use zap_base::num::Nm;
use zap_build::Build;
use zap_build::exchange::Mechanical;
use zap_geom::layers::Side as Face;
use zap_geom::mech::exchange::{Contour, Exchange, Hole, Limit, Ring, SLACK, Station, Subject};
use zap_io::{idf, idx};
use zap_lang::facts::StatedFact;
use zap_model::{Path, Placed};
use zap_protocol::op::{ObjectPath, Operation, Side};

pub(super) use zap_protocol::drawing::BOARD_FILE;

use crate::ops::text::decimal;

/// The components of `std::mech` that are one hole, and the hole they are without arguments.
const PLAIN: &str = "MountingHole";
const PLATED: &str = "PlatedMountingHole";
const DEFAULT_DRILL: Nm = Nm(3_200_000);
/// How much wider than the hole the pad of a plated one is by default; no file says it.
const PLATED_RING: Nm = Nm(2_800_000);

fn package(drill: Nm, pad: Nm) -> String {
    format!("MountingHole {{ drill: {}, pad: {} }}", mm(drill.0), mm(pad.0))
}
/// One thing the other side changed.
pub(super) struct Change {
    /// For people: `the outline`, `j1`.
    pub what: String,
    pub ops: Vec<Operation>,
}

pub(super) struct Incoming {
    pub changes: Vec<Change>,
    /// The whole board after the message, for [`BOARD_FILE`].
    pub file: String,
    /// What is not taken over, for people.
    pub left_out: Vec<String>,
}

/// The project the message is about.
pub(super) struct Target<'a> {
    pub build: &'a Build,
    /// The name of the root component.
    pub root: &'a str,
    /// Its sources, for names that are free.
    pub texts: &'a [String],
}

/// `data` is an IDX or IDF file, `known` the content of [`BOARD_FILE`], if the project has it. The error is for people.
pub(super) fn incoming(project: &Target<'_>, data: &[u8], known: Option<&[u8]>) -> Result<Incoming, String> {
    let build = project.build;
    let ours = build.mechanical();
    let before = match known {
        Some(file) => idx::read(file).map_err(|e| e.message())?.board,
        None => ours.board.clone(),
    };
    let message = if idf::is_idf(data) {
        idf::read(data, &before).map_err(|e| e.message())?
    } else {
        idx::read(data).map_err(|e| e.message())?
    };
    let after = message.on(&before);
    let options = idx::Options {
        name: build.name().to_owned(),
        ..idx::Options::default()
    };
    let mut out = Compare {
        build,
        project,
        ours: &ours,
        before: &before,
        after: &after,
        changes: Vec::new(),
        left_out: message.notes.clone(),
    };
    out.outline();
    out.parts();
    out.holes();
    out.limits();
    Ok(Incoming {
        file: idx::baseline(&after, &options),
        changes: out.changes,
        left_out: out.left_out,
    })
}

struct Compare<'a> {
    build: &'a Build,
    project: &'a Target<'a>,
    ours: &'a Mechanical,
    before: &'a Exchange,
    after: &'a Exchange,
    changes: Vec<Change>,
    left_out: Vec<String>,
}

fn mm(v: i64) -> String {
    decimal(v, 1_000_000, 6, "mm")
}

/// A layer of [`BOARD_FILE`] as an area.
fn from_file(layer: &str) -> String {
    let layer = layer
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('{', "{{")
        .replace('}', "}}");
    format!("import_shape(\"/{BOARD_FILE}\", layer: \"{layer}\").closed()")
}

/// Written out where it is a rectangle or a circle, for these are easier to read and to change than a file.
fn area(contour: &Contour, layer: &str) -> String {
    let simple = contour.holes.is_empty().then(|| simple(&contour.outer)).flatten();
    simple.unwrap_or_else(|| from_file(layer))
}

fn simple(ring: &Ring) -> Option<String> {
    let at = |x: i64, y: i64, name: &str| match (x, y) {
        (0, 0) => String::new(),
        _ => format!(", {name}: ({}, {})", mm(x), mm(y)),
    };
    if let Some((center, d)) = ring.as_circle() {
        return Some(format!(
            "circle({}{})",
            mm(d.0),
            at(center.x.0, center.y.0, "center")
        ));
    }
    let sides = ring.sides();
    let xs = || sides.iter().map(|s| s.from.x.0);
    let ys = || sides.iter().map(|s| s.from.y.0);
    let (left, right) = (xs().min()?, xs().max()?);
    let (low, high) = (ys().min()?, ys().max()?);
    let is_corner = |p: zap_base::num::Point2| {
        let is = |v: i64, a: i64, b: i64| v == a || v == b;
        is(p.x.0, left, right) && is(p.y.0, low, high)
    };
    let is_rect = sides.len() == 4 && sides.iter().all(|s| s.arc.is_none() && is_corner(s.from));
    // The center is a whole number of nanometres.
    let is_even = (left + right) % 2 == 0 && (low + high) % 2 == 0;
    (is_rect && is_even).then(|| {
        let center = at((left + right) / 2, (low + high) / 2, "at");
        format!("rect({}, {}{center})", mm(right - left), mm(high - low))
    })
}

fn side_of(side: Face) -> Side {
    if side.is_bottom() { Side::Bottom } else { Side::Top }
}

impl Compare<'_> {
    /// The path of an instance from the module that can say something about it: that of the board for its own parts, as
    /// a device has its board as an instance. A board that is itself placed has another frame than the file.
    fn source_path(&self, path: &str) -> ObjectPath {
        let own = self.ours.outline.as_ref().and_then(|outline| {
            let rest = path.strip_prefix(&outline.instance)?.strip_prefix('.')?;
            (self.stated_place(&outline.instance).is_none()).then_some((outline.module.as_str(), rest))
        });
        let (module, path) = own.unwrap_or((self.project.root, path));
        let mut segments = vec![module.to_owned()];
        segments.extend(ObjectPath::parse(path).segments);
        ObjectPath::new(segments)
    }

    fn change(&mut self, what: impl Into<String>, ops: Vec<Operation>) {
        self.changes.push(Change {
            what: what.into(),
            ops,
        });
    }

    /// Whether the statement takes its value from the file, itself or through the `let`s it names.
    fn follows(&self, span: zap_base::diag::Span) -> bool {
        let Ok(source) = self.build.world().source(span.file) else {
            return false;
        };
        let text = source.text();
        let mut waiting = vec![text.get(span.start as usize..span.end as usize).unwrap_or("")];
        let mut seen = BTreeSet::new();
        while let Some(statement) = waiting.pop() {
            if statement.contains(&format!("{BOARD_FILE}\"")) {
                return true;
            }
            let words = statement.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            for word in words.filter(|w| !w.is_empty()) {
                if seen.insert(word)
                    && let Some(at) = text.find(&format!("let {word} = "))
                    && let Some(line) = text.get(at..).and_then(|rest| rest.lines().next())
                {
                    waiting.push(line);
                }
            }
        }
        false
    }

    fn argument(&self, of: &StatedFact, param: &str, value: Option<String>) -> Operation {
        Operation::SetFactArgument {
            in_component: Some(of.module.clone()),
            fact: of.fact.clone(),
            param: param.to_owned(),
            value_text: value,
        }
    }

    /// The module of the board, which new statements go into: a device has its board as an instance.
    fn home(&self) -> &str {
        let stated = self.ours.outline.as_ref();
        stated.map_or(self.project.root, |outline| &outline.module)
    }

    fn state(&self, statement: String) -> Operation {
        Operation::SetFact {
            in_component: Some(self.home().to_owned()),
            facet: Some("layout".to_owned()),
            statement,
        }
    }

    fn outline(&mut self) {
        let Some(new) = &self.after.outline else { return };
        let is = |old: &Option<Contour>| old.as_ref().is_some_and(|old| old.is_close(new));
        if is(&self.before.outline) || is(&self.ours.board.outline) {
            return;
        }
        let text = area(new, "BOARD");
        let ops = match &self.ours.outline {
            Some(stated) if self.follows(stated.span) => Vec::new(),
            Some(stated) => vec![
                self.argument(stated, "shape", Some(text)),
                // Its corners are in the shape now.
                self.argument(stated, "radius", None),
            ],
            None => vec![self.state(format!("board_outline({text})"))],
        };
        self.change("the outline", ops);
    }

    fn place(&self, path: &str, to: &Station) -> Operation {
        Operation::SetPlacement {
            instance: self.source_path(path),
            x_nm: to.at.x.0,
            y_nm: to.at.y.0,
            rot_udeg: to.rot.normalized().0,
            side: side_of(to.side),
            locked: self.is_locked(path),
        }
    }

    fn stated_place(&self, path: &str) -> Option<&Placed> {
        self.build.elaborated().placements.get(&Path::parse(path)?)
    }

    fn is_locked(&self, path: &str) -> bool {
        self.stated_place(path).is_some_and(|p| p.locked)
    }

    fn follows_place(&self, path: &str) -> bool {
        self.stated_place(path).is_some_and(|p| self.follows(p.span))
    }

    fn parts(&mut self) {
        for new in &self.after.parts {
            let find = |of: &Exchange| of.parts.iter().find(|p| p.tag.meets(&new.tag)).map(|p| p.station);
            let Some(our) = self.ours.board.parts.iter().find(|p| p.tag.meets(&new.tag)) else {
                if find(self.before).is_none() {
                    let name = &new.designator;
                    self.left_out
                        .push(format!("the part `{name}` is new; add it to the circuit"));
                }
                continue;
            };
            let same = |old: Option<Station>| old.is_some_and(|old| old.is_close(&new.station));
            if same(find(self.before)) || our.station.is_close(&new.station) {
                continue;
            }
            let path = our.tag.name().to_owned();
            let ops = if self.follows_place(&path) {
                Vec::new()
            } else {
                vec![self.place(&path, &new.station)]
            };
            self.change(format!("the place of `{path}`"), ops);
        }
        for old in &self.before.parts {
            let is_there = |of: &Exchange| of.parts.iter().any(|p| p.tag.meets(&old.tag));
            if !is_there(self.after) && is_there(&self.ours.board) {
                self.left_out.push(format!(
                    "the part `{}` is gone; remove it from the circuit if it is not needed",
                    old.designator
                ));
            }
        }
    }

    fn holes(&mut self) {
        let round = |hole: &Hole| hole.ring.as_circle();
        let near = |a: i64, b: i64| (a - b).abs() <= SLACK.0;
        for new in &self.after.holes {
            let Some((center, d)) = round(new) else { continue };
            let find = |of: &Exchange| of.holes.iter().find(|h| h.tag.meets(&new.tag)).cloned();
            let is_same = |old: &Hole| {
                round(old).is_some_and(|(c, e)| {
                    near(c.x.0, center.x.0) && near(c.y.0, center.y.0) && near(d.0, e.0)
                })
            };
            let before = find(self.before);
            if before.as_ref().is_some_and(is_same) {
                continue;
            }
            // One that was added here after an earlier message has a name of ours, not theirs.
            let by_place = |old: &Hole| {
                self.ours
                    .board
                    .holes
                    .iter()
                    .find(|h| same_ring(&h.ring, &old.ring))
            };
            let our = self.ours.board.holes.iter().find(|h| h.tag.meets(&new.tag));
            let our = our.or_else(|| before.as_ref().and_then(by_place)).cloned();
            let Some(our) = our else {
                self.new_hole(new, center, d);
                continue;
            };
            if is_same(&our) {
                continue;
            }
            let name = our.tag.name().to_owned();
            let Some((from, was)) = round(&our) else { continue };
            let Some(part) = our.part.filter(|_| our.is_mounting) else {
                self.left_out
                    .push(format!("the hole `{name}` belongs to a part and moves with it"));
                continue;
            };
            if !near(d.0, was.0) {
                match self.drilled(&part, was, d) {
                    Some(op) => self.change(format!("the hole `{part}` to {}", mm(d.0)), vec![op]),
                    None => self.left_out.push(format!(
                        "the hole `{name}` is {} wide now; its statement does not say the width itself",
                        mm(d.0)
                    )),
                }
            }
            let placements = &self.build.layout().board.placements;
            let Some(world) = Path::parse(&part).and_then(|p| placements.world(&p)) else {
                continue;
            };
            let at = world.frame.translation;
            let to = Station {
                at: zap_base::num::Point2::new(
                    zap_base::num::Nm(at.x.0 + center.x.0 - from.x.0),
                    zap_base::num::Nm(at.y.0 + center.y.0 - from.y.0),
                ),
                rot: world.frame.rotation,
                side: world.side,
            };
            if to.at.x == at.x && to.at.y == at.y {
                continue;
            }
            let ops = vec![self.place(&part, &to)];
            self.change(format!("the hole `{part}`"), ops);
        }
        for old in &self.before.holes {
            let is_there = |of: &Exchange| of.holes.iter().any(|h| h.tag.meets(&old.tag));
            if !is_there(self.after) && is_there(&self.ours.board) {
                self.left_out.push(format!(
                    "the hole `{}` is gone; remove its part if it is not needed",
                    old.tag.name()
                ));
            }
        }
    }

    fn new_hole(&mut self, hole: &Hole, center: zap_base::num::Point2, d: zap_base::num::Nm) {
        let at = format!("({}, {})", mm(center.x.0), mm(center.y.0));
        let (component, pad) = match hole.plated {
            true => (PLATED, Nm(d.0 + PLATED_RING.0)),
            false => (PLAIN, Nm::ZERO),
        };
        let name = self.free_name("hole");
        let module = self.home().to_owned();
        let instance = ObjectPath::new(vec![module.clone(), name.clone()]);
        let mut ops: Vec<Operation> = self.import_of(component).into_iter().collect();
        ops.extend([
            Operation::AddInstance {
                component: component.to_owned(),
                name: name.clone(),
                args: vec![("package".to_owned(), package(d, pad))],
                in_component: Some(module),
            },
            Operation::SetPlacement {
                instance,
                x_nm: center.x.0,
                y_nm: center.y.0,
                rot_udeg: 0,
                side: Side::Top,
                locked: false,
            },
        ]);
        let what = match hole.plated {
            true => format!(
                "a new plated hole of {} at {at}, whose net is still to be stated",
                mm(d.0)
            ),
            false => format!("a new hole of {} at {at}", mm(d.0)),
        };
        self.change(what, ops);
    }

    /// `use std::mech::MountingHole`, unless the file of the board has it.
    fn import_of(&self, component: &str) -> Option<Operation> {
        let root = self.home();
        let is_home = |text: &&String| {
            let mut kinds = ["board", "module", "component"].iter();
            kinds.any(|kind| text.contains(&format!("{kind} {root}(")))
        };
        let home = self.project.texts.iter().find(is_home)?;
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let has = |line: &str| {
            line.trim_start().starts_with("use std::mech::")
                && (line.contains('*') || line.split(|c| !is_word(c)).any(|w| w == component))
        };
        let path = format!("std::mech::{component}");
        let is_added = |op: &Operation| matches!(op, Operation::AddImport { path: p, .. } if *p == path);
        if home.lines().any(has) || self.changes.iter().flat_map(|c| &c.ops).any(is_added) {
            return None;
        }
        Some(Operation::AddImport {
            path,
            in_component: Some(root.to_owned()),
        })
    }

    /// The hole of `part` with the diameter `to`, if its statement says `from` itself or leaves it to the default.
    fn drilled(&self, part: &str, from: Nm, to: Nm) -> Option<Operation> {
        let instance = self.build.elaborated().design.instance(&Path::parse(part)?)?;
        let source = self.build.world().source(instance.span.file).ok()?;
        let span = instance.span.start as usize..instance.span.end as usize;
        let statement = source.text().get(span)?;
        let value_text = match statement.split_once("package:") {
            Some((_, rest)) => {
                let rest = rest.trim_start();
                let call = rest.get(..=rest.find('}')?)?;
                let (head, tail) = call.split_once("drill:")?;
                if !head.trim_end().ends_with(['{', ',']) || !head.starts_with(PLAIN) {
                    return None;
                }
                let end = tail.find([',', '}'])?;
                let (said, rest) = tail.split_at(end);
                if zap_base::grid::parse_step(said)? != from {
                    return None;
                }
                let space = if said.ends_with(' ') { " " } else { "" };
                format!("{head}drill: {}{space}{rest}", mm(to.0))
            }
            None if from == DEFAULT_DRILL => match instance.type_name() {
                PLAIN => package(to, Nm::ZERO),
                PLATED => package(to, Nm(to.0 + PLATED_RING.0)),
                _ => return None,
            },
            None => return None,
        };
        Some(Operation::SetArgument {
            instance: self.source_path(part),
            param: "package".to_owned(),
            value_text,
        })
    }

    fn free_name(&self, stem: &str) -> String {
        let design = &self.build.elaborated().design;
        let added = |name: &str| {
            let is = |op: &Operation| matches!(op, Operation::AddInstance { name: n, .. } if n == name);
            self.changes.iter().flat_map(|c| &c.ops).any(is)
        };
        // Of any module: the board may be deeper than the root.
        let paths: BTreeSet<String> = design.instances().keys().map(ToString::to_string).collect();
        let is_there = |name: &str| paths.iter().any(|p| p.rsplit('.').next() == Some(name));
        let is_free = |name: &str| !is_there(name) && !added(name);
        let mut names = (1u32..).map(|n| format!("{stem}{n}"));
        names.find(|n| is_free(n)).unwrap_or_else(|| stem.to_owned())
    }

    /// The limit of the design that is `limit`, also where the other side has a name of its own for it.
    fn our_limit(&self, limit: &Limit) -> Option<(&StatedFact, &Limit)> {
        let ours = &self.ours.board.limits;
        let named = ours.iter().find(|l| l.tag.meets(&limit.tag));
        let old = self.before.limits.iter().find(|l| l.tag.meets(&limit.tag));
        let our = named.or_else(|| ours.iter().find(|l| old.is_some_and(|old| old.is_close(l))))?;
        Some((self.ours.limits.get(our.tag.name())?, our))
    }

    fn limits(&mut self) {
        let mut done = BTreeSet::new();
        for new in &self.after.limits {
            let old = self.before.limits.iter().find(|l| l.tag.meets(&new.tag));
            if old.is_some_and(|old| old.is_close(new)) {
                continue;
            }
            let layer = new.tag.name();
            let Some((stated, our)) = self.our_limit(new).map(|(s, l)| (s.clone(), l.clone())) else {
                // One that is here already under another name.
                if !self.ours.board.limits.iter().any(|l| l.is_close(new)) {
                    self.new_limit(new);
                }
                continue;
            };
            if our.is_close(new) || !done.insert((stated.module.clone(), stated.fact.clone())) {
                continue;
            }
            let mut ops = Vec::new();
            if !our.area.is_close(&new.area) && !self.follows(stated.span) {
                ops.push(self.argument(&stated, "area", Some(area(&new.area, layer))));
            }
            if let Some(height) = new.height.filter(|h| our.height.is_some_and(|o| o != *h)) {
                ops.push(self.argument(&stated, "height", Some(mm(height.0))));
            }
            if (our.side, our.of) != (new.side, new.of) {
                let note = format!("`{layer}` is about another side or other things now");
                self.left_out.push(note);
            }
            self.change(format!("the area `{}`", stated.fact), ops);
        }
        let gone = |old: &&Limit| !self.after.limits.iter().any(|l| l.tag.meets(&old.tag));
        let gone: Vec<Limit> = self.before.limits.iter().filter(gone).cloned().collect();
        for old in gone {
            let Some(stated) = self.our_limit(&old).map(|(s, _)| s.clone()) else {
                continue;
            };
            if !done.insert((stated.module.clone(), stated.fact.clone())) {
                continue;
            }
            let op = Operation::RemoveFact {
                in_component: Some(stated.module.clone()),
                fact: stated.fact.clone(),
            };
            self.change(format!("the area `{}` is gone", stated.fact), vec![op]);
        }
    }

    fn new_limit(&mut self, limit: &Limit) {
        let layer = limit.tag.name();
        let of = match limit.of {
            Subject::Copper => "copper",
            Subject::Vias => "vias",
            Subject::Parts => "parts",
            Subject::TestPoints | Subject::Other => {
                let note = format!("`{layer}` limits something the design has no statement for");
                self.left_out.push(note);
                return;
            }
        };
        if limit.inside {
            let note =
                format!("`{layer}` is an area to stay inside of, which the design has no statement for");
            self.left_out.push(note);
            return;
        }
        let shape = area(&limit.area, layer);
        let name = self.free_let(layer);
        let call = match (limit.of, limit.height) {
            (Subject::Parts, Some(height)) => format!("keepin({shape}, height: {})", mm(height.0)),
            _ => {
                let on = match limit.side {
                    None => "",
                    Some(Face::Top) => ", on: [top]",
                    Some(Face::Bottom) => ", on: [bottom]",
                };
                format!("keepout({shape}{on}, of: {of})")
            }
        };
        let op = self.state(format!("let {name} = {call}"));
        self.change(format!("a new area `{layer}`"), vec![op]);
    }

    /// A name for a statement after what the other side calls it.
    fn free_let(&self, of: &str) -> String {
        let is_plain = |c: char| c.is_ascii_alphanumeric();
        let plain: String = of
            .chars()
            .map(|c| if is_plain(c) { c.to_ascii_lowercase() } else { '_' })
            .collect();
        let plain = plain.trim_matches('_');
        let stem = match plain.chars().next() {
            Some(c) if c.is_ascii_alphabetic() => plain.to_owned(),
            Some(_) => format!("area_{plain}"),
            None => "area".to_owned(),
        };
        let texts = self.project.texts;
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let added = |name: &str| {
            let is = |op: &Operation| matches!(op, Operation::SetFact { statement, .. } if statement.starts_with(&format!("let {name} ")));
            self.changes.iter().flat_map(|c| &c.ops).any(is)
        };
        let taken = |name: &str| {
            added(name)
                || texts
                    .iter()
                    .any(|t| t.split(|c| !is_word(c)).any(|word| word == name))
        };
        if !taken(&stem) {
            return stem;
        }
        let next = (2u32..).map(|n| format!("{stem}_{n}")).find(|n| !taken(n));
        next.unwrap_or(stem)
    }
}

fn same_ring(a: &Ring, b: &Ring) -> bool {
    let contour = |ring: &Ring| Contour {
        outer: ring.clone(),
        holes: Vec::new(),
    };
    contour(a).is_close(&contour(b))
}
