use super::value::{mismatch, record_fields};
use super::{AbiError, Cbor, Decode, Encode, Variant, VariantData};
use crate::num::{Nm, Point2};

/// A piece of a curve, from the end of the piece before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Segment {
    Line { end: Point2 },
    Arc { end: Point2, center: Point2, ccw: bool },
}

impl Segment {
    pub fn end(&self) -> Point2 {
        match self {
            Segment::Line { end } | Segment::Arc { end, .. } => *end,
        }
    }
}

/// A curve. A closed one ends where it starts: the last segment leads back to `start`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Curve {
    pub start: Point2,
    pub segments: Vec<Segment>,
    pub closed: bool,
}

impl Curve {
    /// The lines between `points` in order, and back to the first one if `closed`. `None` without two points.
    pub fn polyline(points: &[Point2], closed: bool) -> Option<Curve> {
        let (start, rest) = points.split_first()?;
        if rest.is_empty() {
            return None;
        }
        let back = closed.then_some(start);
        Some(Curve {
            start: *start,
            segments: rest
                .iter()
                .chain(back)
                .map(|end| Segment::Line { end: *end })
                .collect(),
            closed,
        })
    }
}

/// An area: closed outlines, outer ones counter-clockwise and holes clockwise.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Region(pub Vec<Curve>);

pub type Point3 = (Nm, Nm, Nm);

/// An axis of the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Along {
    X,
    Y,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Solid {
    /// Between two opposite corners.
    Cuboid(Point3, Point3),
    /// A region from one height to another.
    Extrude(Region, Nm, Nm),
    /// A region in the plane across an axis, (y, z) or (x, z), from one place on the axis to another.
    Prism(Along, Region, Nm, Nm),
    All(Vec<Solid>),
}

impl Encode for Segment {
    fn encode(&self) -> Cbor {
        match self {
            Segment::Line { end } => ("l", end).encode(),
            Segment::Arc { end, center, ccw } => ("a", end, center, ccw).encode(),
        }
    }
}
impl Decode for Segment {
    fn decode(item: &Cbor) -> Result<Segment, AbiError> {
        if let Cbor::Array(items) = item {
            match items.as_slice() {
                [Cbor::Text(kind), end] if kind == "l" => {
                    return Ok(Segment::Line {
                        end: Point2::decode(end)?,
                    });
                }
                [Cbor::Text(kind), end, center, ccw] if kind == "a" => {
                    return Ok(Segment::Arc {
                        end: Point2::decode(end)?,
                        center: Point2::decode(center)?,
                        ccw: bool::decode(ccw)?,
                    });
                }
                _ => {}
            }
        }
        Err(mismatch(
            "a segment, [\"l\", end] or [\"a\", end, center, ccw]",
            item,
        ))
    }
}

impl Encode for Curve {
    fn encode(&self) -> Cbor {
        Cbor::map([
            ("start", self.start.encode()),
            ("segments", self.segments.encode()),
            ("closed", self.closed.encode()),
        ])
    }
}
impl Decode for Curve {
    fn decode(item: &Cbor) -> Result<Curve, AbiError> {
        let fields = record_fields(item, &["start", "segments", "closed"])?;
        let curve = Curve {
            start: Point2::decode(fields[0]).map_err(|e| e.within("start"))?,
            segments: Vec::decode(fields[1]).map_err(|e| e.within("segments"))?,
            closed: bool::decode(fields[2]).map_err(|e| e.within("closed"))?,
        };
        match curve.segments.last() {
            None => Err(mismatch("a curve with a segment", item)),
            Some(last) if curve.closed && last.end() != curve.start => {
                Err(mismatch("a closed curve that ends where it starts", item))
            }
            Some(_) => Ok(curve),
        }
    }
}

impl Encode for Region {
    fn encode(&self) -> Cbor {
        self.0.encode()
    }
}
/// The outlines are closed; which way they turn and that they do not cross is up to whoever builds with them.
impl Decode for Region {
    fn decode(item: &Cbor) -> Result<Region, AbiError> {
        let outlines = Vec::<Curve>::decode(item)?;
        match outlines.iter().position(|outline| !outline.closed) {
            Some(i) => Err(mismatch("a closed outline", item).within(&i.to_string())),
            None => Ok(Region(outlines)),
        }
    }
}

impl Encode for Solid {
    fn encode(&self) -> Cbor {
        let (name, data) = match self {
            Solid::All(solids) => return solids.encode(),
            Solid::Cuboid(from, to) => ("cuboid", vec![from.encode(), to.encode()]),
            Solid::Extrude(area, z0, z1) => ("extrude", vec![area.encode(), z0.encode(), z1.encode()]),
            Solid::Prism(along, area, from, to) => {
                let along = match along {
                    Along::X => "x",
                    Along::Y => "y",
                };
                let data = vec![Cbor::text(along), area.encode(), from.encode(), to.encode()];
                ("prism", data)
            }
        };
        Variant {
            name: name.to_owned(),
            data: VariantData::Positional(data),
        }
        .encode()
    }
}
impl Decode for Solid {
    fn decode(item: &Cbor) -> Result<Solid, AbiError> {
        if let Cbor::Array(_) = item {
            return Vec::decode(item).map(Solid::All);
        }
        if let Ok(Variant {
            name,
            data: VariantData::Positional(data),
        }) = Variant::decode(item)
        {
            match (name.as_str(), data.as_slice()) {
                ("cuboid", [from, to]) => {
                    return Ok(Solid::Cuboid(Point3::decode(from)?, Point3::decode(to)?));
                }
                ("extrude", [area, z0, z1]) => {
                    return Ok(Solid::Extrude(
                        Region::decode(area)?,
                        Nm::decode(z0)?,
                        Nm::decode(z1)?,
                    ));
                }
                ("prism", [along, area, from, to]) => {
                    let along = match String::decode(along)?.as_str() {
                        "x" => Along::X,
                        "y" => Along::Y,
                        _ => return Err(mismatch("the axis x or y", along)),
                    };
                    return Ok(Solid::Prism(
                        along,
                        Region::decode(area)?,
                        Nm::decode(from)?,
                        Nm::decode(to)?,
                    ));
                }
                _ => {}
            }
        }
        Err(mismatch("a solid", item))
    }
}
