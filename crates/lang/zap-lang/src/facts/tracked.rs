//! Relations about tracks and their items (spec section 12.3): rules for the finished board
//! ([`zap_geom::board::relation::tracks`]). `straight` also tells the router to lay a stretch without corners.

use std::sync::Arc;

use zap_base::num::{Angle, Nm};
use zap_geom::board::relation::tracks::stretch;
use zap_model::{
    Directed, NodePos, Path, PlaceAnchor, SpanMode, Stretch, TrackRelation, TrackRule, ZoneShape,
};

use super::super::query::value::Value;
use super::placed::{Found, Miss, Stated};
use super::shape::given;
use super::{Lowered, relation, track};

const RIGHT: Angle = Angle(90_000_000);

impl Stated<'_, '_, '_, '_> {
    pub(super) fn is_about_tracks(&self) -> bool {
        self.subjects.iter().any(|s| self.is_track(s))
    }

    pub(super) fn track_rule(
        &self,
        out: &mut Lowered,
        rule: TrackRule,
        between: Option<Stretch>,
        within: Option<ZoneShape>,
    ) {
        out.layout.track_relations.push(TrackRelation {
            rule,
            between,
            within,
            span: self.fact.loc.span(self.read.w.program),
            scope: self.read.path_of(self.at),
        });
    }

    /// An item of a track as a point.
    pub(super) fn item(&self, value: &Value) -> Option<PlaceAnchor> {
        // What the design knows goes first, as in `is_track`.
        if self.read.instance(self.at, value).is_some() || !self.read.points(self.at, value).is_empty() {
            return None;
        }
        let (track, name) = track::item_ref(self.read, self.at, value)?;
        let of = self.read.path_of(self.at);
        Some(PlaceAnchor::Item { of, track, name })
    }

    /// A track as a whole.
    pub(super) fn track(&self, value: &Value) -> Option<Path> {
        if let Value::Some(of) = value.plain() {
            return self.track(of);
        }
        if !self.is_track(value) || self.item(value).is_some() || matches!(value.plain(), Value::Kernel(_)) {
            return None;
        }
        relation::track_of(self.read, self.at, value)
    }

    fn whole(&self, out: &Lowered, value: &Value) -> Found<Path> {
        let path = self.track(value).ok_or_else(|| {
            Miss::Subject(format!(
                "`{}` is about a whole track, and this is an item or a part of one",
                self.kind
            ))
        })?;
        // A track that is not there has a finding of its own.
        let there = out.layout.tracks.iter().any(|t| t.path == path);
        there.then_some(path).ok_or(Miss::Broken)
    }

    fn directed(&self, out: &Lowered, value: &Value) -> Found<Directed> {
        if self.is_track(value) {
            return self.whole(out, value).map(Directed::Track);
        }
        self.chain(value).map(Directed::Curve)
    }

    /// The stretch that `between` limits a relation to.
    fn between(&self, out: &Lowered, tracks: &[&Path]) -> Found<Option<Stretch>> {
        let Some(Value::Tuple(ends)) = given(self.fact.value.field("between")).map(Value::plain) else {
            return Ok(None);
        };
        let found = match &**ends {
            [a, b] => track::stretch(self.read, out, self.at, (a, b), Some(tracks)),
            _ => None,
        };
        found.map(Some).ok_or_else(|| {
            Miss::Subject(
                "`between` names two items or ends of a track that the relation is about".to_owned(),
            )
        })
    }

    pub(super) fn of_tracks(&self, out: &mut Lowered) -> Found {
        let angle = || self.read.angle(self.at, hard_eq(self));
        let rule = match (self.kind, self.subjects) {
            ("parallel" | "perpendicular" | "angle" | "collinear" | "tangent", [a, b]) => {
                // The track comes first; seen from the other side an angle turns the other way.
                let (track, to, sign) = if self.is_track(a) { (a, b, 1) } else { (b, a, -1) };
                let (track, to) = (self.whole(out, track)?, self.directed(out, to)?);
                match self.kind {
                    "collinear" => TrackRule::Collinear { track, to },
                    "tangent" => TrackRule::Tangent { track, to },
                    kind => {
                        let angle = match kind {
                            "parallel" => Angle::ZERO,
                            "perpendicular" => RIGHT,
                            _ => Angle(angle().ok_or(Miss::Broken)?.0 * sign),
                        };
                        TrackRule::Turned { track, to, angle }
                    }
                }
            }
            ("horizontal" | "vertical" | "dir", [a]) => {
                let angle = match self.kind {
                    "horizontal" => Angle::ZERO,
                    "vertical" => RIGHT,
                    _ => angle().ok_or(Miss::Broken)?,
                };
                TrackRule::Heading {
                    track: self.whole(out, a)?,
                    angle,
                }
            }
            ("on" | "midpoint", [point, curve]) if self.is_track(curve) => TrackRule::OnTrack {
                point: self.anchor(point)?,
                track: self.whole(out, curve)?,
                middle: self.kind == "midpoint",
            },
            ("equal" | "ratio", [a, b]) => {
                let of = match self.bound.as_ref().filter(|_| self.kind == "ratio") {
                    None => (1_000_000, 1_000_000),
                    Some(bound) => {
                        let hull = bound.hull();
                        let (low, high) = hull.lower().zip(hull.upper()).ok_or(Miss::Broken)?;
                        let millionths = |v: f64| zap_base::num::round::round_f64_to_i64(v * 1e6);
                        let of = millionths(low.to_f64()).zip(millionths(high.to_f64()));
                        of.ok_or(Miss::Broken)?
                    }
                };
                let (a, b) = (self.directed(out, a)?, self.directed(out, b)?);
                TrackRule::Ratio { a, b, of }
            }
            ("follow", [track, other]) => TrackRule::Follow {
                track: self.whole(out, track)?,
                other: self.whole(out, other)?,
                offset: self.offset()?,
            },
            ("straight", [track]) => TrackRule::Straight(self.whole(out, track)?),
            ("bend_radius", [track]) => TrackRule::BendRadius {
                track: self.whole(out, track)?,
                min: self.least(),
            },
            ("no_cross", [a, b]) => TrackRule::NoCross {
                a: self.whole(out, a)?,
                b: self.whole(out, b)?,
            },
            ("fixed", [a]) => return self.stays(out, a),
            ("near" | "apart" | "dist" | "dist_x" | "dist_y", _) if self.bound.is_none() => {
                let message = format!(
                    "`{}` of a track needs a bound: nothing weighs a wish about copper",
                    self.kind
                );
                return Err(Miss::Subject(message));
            }
            ("align", _) if self.takes_parts() => return Err(self.of_parts()),
            (
                "near" | "apart" | "clearance" | "dist" | "dist_x" | "dist_y" | "coincident" | "concentric"
                | "on" | "midpoint" | "inside" | "outside" | "align" | "order" | "symmetric",
                _,
            ) if &*self.fact.facet != "body" => return self.placed(out),
            _ => return Err(self.of_parts()),
        };
        let tracks: Vec<&Path> = match &rule {
            TrackRule::Turned { track, to, .. }
            | TrackRule::Collinear { track, to }
            | TrackRule::Tangent { track, to } => std::iter::once(track).chain(path(to)).collect(),
            TrackRule::Ratio { a, b, .. } => path(a).into_iter().chain(path(b)).collect(),
            TrackRule::Follow {
                track: a, other: b, ..
            }
            | TrackRule::NoCross { a, b } => vec![a, b],
            TrackRule::Heading { track, .. }
            | TrackRule::OnTrack { track, .. }
            | TrackRule::Straight(track)
            | TrackRule::BendRadius { track, .. } => vec![track],
            TrackRule::Placed(_) => Vec::new(),
        };
        let between = self.between(out, &tracks)?;
        let within = match given(self.fact.value.field("within")) {
            Some(area) => Some(self.read.zone_shape(self.at, Some(area)).ok_or(Miss::Solved)?),
            None => None,
        };
        self.track_rule(out, rule, between, within);
        Ok(())
    }

    fn of_parts(&self) -> Miss {
        Miss::Subject(format!(
            "`{}` is about parts and modules, not about tracks",
            self.kind
        ))
    }

    /// Whether `align` states a shape or a pitch, which are those of parts.
    fn takes_parts(&self) -> bool {
        ["shape", "pitch"]
            .iter()
            .any(|name| relation::option(&self.fact.value, name).is_some())
    }

    fn offset(&self) -> Found<Nm> {
        let stated = self.read.length(self.at, hard_eq(self));
        stated
            .filter(|o| *o > Nm::ZERO)
            .ok_or_else(|| Miss::Subject("`follow` needs an `offset` above zero, with one value".to_owned()))
    }

    /// Nothing moves an item with a place; one without has none to stay at.
    fn stays(&self, out: &Lowered, value: &Value) -> Found {
        let (path, name) = match self.item(value) {
            Some(PlaceAnchor::Item { track, name, .. }) => (track, Some(name)),
            _ => (self.whole(out, value)?, None),
        };
        let spec = out
            .layout
            .tracks
            .iter()
            .find(|t| t.path == path)
            .ok_or(Miss::Broken)?;
        let mut nodes = spec
            .nodes
            .iter()
            .filter(|n| name.as_ref().is_none_or(|name| n.name == *name));
        if nodes.any(|n| matches!(n.pos, NodePos::Free)) {
            let message = "`fixed` keeps what has a place, and the router chooses this one: state its `at`";
            return Err(Miss::Subject(message.to_owned()));
        }
        Ok(())
    }
}

fn hard_eq<'v>(stated: &'v Stated<'_, '_, '_, '_>) -> Option<&'v Value> {
    match stated.fact.value.field("hard").map(Value::plain) {
        Some(Value::Struct(bound)) => given(bound.field("eq")),
        _ => None,
    }
}

fn path(of: &Directed) -> Option<&Path> {
    match of {
        Directed::Track(path) => Some(path),
        Directed::Curve(_) => None,
    }
}

/// Lays the automatic spans of `straight` stretches as straight ones, where both ends have a place.
pub(super) fn straighten(out: &mut Lowered) {
    let layout = &mut out.layout;
    for relation in &layout.track_relations {
        let (TrackRule::Straight(path), None) = (&relation.rule, &relation.within) else {
            continue;
        };
        let Some(spec) = layout.tracks.iter_mut().find(|t| t.path == *path) else {
            continue;
        };
        let spec = Arc::make_mut(spec);
        let (from, to) = match &relation.between {
            Some(s) => match stretch(spec, &s.from, &s.to) {
                Some(of) => of,
                None => continue,
            },
            None => (0, spec.spans.len()),
        };
        for i in from..to {
            let is_free = |n: usize| spec.nodes.get(n).is_none_or(|n| matches!(n.pos, NodePos::Free));
            let open = is_free(i) || is_free(i + 1);
            if let Some(span) = spec
                .spans
                .get_mut(i)
                .filter(|s| !open && s.mode == SpanMode::Auto)
            {
                span.mode = SpanMode::Manual(Vec::new());
            }
        }
    }
}
