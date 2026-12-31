//! `teardrops(..)`, `via_fence(..)` and `stitching(..)`: copper by rule, made anew on every build (spec section 12.4).

use zap_base::num::{Nm, Point2};
use zap_model::{FenceSpec, Generated, GeneratedSpec, GeneratedVia, Path, StitchingSpec, TeardropSpec};

use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::geometry;
use super::super::query::value::{Domain, Query, Value};
use super::read::Read;
use super::shape::given;
use super::{Lowered, codes, relation};

type Made = Result<Generated, &'static str>;
type Make = fn(&Read<'_, '_>, usize, &Fact) -> Made;

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let makers: [(&str, Make); 3] = [
        ("Teardrops", teardrops),
        ("ViaFence", fence),
        ("Stitching", stitching),
    ];
    for (name, make) in makers {
        for (at, fact) in read.facts("layout", name) {
            match make(read, at, fact) {
                Ok(makes) => {
                    out.statements.generated.push(read.element(at, fact));
                    out.layout.generated.push(GeneratedSpec {
                        instance: read.path_of(at),
                        makes,
                        span: fact.loc.span(read.w.program),
                    });
                }
                Err(message) => {
                    out.found(
                        read,
                        at,
                        Finding::error(codes::LAYOUT_GENERATED, fact.loc, message),
                    );
                }
            }
        }
    }
}

fn teardrops(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Made {
    let field = |name| fact.value.field(name);
    let nets = field("nets").filter(
        |v| !matches!(v.plain(), Value::Query(q) if matches!(**q, Query::Domain(Domain::All | Domain::Nets))),
    );
    let size = |name| read.length(at, field(name)).filter(|l| *l > Nm::ZERO);
    let (length, width) = size("length")
        .zip(size("width"))
        .ok_or("the length and the width of a teardrop are above zero")?;
    Ok(Generated::Teardrops(TeardropSpec {
        nets: nets.map(|v| read.nets(at, v)),
        curved: field("style").and_then(|v| read.variant(v)) != Some("straight"),
        length,
        width,
    }))
}

fn net(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Result<Path, &'static str> {
    let nets = fact.value.field("net").map(|v| read.nets(at, v));
    let first = nets.and_then(|n| n.into_iter().next());
    first.ok_or("these vias need a net")
}

fn via(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Result<GeneratedVia, &'static str> {
    let size = |name| read.length(at, fact.value.field(name));
    let clearance = size("clearance").unwrap_or(Nm::ZERO);
    if clearance < Nm::ZERO {
        return Err("a clearance is not below zero");
    }
    let size = match (size("diameter"), size("drill")) {
        (None, None) => None,
        (Some(diameter), Some(drill)) if Nm::ZERO < drill && drill < diameter => Some((diameter, drill)),
        (Some(_), Some(_)) => return Err("the drill of a via is above zero and below its diameter"),
        _ => return Err("a via states its diameter and its drill, both or neither"),
    };
    Ok(GeneratedVia { size, clearance })
}

fn fence(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Made {
    let field = |name| fact.value.field(name);
    let subjects = field("tracks").and_then(Value::elements).unwrap_or_default();
    let tracks: Option<Vec<Path>> = subjects
        .iter()
        .map(|(_, t)| relation::track_of(read, at, t))
        .collect();
    let tracks = tracks
        .filter(|t| !t.is_empty())
        .ok_or("`via_fence` takes tracks that have a name")?;
    let size = |name| read.length(at, field(name)).filter(|l| *l > Nm::ZERO);
    let (pitch, offset) = size("pitch")
        .zip(size("offset"))
        .ok_or("the pitch and the offset of a fence are above zero")?;
    Ok(Generated::Fence(FenceSpec {
        net: net(read, at, fact)?,
        tracks,
        pitch,
        offset,
        via: via(read, at, fact)?,
    }))
}

fn stitching(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Made {
    // A pattern without a value has its finding already.
    let pattern = given(fact.value.field("at")).and_then(|v| read.force(at, v).ok());
    let points = pattern.as_ref().and_then(Value::elements).unwrap_or_default();
    let points: Vec<Point2> = points.iter().filter_map(|(_, p)| geometry::point_of(p)).collect();
    Ok(Generated::Stitching(StitchingSpec {
        net: net(read, at, fact)?,
        at: points,
        via: via(read, at, fact)?,
    }))
}
