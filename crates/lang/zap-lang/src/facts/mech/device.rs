//! What a design of several boards says about how they stand (spec section 14.4): the `place`s, the mating faces of the
//! connectors, which of them are in each other, and the cables between plugs. Which connector a mate is about follows from
//! the nets of its contacts, as in the netlist.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, math};
use zap_geom::cad::Pose;
use zap_geom::footprint::Options;
use zap_geom::mech::StatedBody;
use zap_geom::mech::device::{Beside, Cable, Device, Mate};
use zap_model::Path as ModelPath;

use super::super::super::packages;
use super::super::super::program::DefId;
use super::super::super::query::design::Design;
use super::super::super::query::eval::Args;
use super::super::super::query::fragment::Fragment;
use super::super::super::query::geometry;
use super::super::super::query::path::{Key, Path};
use super::super::super::query::quantity::Quantity;
use super::super::super::query::value::{ModuleValue, PointRef, Value};
use super::super::super::query::world::World;
use super::super::read::Read;
use super::{Constants, pattern, pose};

/// Insulation around a core, for the picture of a cable.
const INSULATION: f64 = 0.4e-3;
/// More than any connector has.
const MAX_CONTACTS: i64 = 1024;

/// The boards that the root of a design holds, each with the call that makes it; none where the root is a board itself or a
/// panel, whose boards are one piece. What a scope around says about the inside of one is not in its call.
pub fn boards(w: &World<'_>, design: &Design) -> Vec<(ModelPath, Arc<ModuleValue>)> {
    let read = Read::new(w, design);
    let call = |at: usize| {
        let of = design.instances.get(at)?;
        let params = &w.module(of.fragment.module)?.params;
        let is_param = |name: &str| {
            params
                .iter()
                .flatten()
                .any(|p| p.name.as_ref().is_some_and(|n| n.name == name))
        };
        let args = of.fragment.members.iter().filter(|(name, _)| is_param(name));
        let args = args.map(|(name, value)| {
            let value = read
                .quantity(at, value)
                .map_or_else(|| value.clone(), Value::from);
            (Arc::clone(name), value)
        });
        let made = ModuleValue {
            def: of.fragment.module,
            args: args.collect(),
        };
        Some((read.path_of(at), Arc::new(made)))
    };
    boards_of(&read).into_iter().filter_map(call).collect()
}

/// The boards by position; of one board on another the outer one.
fn boards_of(read: &Read<'_, '_>) -> Vec<usize> {
    if ["board", "panel"].contains(&read.kind(0)) {
        return Vec::new();
    }
    let all = 0..read.design.instances.len();
    let is_board = |i: &usize| read.kind(*i) == "board";
    all.filter(is_board)
        .filter(|i| !read.around(*i).skip(1).any(|a| is_board(&a)))
        .collect()
}

/// `None` where the design is one board, whatever stands beside it, and no connector of it is mated.
pub(super) fn device(
    read: &Read<'_, '_>,
    mounts: &BTreeMap<usize, Pose>,
    stated: &BTreeMap<usize, Vec<StatedBody>>,
) -> Option<Device> {
    let boards = boards_of(read);
    if boards.is_empty() || boards.len() == 1 && read.facts("mech", "Mated").next().is_none() {
        return None;
    }
    let is_on_board = |at: usize| read.around(at).any(|i| boards.contains(&i));
    let mut out = Device {
        boards: boards.iter().map(|i| read.path_of(*i)).collect(),
        mounts: mounts.iter().map(|(i, pose)| (read.path_of(*i), *pose)).collect(),
        ..Device::default()
    };
    let beside = stated
        .iter()
        .filter(|(at, bodies)| !bodies.is_empty() && !is_on_board(**at));
    out.beside = beside
        .map(|(at, bodies)| Beside {
            path: read.path_of(*at),
            bodies: bodies.clone(),
        })
        .collect();

    for (at, fact) in read.facts("mech", "Mated") {
        let (path, span) = (read.path_of(at), read.span_of(at));
        let half = |name: &str| {
            let points = fact
                .value
                .field(name)
                .map(|v| read.points(at, v))
                .unwrap_or_default();
            let nets: Option<Vec<usize>> = points
                .iter()
                .map(|(i, p)| read.design.net(*i, PointRef::Own(*p)))
                .collect();
            let nets = nets.filter(|n| !n.is_empty())?;
            let kind = points.first().and_then(|(i, p)| interface(read, *i, *p));
            Some(connectors(read, &nets, kind))
        };
        // A half that nobody connected has a finding of its own.
        let (Some(plugs), Some(sockets)) = (half("plug"), half("socket")) else {
            continue;
        };
        match (&plugs[..], &sockets[..]) {
            ([plug], [socket]) => out.mates.push(Mate {
                path,
                plug: read.path_of(*plug),
                socket: read.path_of(*socket),
                span,
            }),
            _ => {
                let (what, found) = match &plugs[..] {
                    [_] => ("socket", &sockets),
                    _ => ("plug", &plugs),
                };
                out.unclear.push((path, span, unclear(read, what, found)));
            }
        }
    }
    cables(read, &is_on_board, &mut out);
    out.faces = faces(read, &out);
    Some(out)
}

fn unclear(read: &Read<'_, '_>, what: &str, found: &[usize]) -> String {
    if found.is_empty() {
        return format!("no connector is the {what} on these nets");
    }
    let names: Vec<String> = found.iter().map(|i| format!("`{}`", read.path_of(*i))).collect();
    format!(
        "{} are on the same nets, so either can be the {what}",
        names.join(" and ")
    )
}

/// The parts beside the boards of a design that has some: nothing is soldered there.
pub(in super::super::super) fn beside(w: &World<'_>, design: &Design) -> BTreeSet<usize> {
    let read = Read::new(w, design);
    let boards = boards_of(&read);
    let all = 0..design.instances.len();
    let is_beside = |i: &usize| !boards.is_empty() && !read.around(*i).any(|a| boards.contains(&a));
    all.filter(is_beside).collect()
}

/// The land pattern of a part, by its own `package` module or by the one std has for its package.
fn land(read: &Read<'_, '_>, at: usize) -> Option<Arc<Fragment>> {
    if let Some(own) = pattern(read, at) {
        return Some(own);
    }
    let part = &*read.design.instances.get(at)?.fragment;
    let pins = packages::pins(part).len();
    let of = packages::module_of(
        read.w,
        part.member("package")?,
        pins,
        Some(part),
        &Options::default(),
    )?;
    let args = Args {
        values: of.args.clone(),
        ..Args::default()
    };
    Some(read.w.fragment(of.def, args))
}

/// The mating face of each connector of `device` that states one, itself or in its land pattern.
fn faces(read: &Read<'_, '_>, device: &Device) -> BTreeMap<ModelPath, Pose> {
    let mut out = BTreeMap::new();
    for (at, fact) in read.facts("mech", "MatingFace") {
        if let Some(face) = pose(&fact.value, &|v| read.force(at, v).ok()) {
            out.entry(read.path_of(at)).or_insert(face);
        }
    }
    let space = super::super::super::program::Space::Value;
    let def = read.w.program.std_def("mech", space, "MatingFace");
    let mated = device.mates.iter().flat_map(|m| [&m.plug, &m.socket]);
    let asked: BTreeSet<&ModelPath> = mated.chain(device.cables.iter().flat_map(|c| &c.ends)).collect();
    for at in 0..read.design.instances.len() {
        if !asked.contains(&read.path_of(at)) {
            continue;
        }
        let Some(pattern) = land(read, at) else { continue };
        let fact = pattern.facts.iter().find(|f| Some(f.value.def) == def);
        let force = |v: &Value| geometry::force(read.w, v, &mut Constants).ok();
        if let Some(face) = fact.and_then(|f| pose(&f.value, &force)) {
            out.entry(read.path_of(at)).or_insert(face);
        }
    }
    out
}

/// `contact.pin` and 3 of `contact.pin[3]`.
fn contact(path: &Path) -> Option<(Path, i64)> {
    let list = path.collection()?;
    let index = (0..MAX_CONTACTS).find(|i| list.key(Key::Int(*i)) == *path)?;
    Some((list, index))
}

/// The interface that a contact belongs to: `PlugFace`.
fn interface(read: &Read<'_, '_>, at: usize, point: u32) -> Option<DefId> {
    let fragment = &read.design.instances.get(at)?.fragment;
    let path = &fragment.points.get(point as usize)?.path;
    let around = fragment
        .interfaces
        .iter()
        .filter(|(p, _)| path.below(p).is_some());
    around.max_by_key(|(p, _)| p.segs().len()).map(|(_, def)| *def)
}

/// The components of which one list of contacts is on `nets`, in order, with the contacts in an interface `kind`.
fn connectors(read: &Read<'_, '_>, nets: &[usize], kind: Option<DefId>) -> Vec<usize> {
    let mut out = Vec::new();
    for (at, point) in read.pins(nets.first().copied()) {
        let Some(fragment) = read.design.instances.get(at).map(|i| &i.fragment) else {
            continue;
        };
        let first = fragment.points.get(point as usize).and_then(|p| contact(&p.path));
        let Some((list, 0)) = first else { continue };
        let on_nets = nets.iter().zip(0..).all(|(net, i)| {
            let path = list.key(Key::Int(i));
            let point = fragment.points.iter().zip(0..).find(|(p, _)| p.path == path);
            point.is_some_and(|(_, p)| read.design.net(at, PointRef::Own(p)) == Some(*net))
        });
        if on_nets && (kind.is_none() || interface(read, at, point) == kind) && !out.contains(&at) {
            out.push(at);
        }
    }
    out
}

/// The instances with cores between two connectors beside the boards.
fn cables(read: &Read<'_, '_>, is_on_board: &dyn Fn(usize) -> bool, out: &mut Device) {
    let mut cores: BTreeMap<usize, Vec<_>> = BTreeMap::new();
    for conductor in read.design.conductors(read.w) {
        if &*conductor.kind == "core" {
            cores.entry(conductor.instance).or_default().push(conductor);
        }
    }
    for (at, cores) in cores {
        let end = |side: usize| {
            let nets: Vec<usize> = cores.iter().map(|c| c.ends[side]).collect();
            let on = |i: usize| {
                nets.iter()
                    .all(|n| read.pins(Some(*n)).iter().any(|(at, _)| *at == i))
            };
            let first = read.pins(nets.first().copied());
            let mut found = first.into_iter().map(|(i, _)| i);
            found.find(|i| *i != at && !is_on_board(*i) && on(*i))
        };
        let (Some(a), Some(b), Some(first)) = (end(0), end(1), cores.first()) else {
            continue;
        };
        let nm = |b| Nm::round_metres(&b).map(|(nm, _)| nm);
        let length = first.length.as_ref().map(Quantity::hull);
        out.cables.push(Cable {
            path: read.path_of(at),
            ends: [read.path_of(a), read.path_of(b)],
            length: length.and_then(|l| Some((l.lower().and_then(nm)?, l.upper().and_then(nm)?))),
            diameter: diameter(cores.len(), first.section.as_ref()),
            span: read.span_of(at),
        });
    }
}

/// About how thick a bundle of `cores` is: round cores fill three quarters of it.
fn diameter(cores: usize, section: Option<&Quantity>) -> Nm {
    let area = section
        .and_then(|s| s.hull().upper())
        .map_or(0.25e-6, |b| b.to_f64());
    let core = 2.0 * math::sqrt(area / core::f64::consts::PI) + 2.0 * INSULATION;
    let around = match cores {
        1 => 1.0,
        2 => 2.0,
        n => math::sqrt(n as f64 / 0.75),
    };
    Nm(round_f64_to_i64(core * around * 1e9).unwrap_or(1_000_000))
}
