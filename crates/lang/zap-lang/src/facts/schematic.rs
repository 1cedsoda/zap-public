//! How modules are drawn: poses, wires and labels of the schematic (spec section 14.1).

use std::collections::{BTreeMap, BTreeSet};

use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_model::{LabelStyle, Path, PlaceAxis, Placed, SchLabel, SchNear, SchRule, SchWire};

use super::super::query::facts::Fact;
use super::super::query::fragment::{Finding, PointRole};
use super::super::query::select::Element;
use super::super::query::value::{PointRef, Value};
use super::read::Read;
use super::relation::{hard, option};
use super::shape::given;
use super::{Lowered, codes, layout, model};
use zap_base::diag::Severity;

/// Half of the pin pitch: beyond it the lines of two neighbouring pins touch.
const WIDEST_LINE: Nm = Nm(1_270_000);
pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    poses(read, out);
    wires(read, out);
    labels(read, out);
    expansions(read, out);
    styles(read, out);
}

fn invalid(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, message: &str) {
    out.found(read, at, Finding::error(codes::SCH_INVALID, fact.loc, message));
}

#[derive(Default)]
struct Pose<'f> {
    at: Option<(Point2, usize, &'f Fact)>,
    rot: Option<(Angle, usize, &'f Fact)>,
    mirror: Option<(bool, usize, &'f Fact)>,
}

fn poses(read: &Read<'_, '_>, out: &mut Lowered) {
    let mut facts: Vec<(usize, &Fact)> = read.facts("schematic", "SymbolPlacement").collect();
    facts.sort_by_cached_key(|(at, f)| (read.depth(*at), read.path_of(*at), f.identity.to_string()));
    let mut stated: BTreeMap<usize, Pose<'_>> = BTreeMap::new();
    for (at, fact) in facts {
        let field = |name| given(fact.value.field(name));
        let Some(subject) = field("subject").and_then(|s| read.instance(at, s)) else {
            continue;
        };
        let rot = read.angle(at, field("rot"));
        if rot.is_some_and(|r| r.quarter_turns().is_none()) {
            invalid(read, out, at, fact, "a symbol turns by multiples of 90deg");
            continue;
        }
        let of = stated.entry(subject).or_default();
        let mut clash = None;
        let mut keep = |clashes: bool, other: Option<&'_ Fact>, what: &'static str| {
            if let (true, Some(other)) = (clashes, other) {
                clash.get_or_insert((other.clone(), what));
            }
        };
        if let Some(p) = read.point(at, field("at")) {
            keep(
                of.at.is_some_and(|(q, ..)| q != p),
                of.at.map(|(.., f)| f),
                "position",
            );
            of.at.get_or_insert((p, at, fact));
        }
        if let Some(r) = rot {
            keep(
                of.rot.is_some_and(|(q, ..)| q != r),
                of.rot.map(|(.., f)| f),
                "rotation",
            );
            of.rot.get_or_insert((r, at, fact));
        }
        if let Some(Value::Bool(m)) = field("mirror") {
            keep(
                of.mirror.is_some_and(|(q, ..)| q != *m),
                of.mirror.map(|(.., f)| f),
                "mirror image",
            );
            of.mirror.get_or_insert((*m, at, fact));
        }
        if let Some((other, what)) = clash {
            let what = format!("the {what} of the symbol `{}`", read.path_of(subject));
            layout::conflict(read, out, (at, fact), &other, &what);
        }
    }
    let related: Vec<(usize, &Fact)> = read
        .facts("relations", "Relation")
        .filter(|(_, f)| &*f.facet == "schematic")
        .collect();
    let known: BTreeSet<Path> = match related.is_empty() {
        true => BTreeSet::new(),
        false => (0..read.design.instances.len())
            .map(|i| read.path_of(i))
            .collect(),
    };
    for (at, fact) in related {
        let is_near = fact.value.field("kind").and_then(|k| read.variant(k)) == Some("near");
        if !is_near || hard(read, at, &fact.value).is_some() {
            relation(read, out, at, fact, &known);
        }
        if !is_near {
            continue;
        }
        let subjects = fact
            .value
            .field("subjects")
            .and_then(Value::elements)
            .unwrap_or_default();
        let [(_, a), (_, b)] = subjects.as_slice() else {
            continue;
        };
        // A pin does not move: beside a symbol, it is the symbol that goes to the pin.
        let (a, b) = if read.instance(at, a).is_some() {
            (a, b)
        } else {
            (b, a)
        };
        let Some(subject) = read.instance(at, a) else {
            let is_broken = [a, b].iter().any(|s| matches!(s.plain(), Value::Error));
            if !is_broken {
                invalid(
                    read,
                    out,
                    at,
                    fact,
                    "`near` brings a symbol to another one or to a pin",
                );
            }
            continue;
        };
        let anchor = match read.instance(at, b) {
            Some(i) => Some(read.path_of(i)),
            None => read.points(at, b).first().map(|(i, p)| read.point_path(*i, *p)),
        };
        let pose = stated.get(&subject);
        if let Some(anchor) = anchor
            && pose.is_none_or(|p| p.at.is_none())
        {
            let near = SchNear {
                anchor,
                rotation: pose.and_then(|p| p.rot).map(|(r, ..)| r),
                mirror: pose.and_then(|p| p.mirror).is_some_and(|(m, ..)| m),
                span: fact.loc.span(read.w.program),
            };
            out.schematic.near.entry(read.path_of(subject)).or_insert(near);
        }
    }
    for (subject, pose) in stated {
        let Some((position, _, fact)) = pose.at else {
            continue;
        };
        let mirror = pose.mirror.is_some_and(|(m, ..)| m);
        let placed = Placed {
            rotation: pose.rot.map_or(Angle::ZERO, |(r, ..)| r),
            mirror: mirror.then_some(PlaceAxis::Y),
            ..Placed::at(position, fact.loc.span(read.w.program))
        };
        if pose.rot.is_some() {
            out.schematic.turned.insert(read.path_of(subject));
        }
        out.schematic.placements.insert(read.path_of(subject), placed);
    }
    // Two symbols with a stated position do not move, so they have to meet what relates them already.
    let mut unmet = Vec::new();
    for (at, fact) in read
        .facts("relations", "Relation")
        .filter(|(_, f)| &*f.facet == "schematic")
    {
        let place = |p: &Path| out.schematic.placements.get(p).map(|p| p.position);
        if rule(read, at, fact).is_ok_and(|r| !r.admits(place, Nm::ZERO)) {
            unmet.push((at, fact));
        }
    }
    for (at, fact) in unmet {
        let message = "the stated positions of these symbols do not meet this relation";
        invalid(read, out, at, fact, message);
    }
}

/// Why a relation says nothing about symbols; `None` where something else has a finding about it.
type NoRule = Option<String>;

/// The symbols that a relation is about, those of a collection one by one.
fn symbols(read: &Read<'_, '_>, at: usize, kind: &str, subjects: &[Value]) -> Result<Vec<Path>, NoRule> {
    let mut out = Vec::new();
    for subject in subjects {
        let found = read.instances(at, subject);
        if found.is_empty() {
            let is_broken = matches!(subject.plain(), Value::Error);
            let message = format!("`{kind}` relates symbols in a schematic: parts and modules");
            return Err((!is_broken).then_some(message));
        }
        out.extend(found.into_iter().map(|i| read.path_of(i)));
    }
    Ok(out)
}

/// The symbol of a subject, also where that is one of its pins.
fn symbol_of(read: &Read<'_, '_>, at: usize, subject: &Value) -> Result<Path, NoRule> {
    if let Some(i) = read.instance(at, subject) {
        return Ok(read.path_of(i));
    }
    let own = read
        .points(at, subject)
        .first()
        .map(|(i, _)| *i)
        .filter(|i| *i != at);
    let message = "this is no symbol of the canvas and no pin of one";
    own.map(|i| read.path_of(i))
        .ok_or_else(|| (!matches!(subject.plain(), Value::Error)).then(|| message.to_owned()))
}

/// What a relation in a schematic file asks of the symbols.
fn rule(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Result<SchRule, NoRule> {
    let of = &fact.value;
    let kind = of.field("kind").and_then(|k| read.variant(k)).ok_or(None)?;
    let subjects = of.field("subjects").and_then(Value::elements).ok_or(None)?;
    let subjects: Vec<Value> = subjects.into_iter().map(|(_, v)| v).collect();
    let axis = option(of, "axis");
    let axis = layout::axis(read, axis.as_ref());
    let parts = || symbols(read, at, kind, &subjects);
    let pair = || -> Result<[Path; 2], NoRule> {
        match subjects.as_slice() {
            [a, b, ..] => Ok([symbol_of(read, at, a)?, symbol_of(read, at, b)?]),
            _ => Err(None),
        }
    };
    let bounds = || -> Result<(Option<Nm>, Option<Nm>), NoRule> {
        let stated = hard(read, at, of).ok_or_else(|| {
            Some(format!(
                "`{kind}` needs a bound in a schematic: nothing weighs a wish about symbols"
            ))
        })?;
        let nm = |b| Nm::round_metres(&b).map(|(nm, _)| nm);
        let hull = stated.hull();
        Ok((hull.lower().and_then(nm), hull.upper().and_then(nm)))
    };
    match kind {
        "align" => {
            let [shape, pitch] = ["shape", "pitch"].map(|name| option(of, name));
            let pitch = read.length(at, pitch.as_ref());
            let (along, listed) = match shape.as_ref().and_then(|s| read.variant(s)) {
                Some("row") => (PlaceAxis::X, true),
                Some("column") => (PlaceAxis::Y, true),
                Some("grid") => {
                    return Ok(SchRule::Grid {
                        parts: parts()?,
                        pitch,
                    });
                }
                Some(shape) => {
                    let message = format!(
                        "symbols lie on a raster, which has no {shape}: use a row, a column or a grid"
                    );
                    return Err(Some(message));
                }
                // Places a pitch apart follow the list, as those of a row or a column do.
                None => {
                    let axis = axis.ok_or_else(|| Some("`align` needs an `axis` or a `shape`".to_owned()))?;
                    (axis, pitch.is_some())
                }
            };
            Ok(SchRule::Align {
                parts: parts()?,
                along,
                listed,
                pitch,
            })
        }
        "order" => Ok(SchRule::Order {
            parts: parts()?,
            along: axis.ok_or(None)?,
        }),
        "distribute" => Ok(SchRule::Distribute {
            parts: parts()?,
            along: axis.ok_or(None)?,
        }),
        "dist_x" | "dist_y" => {
            let ([a, b], (min, max)) = (pair()?, bounds()?);
            let axis = if kind == "dist_x" {
                PlaceAxis::X
            } else {
                PlaceAxis::Y
            };
            Ok(SchRule::Offset { a, b, axis, min, max })
        }
        "dist" => {
            let ([a, b], (min, max)) = (pair()?, bounds()?);
            Ok(SchRule::Dist { a, b, min, max })
        }
        "near" | "apart" | "clearance" => {
            let ([a, b], (min, max)) = (pair()?, bounds()?);
            Ok(SchRule::Gap { a, b, min, max })
        }
        "symmetric" => {
            let [a, b] = pair()?;
            let line = subjects.get(2).and_then(|about| read.chain(at, about));
            let (along, at) = match line.as_deref() {
                Some([p, q]) if p.x == q.x && p.y != q.y => (PlaceAxis::Y, p.x),
                Some([p, q]) if p.y == q.y && p.x != q.x => (PlaceAxis::X, p.y),
                _ => {
                    let message = "the line of a mirror image is horizontal or vertical in a schematic";
                    return Err(Some(message.to_owned()));
                }
            };
            Ok(SchRule::Mirror { a, b, along, at })
        }
        _ => Err(Some(format!(
            "`{kind}` says nothing about symbols: a schematic takes `near`, `apart`, `clearance`, `dist`, `dist_x`, \
             `dist_y`, `align`, `order`, `distribute` and `symmetric`"
        ))),
    }
}

/// `known` are the paths of all instances.
fn relation(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, known: &BTreeSet<Path>) {
    let rule = match rule(read, at, fact) {
        Ok(rule) => rule,
        Err(why) => {
            if let Some(message) = why {
                invalid(read, out, at, fact, &message);
            }
            return;
        }
    };
    // Each canvas is arranged on its own.
    let canvas = |p: &Path| p.owner(|p| known.contains(p));
    let canvases: BTreeSet<Path> = rule.parts().into_iter().map(canvas).collect();
    if canvases.len() > 1 {
        let message = "a relation holds between symbols of one canvas, and these are on different ones";
        invalid(read, out, at, fact, message);
        return;
    }
    let span = fact.loc.span(read.w.program);
    out.schematic.relations.push((rule, span));
}

/// The point itself, or the interface value that several points are the members of.
fn common(paths: &[Path]) -> Path {
    let Some((first, rest)) = paths.split_first() else {
        return Path::root();
    };
    let shared = rest.iter().fold(first.segments().len(), |n, path| {
        let same = first
            .segments()
            .iter()
            .zip(path.segments())
            .take_while(|(a, b)| a == b);
        n.min(same.count())
    });
    Path::from_segments(first.segments()[..shared].to_vec())
}

fn wires(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("schematic", "Wire") {
        let field = |name| fact.value.field(name);
        let end = |name| field(name).map(|v| read.points(at, v)).unwrap_or_default();
        let (from, to) = (end("from"), end("to"));
        let net = |(i, p): &(usize, u32)| read.design.net(*i, PointRef::Own(*p));
        // An interface connection is one line, whatever it carries; each member is checked.
        if from.is_empty() || from.len() != to.len() || from.iter().zip(&to).any(|(a, b)| net(a) != net(b)) {
            let message = "a wire draws a connection, and these two points are not connected";
            let finding = Finding::error(codes::SCH_WIRE_NET, fact.loc, message);
            out.found(read, at, finding.with_hint("connect them in the circuit"));
            continue;
        }
        let via = field("via").and_then(Value::elements).unwrap_or_default();
        let Some(via) = via
            .iter()
            .map(|(_, p)| read.point(at, Some(p)))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        if via.windows(2).any(|w| w[0].x != w[1].x && w[0].y != w[1].y) {
            invalid(
                read,
                out,
                at,
                fact,
                "the legs of a wire are horizontal or vertical",
            );
            continue;
        }
        let whole = |ends: &[(usize, u32)]| {
            let paths: Vec<Path> = ends.iter().map(|(i, p)| read.point_path(*i, *p)).collect();
            common(&paths)
        };
        out.schematic.wires.push(SchWire {
            from: whole(&from),
            to: whole(&to),
            via,
            span: fact.loc.span(read.w.program),
        });
    }
}

fn labels(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("schematic", "Label") {
        let style = match fact.value.field("style").and_then(|v| read.variant(v)) {
            Some("input") => LabelStyle::Input,
            Some("output") => LabelStyle::Output,
            Some("bidir") => LabelStyle::Bidirectional,
            Some("power") => LabelStyle::Power,
            Some("ground") => LabelStyle::Ground,
            _ => LabelStyle::Name,
        };
        let points = fact
            .value
            .field("at")
            .map(|v| read.points(at, v))
            .unwrap_or_default();
        for (i, p) in points {
            out.schematic.labels.push(SchLabel {
                target: read.point_path(i, p),
                style,
                span: fact.loc.span(read.w.program),
            });
        }
    }
}

fn expansions(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("schematic", "Expand") {
        let Some(subject) = fact.value.field("subject").and_then(|s| read.instance(at, s)) else {
            continue;
        };
        if read.is_component(subject) {
            invalid(read, out, at, fact, "a component has no schematic inside to draw");
            continue;
        }
        out.schematic.expanded.push(read.path_of(subject));
        let (Some(canvas), Some(inner)) = (read.design.instances.get(at), read.design.instances.get(subject))
        else {
            continue;
        };
        let named =
            |of: &super::super::query::design::Instance, i: usize, own: bool| -> BTreeMap<String, usize> {
                let points = of.fragment.points.iter().enumerate();
                let points = points.filter(|(_, p)| {
                    if own {
                        p.role == PointRole::Net
                    } else {
                        p.role.is_named()
                    }
                });
                points
                    .filter_map(|(p, point)| {
                        let net = read.design.net(i, PointRef::Own(u32::try_from(p).ok()?))?;
                        Some((point.path.to_string(), net))
                    })
                    .collect()
            };
        let outside = named(canvas, at, false);
        let same = named(inner, subject, true)
            .into_iter()
            .find(|(n, net)| outside.get(n).is_some_and(|o| o != net));
        if let Some((name, _)) = same {
            let message = format!(
                "`{}` has a net `{name}` of its own, which would read like the net `{name}` of this canvas",
                read.path_of(subject)
            );
            let finding = Finding::error(codes::SCH_LABEL_AMBIGUOUS, fact.loc, message);
            out.found(read, at, finding.with_severity(Severity::Warning));
        }
    }
}

/// The colors and line widths that `style` states for nets and symbols. A net has one color in every view, so a layout file may state it as well;
/// where both do, the schematic wins.
fn styles(read: &Read<'_, '_>, out: &mut Lowered) {
    for (facet, name) in [("layout", "LayoutStyle"), ("schematic", "SchematicStyle")] {
        for (at, fact) in read.facts(facet, name) {
            let color = match given(fact.value.field("color")) {
                Some(Value::Str(color)) => Some(color.to_string()),
                _ => None,
            };
            if let Some(color) = color.as_deref().filter(|c| Rgba::from_css(c).is_none()) {
                let message = format!("`{color}` is no color: write `#rrggbb` or a name such as `red`");
                invalid(read, out, at, fact, &message);
                continue;
            }
            let width = read.length(at, fact.value.field("width"));
            if width.is_some_and(|w| w <= Nm::ZERO || w > WIDEST_LINE) {
                let message =
                    "a line of a schematic is wider than 0 and at most 1.27mm wide, half of the pin pitch";
                invalid(read, out, at, fact, message);
                continue;
            }
            let subjects = fact
                .value
                .field("subjects")
                .map(|s| read.elements(at, s))
                .unwrap_or_default();
            for element in subjects {
                let net = match element {
                    Element::Net(net) => Some(net),
                    Element::Port(i, p) => read.design.net(i, PointRef::Own(p)),
                    Element::Instance(i) => {
                        let style = out.schematic.symbol_styles.entry(read.path_of(i)).or_default();
                        style.color = color.clone().or(style.color.take());
                        style.width = width.or(style.width);
                        None
                    }
                    Element::Fact(..) => None,
                };
                if let Some(net) = net.and_then(|n| read.design.nets.get(n)) {
                    let name = model::path(&net.name);
                    if let Some(color) = &color {
                        out.schematic.colors.insert(name.clone(), color.clone());
                    }
                    if let Some(width) = width {
                        out.schematic.widths.insert(name, width);
                    }
                }
            }
        }
    }
}
