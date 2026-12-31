//! Anchors: the named points, directions and lines every entity exposes (`docs/07-layout.typ`, table
//! "Anchors"). Roles come first (`corner.ne`, `edge.top`, `center`); indices (`corner[2]`) exist only
//! where a shape has no roles (polygon, polyline) or as documented aliases, so a reference does not depend
//! on the order a shape was built in. An anchor that does not exist is a failure, never a fallback to a
//! similar one.

use core::fmt;

use zap_base::diag::Code;
use zap_base::num::{Angle, Decimal, Nm, Point2, Vec2};

use crate::sketch::arith::{QUARTER, lerp, norm_angle, unit_param};
use crate::sketch::entity::{Arc, Entity, EntityKind, Rect, Segment, on_circle};
use crate::sketch::validate::codes;
use crate::sketch::value::{AnchorValue, Dir, Line, ValueKind};

#[cfg(test)]
mod tests;

/// The eight compass points of a bounding box (`bbox.ne`). North is +y.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Compass {
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
    Nw,
}

impl Compass {
    pub const ALL: [Compass; 8] = [
        Compass::N,
        Compass::Ne,
        Compass::E,
        Compass::Se,
        Compass::S,
        Compass::Sw,
        Compass::W,
        Compass::Nw,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Compass::N => "n",
            Compass::Ne => "ne",
            Compass::E => "e",
            Compass::Se => "se",
            Compass::S => "s",
            Compass::Sw => "sw",
            Compass::W => "w",
            Compass::Nw => "nw",
        }
    }

    pub fn parse(text: &str) -> Option<Compass> {
        Compass::ALL.into_iter().find(|c| c.name() == text)
    }
}

/// Which corner. Roles are in the shape's own frame (north is its local +y); `Index` counts
/// counterclockwise from the lower left on rectangles (`0 = sw, 1 = se, 2 = ne, 3 = nw`) and follows the
/// vertex order on polygons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CornerSel {
    Ne,
    Nw,
    Se,
    Sw,
    Index(usize),
    /// Corner `index` of hole `hole` of a polygon.
    Hole {
        hole: usize,
        index: usize,
    },
}

/// Which edge. On rectangles `0 = bottom, 1 = right, 2 = top, 3 = left`, each running counterclockwise;
/// on slots `0 = bottom, 1 = top`; on polygons and polylines the vertex order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeSel {
    Top,
    Bottom,
    Left,
    Right,
    Index(usize),
    Hole { hole: usize, index: usize },
}

/// An anchor of an edge, which is a segment with the segment's anchors (`edge.top.mid`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgePart {
    Start,
    End,
    Mid,
    At(Decimal),
    Dir,
    Normal,
}

impl EdgePart {
    pub fn role(self) -> AnchorRole {
        match self {
            EdgePart::Start => AnchorRole::Start,
            EdgePart::End => AnchorRole::End,
            EdgePart::Mid => AnchorRole::Mid,
            EdgePart::At(t) => AnchorRole::At(t),
            EdgePart::Dir => AnchorRole::Dir,
            EdgePart::Normal => AnchorRole::Normal,
        }
    }

    fn parse(text: &str) -> Option<EdgePart> {
        match AnchorRole::parse(text)? {
            AnchorRole::Start => Some(EdgePart::Start),
            AnchorRole::End => Some(EdgePart::End),
            AnchorRole::Mid => Some(EdgePart::Mid),
            AnchorRole::At(t) => Some(EdgePart::At(t)),
            AnchorRole::Dir => Some(EdgePart::Dir),
            AnchorRole::Normal => Some(EdgePart::Normal),
            _ => None,
        }
    }
}

/// The name of an anchor on an entity; its text form (`Display`, [`AnchorRole::parse`]) is the path
/// segment used in source, UI and API (`corner.ne`, `edge[1].mid`, `quadrant(2)`, `at(0.25)`, `at(60deg)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnchorRole {
    /// Geometric center: of the shape, the circle, or the bounding box for chains and polygons.
    Center,
    /// The entity's own origin: its defining point (start, center, first vertex, through-point).
    Origin,
    /// The entity's own x and y axes as lines through its origin.
    AxisX,
    AxisY,
    /// The area centroid (polygon); the center for symmetric shapes.
    Centroid,
    BBox(Compass),
    Start,
    End,
    Mid,
    /// The point at parameter `0 <= t <= 1` along a segment or an arc's sweep.
    At(Decimal),
    Dir,
    /// The left-hand normal of the direction.
    Normal,
    /// The point at `n · 90°` (`n` in `0..4`) on a circle or an arc's carrier circle; on an ellipse the
    /// ends of its axes in its own frame.
    Quadrant(u8),
    /// The point at a direction on a circle or arc carrier; the parameter angle on an ellipse.
    AtAngle(Angle),
    /// The counterclockwise tangent direction at a direction on a circle or arc.
    Tangent(Angle),
    Corner(CornerSel),
    /// An edge as a segment, or one of the edge's own anchors.
    Edge(EdgeSel, Option<EdgePart>),
    Vertex(usize),
    /// The point at an offset in the entity's own frame (origin, rotation and mirror): a pin of a placed
    /// part, a mark on a body. Defined on points (a translation only) and rectangle-like shapes (their
    /// center, rotation and mirror).
    Local(Vec2),
}

impl AnchorRole {
    /// The type of the value this role evaluates to, independent of the entity.
    pub fn value_kind(&self) -> ValueKind {
        use AnchorRole as R;
        match self {
            R::Dir | R::Normal | R::Tangent(_) => ValueKind::Dir,
            R::AxisX | R::AxisY => ValueKind::Line,
            R::Edge(_, None) => ValueKind::Segment,
            R::Edge(_, Some(part)) => part.role().value_kind(),
            R::Center
            | R::Origin
            | R::Centroid
            | R::BBox(_)
            | R::Start
            | R::End
            | R::Mid
            | R::At(_)
            | R::Quadrant(_)
            | R::AtAngle(_)
            | R::Corner(_)
            | R::Vertex(_)
            | R::Local(_) => ValueKind::Point,
        }
    }

    /// Parses the text form; `None` if it names no role.
    pub fn parse(text: &str) -> Option<AnchorRole> {
        use AnchorRole as R;
        let simple = match text {
            "center" => Some(R::Center),
            "origin" => Some(R::Origin),
            "axis_x" => Some(R::AxisX),
            "axis_y" => Some(R::AxisY),
            "centroid" => Some(R::Centroid),
            "start" => Some(R::Start),
            "end" => Some(R::End),
            "mid" => Some(R::Mid),
            "dir" => Some(R::Dir),
            "normal" => Some(R::Normal),
            _ => None,
        };
        if simple.is_some() {
            return simple;
        }
        if let Some(c) = text.strip_prefix("bbox.") {
            return Compass::parse(c).map(R::BBox);
        }
        if let Some(arg) = call(text, "quadrant") {
            return arg.parse::<u8>().ok().map(R::Quadrant);
        }
        if let Some(arg) = call(text, "tangent") {
            return parse_deg(arg).map(R::Tangent);
        }
        if let Some(arg) = call(text, "at") {
            return if arg.ends_with("deg") {
                parse_deg(arg).map(R::AtAngle)
            } else {
                Decimal::parse(arg).ok().map(R::At)
            };
        }
        if let Some(arg) = call(text, "local") {
            let (x, y) = arg.split_once(',')?;
            let nm = |s: &str| s.trim().strip_suffix("nm")?.parse::<i64>().ok().map(Nm);
            return Some(R::Local(Vec2::new(nm(x)?, nm(y)?)));
        }
        if let Some((i, rest)) = index(text, "vertex") {
            return rest.is_empty().then_some(R::Vertex(i));
        }
        if let Some(rest) = text.strip_prefix("corner.") {
            let sel = match rest {
                "ne" => CornerSel::Ne,
                "nw" => CornerSel::Nw,
                "se" => CornerSel::Se,
                "sw" => CornerSel::Sw,
                _ => return None,
            };
            return Some(R::Corner(sel));
        }
        if let Some((i, rest)) = index(text, "corner") {
            return rest.is_empty().then_some(R::Corner(CornerSel::Index(i)));
        }
        if let Some(rest) = text.strip_prefix("edge.") {
            let (side, tail) = match rest.split_once('.') {
                Some((side, tail)) => (side, Some(tail)),
                None => (rest, None),
            };
            let sel = match side {
                "top" => EdgeSel::Top,
                "bottom" => EdgeSel::Bottom,
                "left" => EdgeSel::Left,
                "right" => EdgeSel::Right,
                _ => return None,
            };
            let part = match tail {
                None => None,
                Some(t) => Some(EdgePart::parse(t)?),
            };
            return Some(R::Edge(sel, part));
        }
        if let Some((i, rest)) = index(text, "edge") {
            return Some(R::Edge(EdgeSel::Index(i), edge_part(rest)?));
        }
        if let Some((hole, rest)) = index(text, "hole") {
            let rest = rest.strip_prefix('.')?;
            if let Some((i, tail)) = index(rest, "corner") {
                return tail
                    .is_empty()
                    .then_some(R::Corner(CornerSel::Hole { hole, index: i }));
            }
            if let Some((i, tail)) = index(rest, "edge") {
                return Some(R::Edge(EdgeSel::Hole { hole, index: i }, edge_part(tail)?));
            }
        }
        None
    }
}

/// `name(arg)` → `arg`.
fn call<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

/// `name[i]rest` → `(i, rest)`.
fn index<'a>(text: &'a str, name: &str) -> Option<(usize, &'a str)> {
    let rest = text.strip_prefix(name)?.strip_prefix('[')?;
    let (n, rest) = rest.split_once(']')?;
    Some((n.parse().ok()?, rest))
}

/// The optional `.part` after an edge; `None` if it is malformed.
fn edge_part(rest: &str) -> Option<Option<EdgePart>> {
    if rest.is_empty() {
        return Some(None);
    }
    Some(Some(EdgePart::parse(rest.strip_prefix('.')?)?))
}

fn parse_deg(arg: &str) -> Option<Angle> {
    Angle::from_degrees_decimal(Decimal::parse(arg.strip_suffix("deg")?).ok()?)
}

/// An angle printed as decimal degrees with a `deg` suffix, without trailing zeros.
pub(crate) struct Deg(pub Angle);

impl fmt::Display for Deg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = i128::from(self.0.0);
        let sign = if v < 0 { "-" } else { "" };
        let (whole, frac) = (v.abs() / 1_000_000, v.abs() % 1_000_000);
        if frac == 0 {
            write!(f, "{sign}{whole}deg")
        } else {
            let digits = format!("{frac:06}");
            write!(f, "{sign}{whole}.{}deg", digits.trim_end_matches('0'))
        }
    }
}

impl fmt::Display for EdgePart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.role(), f)
    }
}

impl fmt::Display for AnchorRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use AnchorRole as R;
        match self {
            R::Center => f.write_str("center"),
            R::Origin => f.write_str("origin"),
            R::AxisX => f.write_str("axis_x"),
            R::AxisY => f.write_str("axis_y"),
            R::Centroid => f.write_str("centroid"),
            R::BBox(c) => write!(f, "bbox.{}", c.name()),
            R::Start => f.write_str("start"),
            R::End => f.write_str("end"),
            R::Mid => f.write_str("mid"),
            R::At(t) => write!(f, "at({t})"),
            R::Dir => f.write_str("dir"),
            R::Normal => f.write_str("normal"),
            R::Quadrant(n) => write!(f, "quadrant({n})"),
            R::AtAngle(a) => write!(f, "at({})", Deg(*a)),
            R::Tangent(a) => write!(f, "tangent({})", Deg(*a)),
            R::Corner(c) => match c {
                CornerSel::Ne => f.write_str("corner.ne"),
                CornerSel::Nw => f.write_str("corner.nw"),
                CornerSel::Se => f.write_str("corner.se"),
                CornerSel::Sw => f.write_str("corner.sw"),
                CornerSel::Index(i) => write!(f, "corner[{i}]"),
                CornerSel::Hole { hole, index } => write!(f, "hole[{hole}].corner[{index}]"),
            },
            R::Edge(e, part) => {
                match e {
                    EdgeSel::Top => f.write_str("edge.top")?,
                    EdgeSel::Bottom => f.write_str("edge.bottom")?,
                    EdgeSel::Left => f.write_str("edge.left")?,
                    EdgeSel::Right => f.write_str("edge.right")?,
                    EdgeSel::Index(i) => write!(f, "edge[{i}]")?,
                    EdgeSel::Hole { hole, index } => write!(f, "hole[{hole}].edge[{index}]")?,
                }
                match part {
                    Some(p) => write!(f, ".{p}"),
                    None => Ok(()),
                }
            }
            R::Vertex(i) => write!(f, "vertex[{i}]"),
            R::Local(v) => write!(f, "local({}nm, {}nm)", v.x.0, v.y.0),
        }
    }
}

/// Why an anchor (or a derived anchor) has no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnchorFailure {
    /// The entity kind has no anchor of that name.
    NotOnEntity {
        kind: EntityKind,
        role: AnchorRole,
    },
    IndexOutOfRange {
        index: usize,
        len: usize,
    },
    /// A parameter outside its range (`at(t)` outside `0..1`, `quadrant(n)` outside `0..4`).
    ParamOutOfRange,
    /// The entity is degenerate where the anchor needs it not to be (direction of a zero-length segment).
    Degenerate,
    /// The anchor needs a bounded entity (`bbox` of a line).
    Unbounded,
    /// The operation is not implemented for these operands (offset of an ellipse).
    Unsupported,
    /// A coordinate does not fit 64-bit nanometers.
    Overflow,
}

impl AnchorFailure {
    pub fn code(&self) -> Code {
        match self {
            AnchorFailure::NotOnEntity { .. } => codes::UNKNOWN_ANCHOR,
            AnchorFailure::IndexOutOfRange { .. } => codes::ANCHOR_INDEX,
            AnchorFailure::ParamOutOfRange => codes::ANCHOR_PARAM,
            AnchorFailure::Degenerate => codes::DEGENERATE,
            AnchorFailure::Unbounded => codes::UNBOUNDED,
            AnchorFailure::Unsupported => codes::UNSUPPORTED,
            AnchorFailure::Overflow => codes::OVERFLOW,
        }
    }

    pub fn message(&self) -> String {
        match self {
            AnchorFailure::NotOnEntity { kind, role } => format!("a {} has no anchor `{role}`", kind.name()),
            AnchorFailure::IndexOutOfRange { index, len } => {
                format!("index {index} is out of range: there are {len}")
            }
            AnchorFailure::ParamOutOfRange => "the parameter is out of range".to_string(),
            AnchorFailure::Degenerate => "the geometry is degenerate here".to_string(),
            AnchorFailure::Unbounded => "the entity is unbounded".to_string(),
            AnchorFailure::Unsupported => "this operation is not supported for these entities".to_string(),
            AnchorFailure::Overflow => "a coordinate does not fit 64-bit nanometers".to_string(),
        }
    }
}

type Eval = Result<AnchorValue, AnchorFailure>;

fn point(p: Point2) -> Eval {
    Ok(AnchorValue::Point(p))
}

fn point_r(p: Result<Point2, AnchorFailure>) -> Eval {
    p.map(AnchorValue::Point)
}

fn line(through: Point2, dir: Dir) -> Eval {
    Ok(AnchorValue::Line(Line { through, dir }))
}

/// The direction `a + quarters · 90°`.
fn dir_at(a: Angle, quarters: i64) -> Dir {
    Dir::from_angle(norm_angle(i128::from(a.0) + i128::from(quarters * QUARTER)))
}

/// The direction of quadrant `n`, `0..4`.
fn quadrant(n: u8) -> Result<Angle, AnchorFailure> {
    if n < 4 {
        Ok(Angle(i64::from(n) * QUARTER))
    } else {
        Err(AnchorFailure::ParamOutOfRange)
    }
}

fn lerp_point(s: &Segment, num: i128, den: i128) -> Eval {
    lerp(s.start, s.end, num, den)
        .map(AnchorValue::Point)
        .ok_or(AnchorFailure::Overflow)
}

/// The anchors of a segment, also used for edges; `None` when the role is not a segment anchor.
fn segment_anchor(s: &Segment, role: &AnchorRole) -> Option<Eval> {
    use AnchorRole as R;
    let dir = || s.dir().ok_or(AnchorFailure::Degenerate);
    Some(match role {
        R::Start | R::Origin => point(s.start),
        R::End => point(s.end),
        R::Mid | R::Center | R::Centroid => lerp_point(s, 1, 2),
        R::At(t) => match unit_param(*t) {
            Some((num, den)) => lerp_point(s, num, den),
            None => Err(AnchorFailure::ParamOutOfRange),
        },
        R::Dir => dir().map(AnchorValue::Dir),
        R::Normal => dir().map(|d| AnchorValue::Dir(d.normal())),
        R::AxisX => dir().and_then(|d| line(s.start, d)),
        R::AxisY => dir().and_then(|d| line(s.start, d.normal())),
        _ => return None,
    })
}

fn edge_value(s: Segment, part: &Option<EdgePart>) -> Eval {
    match part {
        None => Ok(AnchorValue::Segment(s)),
        Some(p) => segment_anchor(&s, &p.role()).unwrap_or(Err(AnchorFailure::Unsupported)),
    }
}

/// Anchors of circles and arcs (`arc` set for an arc).
fn round_anchor(center: Point2, radius: Nm, arc: Option<&Arc>, role: &AnchorRole) -> Option<Eval> {
    use AnchorRole as R;
    let at = |a: Angle| point_r(on_circle(center, radius, a));
    Some(match (role, arc) {
        (R::Center | R::Origin | R::Centroid, _) => point(center),
        (R::Quadrant(n), _) => quadrant(*n).and_then(at),
        (R::AtAngle(a), _) => at(*a),
        (R::Tangent(a), _) => Ok(AnchorValue::Dir(dir_at(*a, 1))),
        (R::AxisX, _) => line(center, Dir::EAST),
        (R::AxisY, _) => line(center, Dir::NORTH),
        (R::Start | R::End, None) => at(Angle::ZERO),
        (R::Mid, None) => at(Angle(2 * QUARTER)),
        (R::Start, Some(a)) => at(a.start),
        (R::End, Some(a)) => at(a.end_angle()),
        (R::Mid, Some(a)) => a.mid_angle().ok_or(AnchorFailure::Overflow).and_then(at),
        (R::At(t), Some(a)) => match unit_param(*t) {
            Some((num, den)) => a.angle_at(num, den).ok_or(AnchorFailure::Overflow).and_then(at),
            None => Err(AnchorFailure::ParamOutOfRange),
        },
        _ => return None,
    })
}

/// Anchors of rectangle-like shapes; `edge(i)` yields edge `i` (`0 = bottom … 3 = left`).
fn rect_anchor(
    rect: &Rect,
    role: &AnchorRole,
    edge: impl Fn(usize) -> Result<Segment, AnchorFailure>,
) -> Option<Eval> {
    use AnchorRole as R;
    Some(match role {
        R::Center | R::Origin | R::Centroid => point(rect.center),
        R::Corner(sel) => {
            let i = match sel {
                CornerSel::Sw => 0,
                CornerSel::Se => 1,
                CornerSel::Ne => 2,
                CornerSel::Nw => 3,
                CornerSel::Index(i) => *i,
                CornerSel::Hole { .. } => return None,
            };
            point_r(rect.corner(i))
        }
        R::Edge(sel, part) => {
            let i = match sel {
                EdgeSel::Bottom => 0,
                EdgeSel::Right => 1,
                EdgeSel::Top => 2,
                EdgeSel::Left => 3,
                EdgeSel::Index(i) => *i,
                EdgeSel::Hole { .. } => return None,
            };
            edge(i).and_then(|s| edge_value(s, part))
        }
        R::AxisX => line(rect.center, rect.axis()),
        R::AxisY => line(rect.center, rect.axis_y()),
        _ => return None,
    })
}

impl Entity {
    /// The value of the anchor `role`. Exact where the geometry allows it (axis-aligned shapes, multiples
    /// of 90°, rational parameters), otherwise rounded half away from zero to whole nanometers.
    pub fn anchor(&self, role: &AnchorRole) -> Result<AnchorValue, AnchorFailure> {
        use AnchorRole as R;
        if let R::BBox(c) = role {
            return Ok(AnchorValue::Point(self.bbox()?.at(*c)));
        }
        if let R::Local(v) = role {
            return match self {
                Entity::Point(p) => {
                    p.at.checked_add(*v)
                        .ok_or(AnchorFailure::Overflow)
                        .and_then(point)
                }
                Entity::Rect(r) => point_r(r.local_point(*v)),
                Entity::TextBox(t) => point_r(t.rect.local_point(*v)),
                Entity::RoundRect(r) => point_r(r.rect.local_point(*v)),
                _ => Err(AnchorFailure::NotOnEntity {
                    kind: self.kind(),
                    role: *role,
                }),
            };
        }
        let found = match self {
            Entity::Point(p) => match role {
                R::Center | R::Origin | R::Centroid => Some(point(p.at)),
                R::AxisX => Some(line(p.at, Dir::EAST)),
                R::AxisY => Some(line(p.at, Dir::NORTH)),
                _ => None,
            },
            Entity::Segment(s) => segment_anchor(s, role),
            Entity::Line(l) => match role {
                R::Origin => Some(point(l.through)),
                R::Dir => Some(Ok(AnchorValue::Dir(l.dir))),
                R::Normal => Some(Ok(AnchorValue::Dir(l.dir.normal()))),
                R::AxisX => Some(line(l.through, l.dir)),
                R::AxisY => Some(line(l.through, l.dir.normal())),
                R::Center | R::Centroid => Some(Err(AnchorFailure::Unbounded)),
                _ => None,
            },
            Entity::Ray(r) => match role {
                R::Origin | R::Start => Some(point(r.origin)),
                R::Dir => Some(Ok(AnchorValue::Dir(r.dir))),
                R::Normal => Some(Ok(AnchorValue::Dir(r.dir.normal()))),
                R::AxisX => Some(line(r.origin, r.dir)),
                R::AxisY => Some(line(r.origin, r.dir.normal())),
                R::Center | R::Centroid => Some(Err(AnchorFailure::Unbounded)),
                _ => None,
            },
            Entity::Circle(c) => round_anchor(c.center, c.radius, None, role),
            Entity::Arc(a) => round_anchor(a.center, a.radius, Some(a), role),
            Entity::Ellipse(e) => match role {
                R::Center | R::Origin | R::Centroid => Some(point(e.center)),
                R::Quadrant(n) => Some(quadrant(*n).and_then(|a| point_r(e.point_at(a)))),
                R::AtAngle(t) => Some(point_r(e.point_at(*t))),
                R::AxisX => Some(line(e.center, dir_at(e.rotation, 0))),
                R::AxisY => Some(line(e.center, dir_at(e.rotation, 1))),
                _ => None,
            },
            Entity::Polyline(l) => match role {
                R::Start | R::Origin => Some(
                    l.points
                        .first()
                        .copied()
                        .ok_or(AnchorFailure::Degenerate)
                        .and_then(point),
                ),
                R::End => Some(
                    l.points
                        .last()
                        .copied()
                        .ok_or(AnchorFailure::Degenerate)
                        .and_then(point),
                ),
                R::Vertex(i) => Some(
                    l.points
                        .get(*i)
                        .copied()
                        .ok_or(AnchorFailure::IndexOutOfRange {
                            index: *i,
                            len: l.points.len(),
                        })
                        .and_then(point),
                ),
                R::Edge(EdgeSel::Index(i), part) => Some(l.edge(*i).and_then(|s| edge_value(s, part))),
                R::Center => Some(self.bbox().map(|b| AnchorValue::Point(b.center()))),
                _ => None,
            },
            Entity::Polygon(g) => match role {
                R::Corner(CornerSel::Index(i)) | R::Vertex(i) => Some(point_r(g.corner(None, *i))),
                R::Corner(CornerSel::Hole { hole, index }) => Some(point_r(g.corner(Some(*hole), *index))),
                R::Edge(EdgeSel::Index(i), part) => Some(g.edge(None, *i).and_then(|s| edge_value(s, part))),
                R::Edge(EdgeSel::Hole { hole, index }, part) => {
                    Some(g.edge(Some(*hole), *index).and_then(|s| edge_value(s, part)))
                }
                R::Centroid => Some(point_r(g.centroid())),
                R::Center => Some(self.bbox().map(|b| AnchorValue::Point(b.center()))),
                R::Origin => Some(point_r(g.corner(None, 0))),
                _ => None,
            },
            Entity::Rect(r) => rect_anchor(r, role, |i| r.edge(i)),
            Entity::TextBox(t) => rect_anchor(&t.rect, role, |i| t.rect.edge(i)),
            Entity::RoundRect(r) => rect_anchor(&r.rect, role, |i| r.straight_edge(i)),
            Entity::Slot(s) => match role {
                R::Center | R::Origin | R::Centroid => Some(point(s.center)),
                R::Start => Some(point_r(s.arc_center(false))),
                R::End => Some(point_r(s.arc_center(true))),
                R::Dir => Some(Ok(AnchorValue::Dir(s.axis()))),
                R::Normal => Some(Ok(AnchorValue::Dir(s.axis().normal()))),
                R::AxisX => Some(line(s.center, s.axis())),
                R::AxisY => Some(line(s.center, s.axis().normal())),
                R::Edge(sel, part) => {
                    let i = match sel {
                        EdgeSel::Bottom => Some(0),
                        EdgeSel::Top => Some(1),
                        EdgeSel::Index(i) => Some(*i),
                        _ => None,
                    };
                    i.map(|i| s.side(i).and_then(|seg| edge_value(seg, part)))
                }
                _ => None,
            },
        };
        found.unwrap_or_else(|| {
            Err(AnchorFailure::NotOnEntity {
                kind: self.kind(),
                role: *role,
            })
        })
    }

    /// The anchors this entity offers by name, without the parametric ones (`at(t)`, `at(angle)`,
    /// `tangent(angle)`) and without the parts of edges, in a fixed order. Every listed role evaluates on
    /// a well-formed entity; this is what snapping and completion offer.
    pub fn roles(&self) -> Vec<AnchorRole> {
        use AnchorRole as R;
        let mut out: Vec<AnchorRole> = Vec::new();
        let quadrants = (0..4u8).map(R::Quadrant);
        match self {
            Entity::Point(_) => out.extend([R::Center, R::Origin, R::AxisX, R::AxisY]),
            Entity::Segment(_) => out.extend([
                R::Start,
                R::End,
                R::Mid,
                R::Dir,
                R::Normal,
                R::Origin,
                R::AxisX,
                R::AxisY,
            ]),
            Entity::Line(_) => out.extend([R::Origin, R::Dir, R::Normal, R::AxisX, R::AxisY]),
            Entity::Ray(_) => out.extend([R::Origin, R::Start, R::Dir, R::Normal, R::AxisX, R::AxisY]),
            Entity::Circle(_) => {
                out.extend([R::Center, R::Origin, R::AxisX, R::AxisY]);
                out.extend(quadrants);
            }
            Entity::Arc(_) => {
                out.extend([R::Center, R::Start, R::End, R::Mid, R::AxisX, R::AxisY]);
                out.extend(quadrants);
            }
            Entity::Ellipse(_) => {
                out.extend([R::Center, R::AxisX, R::AxisY]);
                out.extend(quadrants);
            }
            Entity::Polyline(l) => {
                out.extend([R::Start, R::End, R::Center]);
                out.extend((0..l.points.len()).map(R::Vertex));
                out.extend((0..l.points.len().saturating_sub(1)).map(|i| R::Edge(EdgeSel::Index(i), None)));
            }
            Entity::Polygon(g) => {
                out.extend([R::Center, R::Centroid]);
                out.extend((0..g.outer.len()).map(|i| R::Corner(CornerSel::Index(i))));
                out.extend((0..g.outer.len()).map(|i| R::Edge(EdgeSel::Index(i), None)));
                for (hole, ring) in g.holes.iter().enumerate() {
                    out.extend((0..ring.len()).map(|index| R::Corner(CornerSel::Hole { hole, index })));
                    out.extend((0..ring.len()).map(|index| R::Edge(EdgeSel::Hole { hole, index }, None)));
                }
            }
            Entity::Rect(_) | Entity::RoundRect(_) | Entity::TextBox(_) => {
                out.extend([R::Center, R::AxisX, R::AxisY]);
                out.extend([CornerSel::Ne, CornerSel::Nw, CornerSel::Se, CornerSel::Sw].map(R::Corner));
                out.extend(
                    [EdgeSel::Top, EdgeSel::Bottom, EdgeSel::Left, EdgeSel::Right].map(|e| R::Edge(e, None)),
                );
            }
            Entity::Slot(_) => {
                out.extend([R::Center, R::Start, R::End, R::Dir, R::Normal, R::AxisX, R::AxisY]);
                out.extend([EdgeSel::Top, EdgeSel::Bottom].map(|e| R::Edge(e, None)));
            }
        }
        if !matches!(self, Entity::Line(_) | Entity::Ray(_)) {
            out.extend(Compass::ALL.map(R::BBox));
        }
        out
    }
}
