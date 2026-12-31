//! Bodies and where they stand (spec section 14.4): those of parts, stated by the part or its land pattern, and those of
//! modules and bought parts beside the board, such as an enclosure.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::Angle;
use zap_geom::cad::Pose;
use zap_geom::footprint::Material;
use zap_geom::mech::{Fixture, StatedBody};

use super::super::query::eval::Args;
use super::super::query::facts::Fact;
use super::super::query::fragment::{Finding, Fragment};
use super::super::query::geometry::{self, Leaves};
use super::super::query::value::{Struct, Value};
use super::super::query::world::World;
use super::layout::conflict;
use super::read::Read;
use super::shape::given;
use super::{Lowered, codes};

pub mod device;

/// The answers inside a land pattern, whose parameters are constants.
struct Constants;

impl Leaves for Constants {}

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let main = read.main_board();
    let mounts = mounts(read, out);
    let beside = device::beside(read.w, read.design);
    let mut stated: BTreeMap<usize, Vec<StatedBody>> = BTreeMap::new();
    for (at, fact) in read.facts("mech", "Body") {
        let body = body(read.w, fact, &|v| read.force(at, v).ok());
        stated.entry(at).or_default().extend(body);
    }
    for at in 0..read.design.instances.len() {
        if !read.is_component(at) {
            continue;
        }
        let pattern = pattern(read, at);
        let is_beside = beside.contains(&at);
        // A part that only has a body has nothing to solder.
        let is_bare = stated.contains_key(&at) && !has_package(read, at);
        if mounts.contains_key(&at) || is_beside || is_bare {
            out.design.take_off_board(read.path_of(at));
        }
        if let Some(pattern) = pattern {
            let of = stated.entry(at).or_default();
            let def = read
                .w
                .program
                .std_def("mech", super::super::program::Space::Value, "Body");
            for fact in pattern.facts.iter().filter(|f| Some(f.value.def) == def) {
                let force = |v: &Value| geometry::force(read.w, v, &mut Constants);
                if let Err(fault) = force(&Value::Struct(Arc::clone(&fact.value))) {
                    out.found(read, at, Finding::error(fault.code, fact.loc, fault.message));
                }
                of.extend(body(read.w, fact, &|v| force(v).ok()));
            }
        }
    }
    out.mechanics.device = device::device(read, &mounts, &stated);
    let above = read.around(main).filter_map(|i| mounts.get(&i));
    let board = above.fold(Pose::default(), |pose, mount| pose.then(mount));
    for (at, bodies) in stated.into_iter().filter(|(_, b)| !b.is_empty()) {
        let path = read.path_of(at);
        if out.design.is_on_board(&path) {
            out.mechanics.parts.insert(path, bodies);
            continue;
        }
        let (on, pose) = placed(read, &mounts, at, main, &board);
        let on = on.map(|i| read.path_of(i));
        out.mechanics.fixtures.push(Fixture {
            path,
            on,
            pose,
            bodies,
        });
    }
}

/// The pose of an instance in the frame of the board `main`, or in that of an instance on it whose place the layout
/// knows. `board` is the pose of the board in the frame of the root. Beside the board, an instance that nothing places
/// stands in the frame of the one around it.
fn placed(
    read: &Read<'_, '_>,
    mounts: &BTreeMap<usize, Pose>,
    at: usize,
    main: usize,
    board: &Pose,
) -> (Option<usize>, Pose) {
    let on_board = read.around(at).any(|i| i == main);
    let mut pose = Pose::default();
    for i in read.around(at) {
        if i == main {
            return (None, pose);
        }
        match mounts.get(&i) {
            Some(mount) => pose = pose.then(mount),
            None if on_board => return (Some(i), pose),
            None => {}
        }
    }
    (None, pose.then(&board.inverse()))
}

fn mounts(read: &Read<'_, '_>, out: &mut Lowered) -> BTreeMap<usize, Pose> {
    let mut all: Vec<(usize, usize, &Fact, Pose)> = Vec::new();
    for (at, fact) in read.facts("mech", "Mount") {
        let force = |v: &Value| read.force(at, v).ok();
        let subject = given(fact.value.field("subject")).and_then(|s| read.instance(at, s));
        match (subject, pose(&fact.value, &force)) {
            (Some(subject), Some(pose)) => all.push((subject, at, fact, pose)),
            (Some(subject), None) if !is_told(read, at, fact) => {
                let path = read.path_of(subject);
                let message = format!("`{path}` stands nowhere: this place is not a number yet");
                out.found(read, at, Finding::error(codes::MECH_UNPLACED, fact.loc, message));
            }
            _ => {}
        }
    }
    // The outer statement holds, as for a pose on the board.
    all.sort_by_cached_key(|(_, at, fact, _)| {
        (read.depth(*at), read.path_of(*at), fact.identity.to_string())
    });
    let mut first: BTreeMap<usize, (&Fact, Pose)> = BTreeMap::new();
    for (subject, at, fact, pose) in all {
        match first.get(&subject) {
            Some((outer, held)) if *held != pose => {
                let what = format!("the place of `{}`", read.path_of(subject));
                conflict(read, out, (at, fact), outer, &what);
            }
            Some(_) => {}
            None => drop(first.insert(subject, (fact, pose))),
        }
    }
    first
        .into_iter()
        .map(|(subject, (_, pose))| (subject, pose))
        .collect()
}

/// Whether another finding says why the numbers of `fact` are not known: a type that is wrong, or a range.
fn is_told(read: &Read<'_, '_>, at: usize, fact: &Fact) -> bool {
    fn is_broken(value: &Value) -> bool {
        match value.plain() {
            Value::Tuple(items) => items.iter().any(is_broken),
            value => value.is_error(),
        }
    }
    let is_flat = |v: &Value| matches!(v.plain(), Value::Tuple(items) if items.len() != 3);
    fact.value.field("at").is_some_and(is_flat)
        || fact.value.fields.iter().any(|(_, v)| is_broken(v))
        || !read.faults_of(at, fact).is_empty()
}

type Force<'f> = &'f dyn Fn(&Value) -> Option<Value>;

fn body(w: &World<'_>, fact: &Fact, force: Force<'_>) -> Option<StatedBody> {
    let field = |name| given(fact.value.field(name)).and_then(force);
    let material = match field("material")?.plain() {
        Value::Variant { def, index, .. } => Material::named(w.variant(*def, *index)?),
        _ => return None,
    };
    Some(StatedBody {
        solid: geometry::solid_of(&field("solid")?)?,
        material,
        pose: pose(&fact.value, force)?,
        span: fact.loc.span(w.program),
    })
}

/// `at`, `rot` about z and before it `tilt` about x and y.
fn pose(of: &Struct, force: Force<'_>) -> Option<Pose> {
    let field = |name| given(of.field(name)).and_then(force);
    let angle = |v: &Value| match v.plain() {
        Value::Quantity(q) => Angle::round_degrees(&q.single()?).map(|(angle, _)| angle.normalized()),
        _ => None,
    };
    let tilt = field("tilt")?;
    let Value::Tuple(tilt) = tilt.plain() else {
        return None;
    };
    let [x, y] = &**tilt else { return None };
    Some(Pose {
        at: geometry::point3_of(&field("at")?)?,
        rot: [angle(x)?, angle(y)?, angle(&field("rot")?)?],
    })
}

/// The value of the parameter `package` of a part.
fn package<'r>(read: &Read<'r, '_>, at: usize) -> Option<&'r Value> {
    let of = read.design.instances.get(at)?;
    of.fragment
        .members
        .iter()
        .find(|(n, _)| &**n == "package")
        .map(|(_, v)| v)
}

fn has_package(read: &Read<'_, '_>, at: usize) -> bool {
    package(read, at).is_some_and(|p| read.variant(p).is_none_or(|name| name != "Unspecified"))
}

/// The land pattern of a part whose package is `Custom(M(..))`.
pub(super) fn pattern(read: &Read<'_, '_>, at: usize) -> Option<Arc<Fragment>> {
    let ("Custom", [(_, of)]) = read.data(package(read, at)?)? else {
        return None;
    };
    let Value::Module(of) = of.plain() else {
        return None;
    };
    let values = of.args.iter().map(|(name, value)| {
        let value = read
            .quantity(at, value)
            .map_or_else(|| value.clone(), Value::from);
        (Arc::clone(name), value)
    });
    let args = Args {
        values: values.collect(),
        ..Args::default()
    };
    Some(read.w.fragment(of.def, args))
}
