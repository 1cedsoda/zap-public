//! Dimensions of a board drawing (spec section 12.5): what is measured, for [`zap_geom::board::dimension`].

use zap_base::num::{Angle, Nm};
use zap_geom::footprint::PadKind;
use zap_model::{DimensionKind, DimensionSpec, PlaceAnchor, Round, RoundMeasure};

use super::super::codes as language;
use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::value::{Geometry, Value};
use super::placed::{Found, Miss, Stated};
use super::read::{Fields, Read};
use super::{Lowered, codes, layout};

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    for (at, fact) in read.facts("layout", "Dimension") {
        let Some((name, data)) = fact.value.field("measure").and_then(|v| read.data(v)) else {
            continue;
        };
        let of = Measure {
            points: Stated {
                read,
                at,
                fact,
                kind: "dimension",
                subjects: &[],
                bound: None,
                purpose: None,
            },
            data,
        };
        match of.kind(name, out) {
            Ok(kind) => out.dimensions.push(DimensionSpec {
                instance: read.path_of(at),
                kind,
                span: fact.loc.span(read.w.program),
            }),
            Err(miss) => report(read, out, at, fact, miss),
        }
    }
}

fn report(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, miss: Miss) {
    let finding = match miss {
        Miss::Subject(message) => Finding::error(language::TYPE_MISMATCH, fact.loc, message),
        Miss::Solved => Finding::error(
            codes::LAYOUT_DIMENSION,
            fact.loc,
            "a dimension goes between points that are known: this one depends on where the parts end up",
        ),
        // It has a finding already.
        Miss::Broken => return,
    };
    out.found(read, at, finding);
}

struct Measure<'s, 'r, 'q, 'a> {
    points: Stated<'s, 'r, 'q, 'a>,
    data: &'s Fields,
}

impl Measure<'_, '_, '_, '_> {
    fn field(&self, name: &str) -> Option<&Value> {
        let mut fields = self.data.iter();
        fields.find(|(n, _)| n.as_deref() == Some(name)).map(|(_, v)| v)
    }

    fn anchor(&self, name: &str) -> Found<PlaceAnchor> {
        self.points.anchor(self.field(name).ok_or(Miss::Broken)?)
    }

    fn length(&self, name: &str) -> Found<Nm> {
        let (read, at) = (self.points.read, self.points.at);
        read.length(at, self.field(name)).ok_or(Miss::Broken)
    }

    fn kind(&self, name: &str, out: &Lowered) -> Found<DimensionKind> {
        let axis = || layout::axis(self.points.read, self.field("along"));
        Ok(match name {
            "distance" => DimensionKind::Distance {
                a: self.anchor("a")?,
                b: self.anchor("b")?,
                along: axis(),
                offset: self.length("offset")?,
            },
            "angle" => DimensionKind::Angle {
                at: self.anchor("at")?,
                a: self.anchor("a")?,
                b: self.anchor("b")?,
                radius: self.length("radius")?,
            },
            "ordinate" => DimensionKind::Ordinate {
                point: self.anchor("point")?,
                from: self.anchor("from")?,
                along: axis().ok_or(Miss::Broken)?,
                offset: self.length("offset")?,
            },
            _ => DimensionKind::Round {
                of: self.round(out)?,
                measure: match name {
                    "radius" => RoundMeasure::Radius,
                    _ => RoundMeasure::Diameter,
                },
                toward: self.toward()?,
            },
        })
    }

    fn toward(&self) -> Found<Angle> {
        let (read, at) = (self.points.read, self.points.at);
        read.angle(at, self.field("toward")).ok_or(Miss::Broken)
    }

    /// A circle or an arc, or the hole of a pin or a part.
    fn round(&self, out: &Lowered) -> Found<Round> {
        let (read, at) = (self.points.read, self.points.at);
        let value = self.field("of").ok_or(Miss::Broken)?;
        if let Ok(Value::Geometry(of)) = read.force(at, value) {
            let circle = match &*of {
                Geometry::Region(region) => region.as_circle(),
                Geometry::Curve(curve) => curve.center().and_then(|center| {
                    let start = curve.start();
                    let across = [(start.x.0, center.x.0), (start.y.0, center.y.0)];
                    let square: i128 = across.iter().map(|(a, b)| i128::from(a - b).pow(2)).sum();
                    Some((center, Nm(i64::try_from(square.isqrt()).ok()?)))
                }),
                _ => None,
            };
            let (by, radius) = circle.ok_or_else(|| {
                Miss::Subject("only a circle or an arc has a radius: this shape is neither".to_owned())
            })?;
            let anchor = Box::new(PlaceAnchor::Origin(read.path_of(at)));
            let center = PlaceAnchor::Offset { anchor, by };
            return Ok(Round::Circle { center, radius });
        }
        let anchor = self.points.anchor(value)?;
        let part = match &anchor {
            PlaceAnchor::Center(part) | PlaceAnchor::Pin { part, .. } => part,
            _ => {
                return Err(Miss::Subject(
                    "a point is not round: name the hole or the circle".to_owned(),
                ));
            }
        };
        // A part whose land pattern comes from elsewhere is measured on the board, if it has a hole.
        let is_hole = |made: &zap_geom::board::PartFootprint| {
            let mut pads = made.footprint.pads.iter().zip(&made.pins);
            pads.any(|(pad, pin)| {
                let is_round =
                    matches!(pad.kind, PadKind::Plated(d) | PadKind::Hole(d) if d.size.0 == d.size.1);
                let is_it = match &anchor {
                    PlaceAnchor::Pin { pin: of, .. } => pin.as_ref() == Some(of),
                    _ => true,
                };
                is_round && is_it
            })
        };
        if out.parts.get(part).is_some_and(|made| !is_hole(made)) {
            return Err(Miss::Subject(format!("`{part}` has no round hole here")));
        }
        Ok(Round::Hole(anchor))
    }
}
