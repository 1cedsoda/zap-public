//! Poses, the board's edge and regions, pours and routes.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_geom::board::{Placement, Placements};
use zap_geom::poly::Shape;
use zap_geom::sketch::Frame;
use zap_model::{
    ArtworkKind, ArtworkLayer, ArtworkSpec, AutoRouteSpec, BreakLineSpec, BreakUse, ImpedanceSpec,
    KeepinSpec, KeepoutSpec, LayoutConstraint, LayoutRule, LengthBound, PlaceAnchor, PlaceAxis, Placed, Pose,
    RoomSpec, ViaKind, ZONE_CLEARANCE, ZONE_THERMAL, ZoneConnect, ZoneLayer, ZoneShape, ZoneSpec,
};

use super::super::codes as language;
use super::super::incr::ran;
use super::super::program::{DefId, Space};
use super::super::query::design::Design;
use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::select::Element;
use super::super::query::value::{Domain, Loc, Query, Value};
use super::again::{Earlier, Same};
use super::read::Read;
use super::shape::{arg, call, contours, given};
use super::track::is_settled;
use super::{Lowered, codes};

/// Something a fact states about a subject.
struct Said<'f, T> {
    /// The instance that states it.
    at: usize,
    fact: &'f Fact,
    value: T,
}

/// Facts from the root inwards, those of one instance in the order of their names (spec section 8.8).
fn outer_first<T>(read: &Read<'_, '_>, said: &mut [Said<'_, T>]) {
    if said.len() > 1 {
        said.sort_by_cached_key(|s| (read.depth(s.at), read.path_of(s.at), s.fact.identity.to_string()));
    }
}

/// Reports two facts about one thing that differ, at the inner one.
pub(super) fn conflict(
    read: &Read<'_, '_>,
    out: &mut Lowered,
    inner: (usize, &Fact),
    outer: &Fact,
    what: &str,
) {
    let hint = "keep one of them, or replace the inner fact from outside with `override`";
    let finding = Finding::error(
        codes::FACT_CONFLICT,
        inner.1.loc,
        format!("two facts state {what}"),
    );
    let finding = finding.with_label(outer.loc, "the other one").with_hint(hint);
    out.found(read, inner.0, finding);
}

/// `earlier` is a design with the structure of this one, and how they differ.
pub(super) fn build(
    read: &Read<'_, '_>,
    out: &mut Lowered,
    earlier: Option<(&Earlier<'_>, &Same)>,
) -> Option<Poses> {
    out.statements.board = Some(Element::Instance(read.main_board()));
    let carried = earlier.is_some_and(|(earlier, same)| poses_after(read, out, earlier, same).is_some());
    let are_plain = carried || poses(read, out, None);
    let known = are_plain.then(|| Poses {
        placements: out.placements.clone(),
        open: out.layout.poses.clone(),
    });
    outline(read, out);
    regions(read, out);
    waiting(read, out);
    zones(read, out);
    artwork(read, out);
    routes(read, out);
    rooms(read, out);
    keepouts(read, out);
    known
}

fn rooms(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("layout", "Room") {
        let subject = fact.value.field("subject").map(|v| read.instances(at, v));
        let Some(subject) = subject.and_then(|s| s.into_iter().next()) else {
            continue;
        };
        let subject = read.path_of(subject);
        let shape = match given(fact.value.field("area")) {
            None => ZoneShape::Around {
                parts: vec![subject.clone()],
                margin: Some(Nm::ZERO),
            },
            Some(area) => {
                let known = read
                    .solved_area(at, area)
                    .or_else(|| read.zone_shape(at, Some(area)));
                let Some(shape) = known else {
                    if read.is_later(at, area) {
                        let finding = Finding::error(codes::LAYOUT_ROOM, fact.loc, COMPUTED_AREA);
                        out.found(read, at, finding);
                    }
                    continue;
                };
                shape
            }
        };
        out.layout.rooms.push(RoomSpec {
            subject,
            instance: read.path_of(at),
            shape,
            span: fact.loc.span(read.w.program),
        });
    }
}

/// An area nobody can compute before the parts have places.
pub(super) const COMPUTED_AREA: &str = "this follows from where parts lie: only `x.courtyard` and `fits(..)` themselves do so here, nothing made from them";

pub(super) fn axis(read: &Read<'_, '_>, value: Option<&Value>) -> Option<PlaceAxis> {
    match read.variant(given(value)?)? {
        "x" => Some(PlaceAxis::X),
        _ => Some(PlaceAxis::Y),
    }
}

// ---- poses ------------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Stated<'f> {
    at: Vec<Said<'f, &'f Value>>,
    rot: Vec<Said<'f, Angle>>,
    bottom: Vec<Said<'f, bool>>,
    mirror: Vec<Said<'f, PlaceAxis>>,
    locked: Vec<Said<'f, bool>>,
}

/// The first of the outer facts about a part of the pose of `path`; the others must agree.
fn agreed<T: PartialEq + Copy>(
    read: &Read<'_, '_>,
    out: &mut Lowered,
    path: &zap_model::Path,
    said: &mut [Said<'_, T>],
    part: &str,
    same: impl Fn(&Said<'_, T>, &Said<'_, T>) -> bool,
) -> Option<T> {
    outer_first(read, said);
    let (first, rest) = said.split_first()?;
    for other in rest.iter().filter(|o| !same(first, o)) {
        let what = format!("the {part} of `{path}`");
        conflict(read, out, (other.at, other.fact), first.fact, &what);
    }
    Some(first.value)
}

/// The poses of a design where each follows from facts that say the same for every state of the fields and of the other
/// poses, without a finding.
#[derive(Clone, Debug)]
pub(super) struct Poses {
    placements: BTreeMap<zap_model::Path, Placed>,
    /// Those without a position.
    open: BTreeMap<zap_model::Path, Pose>,
}

/// The facts of the type `def` that an instance states.
fn stated(design: &Design, at: usize, def: DefId) -> Option<Vec<&Fact>> {
    Some(design.instances.get(at)?.fragment.facts.of(def).collect())
}

/// The poses of the earlier design, and anew those that an instance states otherwise than then. `None` where that is not
/// enough; nothing is in `out` then.
fn poses_after(read: &Read<'_, '_>, out: &mut Lowered, earlier: &Earlier<'_>, same: &Same) -> Option<()> {
    let known = earlier.kept.poses.as_ref()?;
    let def = read.w.program.std_def("layout", Space::Value, "Placement")?;
    let mut subjects = BTreeSet::new();
    for at in &same.touched {
        let (then, now) = (stated(earlier.design, *at, def)?, stated(read.design, *at, def)?);
        let is_as_long = then.len() == now.len();
        let is_same = |a: &Fact, b: &Fact| {
            let (then, now) = ((earlier.program, a.loc), (read.w.program, b.loc));
            (&a.identity, &a.value, a.guard) == (&b.identity, &b.value, b.guard)
                && earlier.places.is_same(then, now)
        };
        for (i, fact) in then.iter().enumerate().chain(now.iter().enumerate()) {
            if !is_as_long || !then.get(i).zip(now.get(i)).is_some_and(|(a, b)| is_same(a, b)) {
                subjects.extend(given(fact.value.field("subject")).and_then(|s| read.instance(*at, s)));
            }
        }
    }
    let paths: Vec<_> = subjects.iter().map(|s| read.path_of(*s)).collect();
    out.placements.clone_from(&known.placements);
    out.layout.poses.clone_from(&known.open);
    for path in &paths {
        out.placements.remove(path);
        out.layout.poses.remove(path);
    }
    let before = (out.findings.len(), out.layout.constraints.len());
    let mut are_there = true;
    if !earlier.places.are_still() {
        let spans = out.placements.values_mut().map(|p| &mut p.span);
        for span in spans.chain(out.layout.poses.values_mut().map(|p| &mut p.span)) {
            match earlier.places.now(*span) {
                Some(now) => *span = now,
                None => are_there = false,
            }
        }
    }
    if are_there && (subjects.is_empty() || poses(read, out, Some(&subjects))) {
        return Some(());
    }
    out.placements.clear();
    out.layout.poses.clear();
    out.findings.truncate(before.0);
    out.layout.constraints.truncate(before.1);
    None
}

/// Poses the instances that a fact is about, or of these those in `only`. Whether they are [`Poses`].
fn poses(read: &Read<'_, '_>, out: &mut Lowered, only: Option<&BTreeSet<usize>>) -> bool {
    let before = (out.findings.len(), out.layout.constraints.len());
    let mut are_plain = true;
    // Only an instance around another one can name it.
    let stating: Option<BTreeSet<usize>> =
        only.map(|only| only.iter().flat_map(|s| read.around(*s)).collect());
    let mut stated: BTreeMap<usize, Stated<'_>> = BTreeMap::new();
    let mut places: BTreeMap<usize, Loc> = BTreeMap::new();
    for (at, fact) in read.facts("layout", "Placement") {
        let field = |name| given(fact.value.field(name));
        if stating.as_ref().is_some_and(|stating| !stating.contains(&at)) {
            continue;
        }
        let Some(subject) = field("subject").and_then(|s| read.instance(at, s)) else {
            continue;
        };
        if only.is_some_and(|only| !only.contains(&subject)) {
            continue;
        }
        are_plain &= fact.value.fields.iter().all(|(_, v)| is_settled(v));
        let of = stated.entry(subject).or_default();
        if let Some(value) = field("at") {
            of.at.push(Said { at, fact, value });
        }
        if let Some(value) = read.angle(at, field("rot")) {
            of.rot.push(Said { at, fact, value });
        }
        if let Some(value) = field("side").and_then(|v| read.variant(v)) {
            let value = value == "bottom";
            of.bottom.push(Said { at, fact, value });
        }
        if let Some(value) = axis(read, field("mirror")) {
            if let Some(why) = no_mirror_image(read, subject) {
                let message = format!("{why} has no mirror image; `side: bottom` turns it over");
                out.found(read, at, Finding::error(codes::LAYOUT_MIRROR, fact.loc, message));
            } else {
                of.mirror.push(Said { at, fact, value });
            }
        }
        if let Some(Value::Bool(value)) = field("locked") {
            of.locked.push(Said {
                at,
                fact,
                value: *value,
            });
        }
        // The pose exists even if the fact states only what is open.
        places.entry(subject).or_insert(fact.loc);
    }
    let mut waiting = Vec::new();
    for (subject, mut of) in stated {
        ran(|c| &mut c.poses);
        let same = |a: &Said<'_, &Value>, b: &Said<'_, &Value>| match (
            read.point(a.at, Some(a.value)),
            read.point(b.at, Some(b.value)),
        ) {
            (Some(x), Some(y)) => x == y,
            _ => a.at != b.at || a.value == b.value,
        };
        let path = read.path_of(subject);
        let position = agreed(read, out, &path, &mut of.at, "position", same);
        let rotation = agreed(read, out, &path, &mut of.rot, "rotation", |a, b| {
            a.value == b.value
        });
        let bottom = agreed(read, out, &path, &mut of.bottom, "side", |a, b| {
            a.value == b.value
        });
        let mirror = agreed(read, out, &path, &mut of.mirror, "mirror image", |a, b| {
            a.value == b.value
        });
        let locked = agreed(read, out, &path, &mut of.locked, "lock", |a, b| {
            a.value == b.value
        });
        let first = of.at.first().map(|s| (s.at, s.fact.loc));
        let loc = first
            .map(|(_, loc)| loc)
            .or_else(|| places.get(&subject).copied());
        let span = loc.map_or(read.span_of(subject), |l| l.span(read.w.program));
        let placed = Placed {
            rotation: rotation.unwrap_or(Angle::ZERO),
            bottom: bottom.unwrap_or(false),
            mirror,
            locked: locked.unwrap_or(false),
            ..Placed::at(Point2::ORIGIN, span)
        };
        if let (Some(value), Some((at, _))) = (position, first) {
            waiting.push((subject, at, value, placed));
        } else {
            pose(out, path, &placed);
        }
    }
    // An offset from an instance waits for the pose of that instance.
    loop {
        let before = waiting.len();
        waiting.retain(|(subject, at, value, placed)| {
            let position = read.point(*at, Some(value)).or_else(|| {
                are_plain = false;
                beside(read, out, *subject, *at, value)
            });
            if let Some(position) = position {
                out.placements
                    .insert(read.path_of(*subject), Placed { position, ..*placed });
            }
            position.is_none()
        });
        if waiting.len() == before {
            break;
        }
    }
    for (subject, at, value, placed) in waiting {
        let path = read.path_of(subject);
        held(read, out, subject, at, value, &placed);
        pose(out, path, &placed);
    }
    are_plain && before == (out.findings.len(), out.layout.constraints.len())
}

fn pose(out: &mut Lowered, path: zap_model::Path, placed: &Placed) {
    let pose = Pose {
        rotation: placed.rotation,
        bottom: placed.bottom,
        locked: placed.locked,
        span: placed.span,
    };
    out.layout.poses.insert(path, pose);
}

/// Why the layout of an instance has no mirror image (spec section 12.7).
fn no_mirror_image(read: &Read<'_, '_>, subject: usize) -> Option<&'static str> {
    if read.is_component(subject) {
        return Some("a component");
    }
    if read.kind(subject) == "board" {
        return Some("a board");
    }
    let mut inside =
        (subject + 1..read.design.instances.len()).take_while(|i| read.depth(*i) > read.depth(subject));
    inside
        .any(|i| read.kind(i) == "board")
        .then_some("a module that contains a board")
}

fn frames(out: &Lowered) -> Placements {
    Placements::from_placed(&out.placements)
}

/// The transform from the frame of an instance to that of an instance around it; `None` where a pose between them is
/// not known.
pub(super) fn frame_in(read: &Read<'_, '_>, out: &Lowered, inner: usize, outer: usize) -> Option<Frame> {
    let mut frame = Frame::IDENTITY;
    for i in read.around(inner) {
        if i == outer {
            return Some(frame);
        }
        let placed = out.placements.get(&read.path_of(i))?;
        frame = frame.then(&Placement::from_placed(placed).frame())?;
    }
    None
}

/// `rel(anchor, by)` with an instance as anchor, in the frame that contains `subject`.
fn beside(read: &Read<'_, '_>, out: &Lowered, subject: usize, at: usize, value: &Value) -> Option<Point2> {
    let call = call(value).filter(|c| &*c.name == "rel")?;
    let by = read.point(at, arg(call, "by"))?;
    let anchor = given(arg(call, "anchor"))?;
    let around = read.parent(subject)?;
    frame_in(read, out, read.instance(at, anchor)?, around)?.apply_point(by)
}

/// Holds an instance at an offset from something whose place only the board knows: a pad, or a part that is solved.
fn held(read: &Read<'_, '_>, out: &mut Lowered, subject: usize, at: usize, value: &Value, placed: &Placed) {
    let Some(call) = call(value).filter(|c| &*c.name == "rel") else {
        return;
    };
    let (Some(by), Some(anchor)) = (read.point(at, arg(call, "by")), arg(call, "anchor")) else {
        return;
    };
    let Some(anchor) = read.anchor(at, anchor) else {
        return;
    };
    // The offset turns with the part; where its rotation is solved too, it is taken as not turned.
    let host = anchor.instance();
    let turned = match frames(out).world(host) {
        Some(world) => world.frame,
        None => out
            .layout
            .poses
            .get(host)
            .map_or(Frame::IDENTITY, |p| Frame::rotate(p.rotation)),
    };
    let Some(by) = turned.apply_vec(Vec2::new(by.x, by.y)) else {
        return;
    };
    for (axis, by) in [(PlaceAxis::X, by.x), (PlaceAxis::Y, by.y)] {
        out.layout.constraints.push(LayoutConstraint {
            rule: LayoutRule::Dist {
                a: anchor.clone(),
                b: PlaceAnchor::Origin(read.path_of(subject)),
                axis: Some(axis),
                bound: LengthBound::Equal(by),
            },
            span: placed.span,
            scope: zap_model::Path::root(),
        });
    }
}

// ---- the board ----------------------------------------------------------------------------------------------------------------

/// Whether the statement stands in the module of the board in force; reports it where not.
fn on_board(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, what: &str) -> bool {
    if read.board(at) == at {
        return true;
    }
    let message = format!("{what} belongs to the board, and this module is a block on it");
    let finding = Finding::error(codes::LAYOUT_NO_BOARD, fact.loc, message);
    out.found(
        read,
        at,
        finding.with_hint("state it in the layout file of the board"),
    );
    false
}

fn outline(read: &Read<'_, '_>, out: &mut Lowered) {
    let mut said = Vec::new();
    for (at, fact) in read.facts("layout", "BoardOutline") {
        if !on_board(read, out, at, fact, "an outline") {
            continue;
        }
        let radius = read.length(at, fact.value.field("radius")).unwrap_or(Nm::ZERO);
        let Some(value) = read.outline(at, fact.value.field("shape"), radius) else {
            continue;
        };
        said.push(Said { at, fact, value });
    }
    outer_first(read, &mut said);
    let Some((first, rest)) = said.split_first() else {
        return;
    };
    for other in rest.iter().filter(|o| o.at == first.at && o.value != first.value) {
        conflict(
            read,
            out,
            (other.at, other.fact),
            first.fact,
            "the outline of the board",
        );
    }
    // The design model lays out one board.
    if let Some(main) = said.iter().find(|s| s.at == read.main_board()) {
        out.layout.outline = Some((main.value.clone(), main.fact.loc.span(read.w.program)));
        out.statements.outline = Some(read.element(main.at, main.fact));
    }
}

fn regions(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("layout", "Bend") {
        on_board(read, out, at, fact, "a bend");
    }
    for (at, fact) in read.facts("layout", "BreakLine") {
        let field = |name| fact.value.field(name);
        if on_board(read, out, at, fact, "a break line")
            && at == read.main_board()
            && let (Some(from), Some(to)) = (read.point(at, field("from")), read.point(at, field("to")))
        {
            let by = match field("by").and_then(|v| read.variant(v)) {
                Some("score") => BreakUse::Score,
                _ => BreakUse::Tab,
            };
            out.layout.break_lines.push(BreakLineSpec {
                from,
                to,
                by,
                span: fact.loc.span(read.w.program),
            });
        }
    }
    for (at, fact) in read.facts("layout", "Keepin") {
        let field = |name| fact.value.field(name);
        if on_board(read, out, at, fact, "a height limit")
            && let (Some(shape), Some(height)) = (
                read.zone_shape(at, field("area")),
                read.length(at, field("height")),
            )
        {
            out.layout.keepins.push(KeepinSpec {
                instance: read.path_of(at),
                shape,
                height,
                span: fact.loc.span(read.w.program),
            });
            out.statements.keepins.push(read.element(at, fact));
        }
    }
    let mut said = Vec::new();
    for (at, fact) in read.facts("layout", "StackupRegion") {
        if on_board(read, out, at, fact, "a stackup region")
            && let Some(value) = read.shape(at, fact.value.field("area"))
        {
            said.push(Said { at, fact, value });
        }
    }
    outer_first(read, &mut said);
    for (i, region) in said.iter().enumerate() {
        let before = said.iter().take(i);
        if let Some(other) = before
            .filter(|o| o.at == region.at)
            .find(|o| overlap(&o.value, &region.value))
        {
            let message = "two stackup regions overlap: one place of the board has one stackup";
            let finding = Finding::error(codes::LAYOUT_REGION_OVERLAP, region.fact.loc, message);
            out.found(
                read,
                region.at,
                finding.with_label(other.fact.loc, "the other region"),
            );
        }
    }
}

/// Whether two areas share more than an edge.
fn overlap(a: &Shape, b: &Shape) -> bool {
    a.intersection(b).area() > 0
}

// ---- copper -------------------------------------------------------------------------------------------------------------------------

/// A layer role as a layer of the board's stackup.
pub(super) fn layer(read: &Read<'_, '_>, value: Option<&Value>) -> Option<ZoneLayer> {
    let (name, data) = read.data(given(value)?)?;
    Some(match (name, data) {
        ("top", _) => ZoneLayer::Top,
        ("bottom", _) => ZoneLayer::Bottom,
        ("inner", [(_, n)]) => match n.plain() {
            Value::Int(n) => ZoneLayer::Inner(usize::try_from(*n).ok()?),
            _ => return None,
        },
        ("custom", [(_, name)]) => match name.plain() {
            Value::Str(name) => ZoneLayer::Named(name.to_string()),
            _ => return None,
        },
        _ => return None,
    })
}

/// The areas that only the places of parts or the copper of tracks decide, in the statements that need them earlier: without
/// a finding such a statement would do nothing, and nobody would know. Rooms and relations report theirs themselves.
fn waiting(read: &Read<'_, '_>, out: &mut Lowered) {
    let areas = [
        ("layout", "Zone", "area"),
        ("layout", "Keepout", "area"),
        ("layout", "Keepin", "area"),
        ("layout", "StackupRegion", "area"),
        ("layout", "Copper", "shape"),
        ("layout", "Marking", "shape"),
        ("layout", "Line", "shape"),
        ("layout", "Track", "cut"),
        ("design", "Waiver", "within"),
    ];
    for (module, name, field) in areas {
        for (at, fact) in read.facts(module, name) {
            let Some(area) = given(fact.value.field(field)) else {
                continue;
            };
            if !read.is_later(at, area) || (name == "Zone" && read.solved_area(at, area).is_some()) {
                continue;
            }
            let message = match name {
                "Zone" => COMPUTED_AREA,
                _ => {
                    "this follows from where parts or tracks lie, and is needed before they do: state the area itself"
                }
            };
            out.found(read, at, Finding::error(codes::LAYOUT_AREA, fact.loc, message));
        }
    }
}
fn zones(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("layout", "Zone") {
        let field = |name| fact.value.field(name);
        let Some(net) = field("net").and_then(|v| read.nets(at, v).into_iter().next()) else {
            // Anything that is no connection has a finding about its type.
            let is_connection = |v: &Value| {
                matches!(
                    v,
                    Value::Point(_) | Value::Object(_) | Value::Bundle(_) | Value::Query(_)
                )
            };
            if given(field("net")).is_some_and(is_connection) {
                let finding = Finding::error(language::TYPE_MISMATCH, fact.loc, "this zone names no net");
                out.found(read, at, finding);
            }
            continue;
        };
        let Some(layer) = layer(read, field("layer")) else {
            // The layers of a part are `layer.role`.
            let role = given(field("layer"))
                .and_then(|v| read.data(v))
                .map(|(name, _)| name);
            if !matches!(role, None | Some("near" | "far" | "near_inner")) {
                let message = "a zone lies on a copper layer: `top`, `bottom` or `inner(n)`";
                out.found(read, at, Finding::error(codes::LAYOUT_LAYER, fact.loc, message));
            }
            continue;
        };
        let area = field("area");
        let solved = given(area).and_then(|a| read.solved_area(at, a));
        let Some(shape) = solved.or_else(|| read.zone_shape(at, area)) else {
            // `waiting` and `shape::faults` say why, where there is a reason to say.
            if !area.is_some_and(|a| read.is_later(at, a)) && read.faults_of(at, fact).is_empty() {
                let message = "the area of this zone cannot be made: its edge crosses itself or is too large";
                out.found(read, at, Finding::error(codes::LAYOUT_AREA, fact.loc, message));
            }
            continue;
        };
        let connect = match field("connect").and_then(|v| read.data(v)) {
            Some(("solid", _)) => ZoneConnect::Solid,
            Some((_, data)) => {
                let size = |name: &str| {
                    let value = data.iter().find(|(n, _)| n.as_deref() == Some(name));
                    read.length(at, value.map(|(_, v)| v))
                };
                match (size("spoke"), size("gap")) {
                    (Some(spoke), Some(gap)) => ZoneConnect::Thermal { spoke, gap },
                    _ => ZONE_THERMAL,
                }
            }
            None => ZONE_THERMAL,
        };
        let priority = match field("priority").map(Value::plain) {
            Some(Value::Int(n)) => *n,
            _ => 0,
        };
        out.statements.zones.push(read.element(at, fact));
        out.layout.zones.push(ZoneSpec {
            net,
            instance: read.path_of(at),
            layer,
            shape,
            clearance: read.length(at, field("clearance")).unwrap_or(ZONE_CLEARANCE),
            connect,
            priority,
            keep_islands: field("islands").and_then(|v| read.variant(v)) == Some("keep"),
            keepouts: Vec::new(),
            span: fact.loc.span(read.w.program),
        });
    }
}

/// Shapes that are drawn as stated: `marking`, `line` and `copper`.
fn artwork(read: &Read<'_, '_>, out: &mut Lowered) {
    for kind in ["Marking", "Line", "Copper"] {
        for (at, fact) in read.facts("layout", kind) {
            let field = |name| fact.value.field(name);
            let on = artwork_layer(read, field("layer"));
            let Some(layer) = on.filter(|l| kind != "Copper" || matches!(l, ArtworkLayer::Copper(_))) else {
                let message = match kind {
                    "Copper" => "copper lies on a copper layer: `top`, `bottom` or `inner(n)`",
                    _ => {
                        "a shape is drawn on copper, `silk`, `mask`, `paste`, `courtyard`, `fab`, `assembly` or `glue` of the top or the bottom"
                    }
                };
                out.found(read, at, Finding::error(codes::LAYOUT_LAYER, fact.loc, message));
                continue;
            };
            // Without a value there is a finding about the geometry already.
            let shape = match kind {
                "Line" => read.drawn(at, field("shape"), field("width")),
                _ => read.shape(at, field("shape")),
            };
            let Some(shape) = shape else {
                continue;
            };
            out.statements.artwork.push(read.element(at, fact));
            out.layout.artwork.push(ArtworkSpec {
                instance: read.path_of(at),
                layer,
                net: field("net").and_then(|v| read.nets(at, v).into_iter().next()),
                contours: contours(&shape),
                span: fact.loc.span(read.w.program),
            });
        }
    }
}

fn artwork_layer(read: &Read<'_, '_>, value: Option<&Value>) -> Option<ArtworkLayer> {
    if let Some(copper) = layer(read, value) {
        return Some(ArtworkLayer::Copper(copper));
    }
    let (name, [(_, side)]) = read.data(given(value)?)? else {
        return None;
    };
    let kind = match name {
        "silk" => ArtworkKind::Silk,
        "mask" => ArtworkKind::Mask,
        "paste" => ArtworkKind::Paste,
        "courtyard" => ArtworkKind::Courtyard,
        "fab" => ArtworkKind::Fab,
        "assembly" => ArtworkKind::Assembly,
        "glue" => ArtworkKind::Glue,
        _ => return None,
    };
    let bottom = match read.variant(side)? {
        "top" => false,
        "bottom" => true,
        _ => return None,
    };
    Some(ArtworkLayer::Side { kind, bottom })
}

/// A list of layer roles.
fn layers(read: &Read<'_, '_>, value: Option<&Value>) -> Vec<ZoneLayer> {
    let of = value.and_then(Value::elements).unwrap_or_default();
    of.iter().filter_map(|(_, l)| layer(read, Some(l))).collect()
}

/// What an impedance profile says about a trace alone, or for tracks that run as a pair about each of them.
pub(super) fn impedance(read: &Read<'_, '_>, at: usize, value: &Value, pair: bool) -> Option<ImpedanceSpec> {
    let Value::Struct(profile) = value.plain() else {
        return None;
    };
    // The middle of what it admits.
    let ohms = |name| {
        let set = read.quantity(at, given(profile.field(name))?)?.hull();
        Some((set.lower()?.to_f64() + set.upper()?.to_f64()) / 2.0)
    };
    let (single, diff) = (ohms("single"), ohms("diff"));
    let (ohms, coupled) = match (single, diff) {
        (Some(single), None) => (single, false),
        (Some(single), Some(_)) if !pair => (single, false),
        (_, diff) => (diff?, true),
    };
    let gap = || read.length(at, profile.field("gap"));
    let reference = read.nets(at, profile.field("reference")?);
    Some(ImpedanceSpec {
        milliohms: zap_base::num::round::round_f64_to_i64(ohms * 1e3)?,
        gap: if coupled { Some(gap()?) } else { None },
        layers: layers(read, profile.field("layers")),
        reference: reference.into_iter().next()?,
    })
}
fn routes(read: &Read<'_, '_>, out: &mut Lowered) {
    // The most specific call for a net counts: one that names it, then a query, then `all`.
    let (mut named, mut queried, mut all) = (Vec::new(), Vec::new(), Vec::new());
    for (at, fact) in read.facts("layout", "Route") {
        let Some(nets) = fact.value.field("nets") else {
            continue;
        };
        let from = read.element(at, fact);
        let field = |name| given(fact.value.field(name));
        let vias = field("vias").and_then(Value::elements).unwrap_or_default();
        let vias = vias
            .iter()
            .filter_map(|(_, kind)| ViaKind::named(read.variant(kind)?));
        let vias: Vec<ViaKind> = vias.collect();
        let spec = |net| {
            let route = AutoRouteSpec {
                width: read.length(at, field("width")),
                clearance: read.length(at, field("clearance")),
                layers: field("on").map(|on| layers(read, Some(on))),
                vias: vias.clone(),
                profile: field("profile").and_then(|p| impedance(read, at, p, false)),
                ..AutoRouteSpec::of(net, fact.loc.span(read.w.program))
            };
            (route, from)
        };
        match nets.plain() {
            Value::Query(q) if matches!(**q, Query::Domain(Domain::All | Domain::Nets)) => {
                all.push(spec(None))
            }
            Value::Query(q) if !matches!(**q, Query::Items(_)) => {
                queried.extend(read.nets(at, nets).into_iter().map(|n| spec(Some(n))));
            }
            _ => named.extend(read.nets(at, nets).into_iter().map(|n| spec(Some(n)))),
        }
    }
    queried.retain(|(q, _)| !named.iter().any(|(n, _)| n.net == q.net));
    let routes = [all, queried, named].concat();
    (out.layout.autoroutes, out.statements.routes) = routes.into_iter().unzip();
}

/// Copper that a fact puts where another one forbids it.
fn keepouts(read: &Read<'_, '_>, out: &mut Lowered) {
    let mut stated = read.facts("layout", "Keepout").peekable();
    if stated.peek().is_none() {
        return;
    }
    let placements = frames(out);
    let on_board = |at: usize, shape: Shape| -> Option<Shape> {
        let path = read.path_of(at);
        let Some(frame) = placements.frame(&path) else {
            return (at == read.board(at)).then_some(shape);
        };
        let place = |ring: &zap_geom::poly::Contour| -> Option<Vec<Point2>> {
            ring.points().iter().map(|p| frame.apply_point(*p)).collect()
        };
        let rings = shape
            .polygons()
            .iter()
            .flat_map(|p| std::iter::once(p.outer()).chain(p.holes()));
        Shape::from_contours(&rings.map(place).collect::<Option<Vec<_>>>()?).ok()
    };
    let mut areas = Vec::new();
    for (at, fact) in stated {
        let of = fact.value.field("of").and_then(|v| read.variant(v));
        let on = layers(read, fact.value.field("on"));
        if let Some(shape) = read.zone_shape(at, fact.value.field("area")) {
            let spec = KeepoutSpec {
                instance: read.path_of(at),
                shape,
                layers: on.clone(),
                copper: matches!(of, Some("copper" | "all")),
                vias: matches!(of, Some("vias" | "all")),
                parts: matches!(of, Some("parts" | "all")),
                span: fact.loc.span(read.w.program),
            };
            if spec.copper {
                for zone in &mut out.layout.zones {
                    zone.keepouts.push(spec.clone());
                }
            }
            out.layout.keepouts.push(spec);
            out.statements.keepouts.push(read.element(at, fact));
        }
        let Some(shape) = read
            .shape(at, fact.value.field("area"))
            .and_then(|s| on_board(at, s))
        else {
            continue;
        };
        if matches!(of, Some("copper" | "all")) {
            areas.push((read.board(at), on, shape, fact));
        }
    }
    for (at, fact) in read.facts("layout", "Copper") {
        let (Some(on), Some(shape)) = (
            layer(read, fact.value.field("layer")),
            read.shape(at, fact.value.field("shape"))
                .and_then(|s| on_board(at, s)),
        ) else {
            continue;
        };
        let hit = areas.iter().find(|(board, layers, area, _)| {
            *board == read.board(at) && layers.contains(&on) && overlap(area, &shape)
        });
        if let Some((.., keepout)) = hit {
            let finding = Finding::error(
                codes::LAYOUT_KEEPOUT,
                fact.loc,
                "this copper lies where none is allowed",
            );
            out.found(read, at, finding.with_label(keepout.loc, "forbidden here"));
        }
    }
}
