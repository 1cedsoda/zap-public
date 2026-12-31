//! `tune(..)`: tracks that get meanders until they are as long as asked (spec section 12.4).

use zap_base::num::Nm;
use zap_model::{Path, TuneShape, TuneSide, TuneSpec};

use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::value::Value;
use super::read::Read;
use super::shape::given;
use super::{Lowered, codes, relation, track};

/// What `std::layout` says for a style without arguments.
const AMPLITUDE: Nm = Nm(1_000_000);
const SPACING: Nm = Nm(200_000);
const TOLERANCE: Nm = Nm(100_000);

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("layout", "Tune") {
        match tune(read, at, fact) {
            Ok(spec) => out.layout.tunes.push(spec),
            Err(message) => out.found(read, at, Finding::error(codes::LAYOUT_TUNE, fact.loc, message)),
        }
    }
}

fn tune(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Result<TuneSpec, &'static str> {
    let field = |name| fact.value.field(name);
    let subjects = field("tracks").and_then(Value::elements).unwrap_or_default();
    let tracks: Option<Vec<Path>> = subjects
        .iter()
        .map(|(_, t)| relation::track_of(read, at, t))
        .collect();
    let tracks = tracks
        .filter(|t| !t.is_empty())
        .ok_or("`tune` takes tracks that have a name")?;
    if tracks.iter().enumerate().any(|(i, t)| tracks[..i].contains(t)) {
        return Err("`tune` names a track twice");
    }
    let stated = read.length(at, field("tol")).unwrap_or(TOLERANCE);
    let (to, tolerance) = match given(field("to")).and_then(|v| read.quantity(at, v)) {
        None => (None, stated),
        Some(asked) => {
            let nm = |b| Nm::round_metres(&b).map(|(nm, _)| nm);
            let hull = asked.hull();
            let bounds = hull.lower().and_then(nm).zip(hull.upper().and_then(nm));
            let (low, high) = bounds.ok_or("`to` is a length, or a range with two ends")?;
            let half = Nm((high.0 - low.0) / 2);
            // A plain length has the tolerance of `tol`.
            let tolerance = if half == Nm::ZERO { stated } else { half };
            (Some(Nm(low.0 + half.0)), tolerance)
        }
    };
    if to.is_some_and(|to| to <= Nm::ZERO) || tolerance < Nm::ZERO {
        return Err("a length to tune to is above zero, and a tolerance is not below it");
    }
    let (shape, data) = match field("style").and_then(|v| read.data(v)) {
        Some(("trombone", data)) => (TuneShape::Trombone, Some(data)),
        Some(("sawtooth", data)) => (TuneShape::Sawtooth, Some(data)),
        Some((_, data)) => (TuneShape::Accordion, Some(data)),
        None => (TuneShape::Accordion, None),
    };
    let size = |name: &str| {
        let (_, value) = data?.iter().find(|(n, _)| n.as_deref() == Some(name))?;
        read.length(at, Some(value))
    };
    let (amplitude, spacing) = (
        size("amplitude").unwrap_or(AMPLITUDE),
        size("spacing").unwrap_or(SPACING),
    );
    if amplitude <= Nm::ZERO || spacing <= Nm::ZERO {
        return Err("the amplitude and the spacing of a meander are above zero");
    }
    let side = match field("side").and_then(|v| read.variant(v)) {
        Some("left") => TuneSide::Left,
        Some("right") => TuneSide::Right,
        _ => TuneSide::Both,
    };
    let between = match given(field("between")).map(Value::plain) {
        Some(Value::Tuple(ends)) => {
            let item = |v: &Value| {
                let (of, id) = track::item_ref(read, at, v)?;
                (Some(&of) == tracks.first()).then_some(id)
            };
            let ends: Option<Vec<String>> = ends.iter().map(item).collect();
            match ends.as_deref() {
                Some([a, b]) => Some((a.clone(), b.clone())),
                _ => return Err("`between` names two items of the first track"),
            }
        }
        _ => None,
    };
    Ok(TuneSpec {
        tracks,
        to,
        tolerance,
        skew: read.length(at, field("skew")),
        shape,
        amplitude,
        spacing,
        side,
        between,
        span: fact.loc.span(read.w.program),
    })
}
