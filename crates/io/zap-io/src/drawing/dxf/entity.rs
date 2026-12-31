//! The entities of a section or a block, each in its own coordinates mapped to those of the section.

use core::f64::consts::{PI, TAU};

use zap_base::num::math;
use zap_geom::drawing::{Affine, Cap, DrawingError, Ellipse, FillRule, Join, Nurbs, Path, Pen, Step, Xy};

use super::super::Notes;
use super::Layers;
use super::groups::{Group, Groups};

pub(super) struct Entity {
    pub layer: u32,
    /// On layer 0, which inside of a block means the layer of the insert.
    pub on_zero: bool,
    pub kind: Kind,
}

pub(super) enum Kind {
    Mark {
        paths: Vec<Path>,
        fill: Option<FillRule>,
        width: Option<f64>,
    },
    Insert(Insert),
}

pub(super) struct Insert {
    pub block: String,
    pub scale: Xy,
    pub columns: u32,
    pub rows: u32,
    pub spacing: Xy,
    /// Rotation, insertion point and plane.
    pub place: Affine,
}

/// Wide polylines end flush and have pointed corners.
pub(super) fn pen(width: f64) -> Pen {
    Pen {
        width,
        cap: Cap::Butt,
        join: Join::Miter(4.0),
    }
}

/// The entities up to the marker `end`, which is read as well.
pub(super) fn list(
    groups: &mut Groups<'_>,
    end: &str,
    layers: &mut Layers,
    notes: &mut Notes,
) -> Result<Vec<Entity>, DrawingError> {
    let mut out = Vec::new();
    loop {
        let head = groups.next()?;
        if head.code != 0 {
            continue;
        }
        if head.text() == end {
            // The groups of an ENDBLK are skipped by whoever looks for the next marker.
            return Ok(out);
        }
        let kind = head.text().to_owned();
        let raw = Raw::read(groups)?;
        let mut vertices = Vec::new();
        if kind == "POLYLINE" || (kind == "INSERT" && raw.int(66, 0)? == 1) {
            while matches!(groups.peek()?.text(), "VERTEX" | "ATTRIB") {
                groups.next()?;
                vertices.push(Raw::read(groups)?);
            }
            if groups.peek()?.is(0, "SEQEND") {
                groups.next()?;
                Raw::read(groups)?;
            }
        }
        // Paper space and invisible objects.
        if raw.int(67, 0)? == 1 || raw.int(60, 0)? == 1 {
            continue;
        }
        let name = raw.text(8).unwrap_or("0");
        let layer = layers.get(name);
        for kind in entity(&kind, &raw, &vertices, notes)? {
            out.push(Entity {
                layer,
                on_zero: name == "0",
                kind,
            });
        }
    }
}

/// The groups of one entity in their order.
struct Raw<'a>(Vec<Group<'a>>);

impl<'a> Raw<'a> {
    fn read(groups: &mut Groups<'a>) -> Result<Raw<'a>, DrawingError> {
        let mut own = Vec::new();
        // Data of other programs has codes that mean something else outside of it.
        let mut foreign = false;
        while groups.peek()?.code != 0 {
            let group = groups.next()?;
            match group.code {
                102 => foreign = group.text().starts_with('{'),
                1000.. => {}
                _ if !foreign => own.push(group),
                _ => {}
            }
        }
        Ok(Raw(own))
    }

    fn all(&self, code: i32) -> impl Iterator<Item = &Group<'a>> {
        self.0.iter().filter(move |g| g.code == code)
    }

    fn text(&self, code: i32) -> Option<&str> {
        self.all(code).next().map(Group::text)
    }

    fn real(&self, code: i32, otherwise: f64) -> Result<f64, DrawingError> {
        self.all(code).next().map_or(Ok(otherwise), Group::real)
    }

    fn int(&self, code: i32, otherwise: i64) -> Result<i64, DrawingError> {
        self.all(code).next().map_or(Ok(otherwise), Group::int)
    }

    /// The point at `code`, `code + 10` and `code + 20`.
    fn point(&self, code: i32) -> Result<[f64; 3], DrawingError> {
        Ok([
            self.real(code, 0.0)?,
            self.real(code + 10, 0.0)?,
            self.real(code + 20, 0.0)?,
        ])
    }

    fn flat(&self, code: i32) -> Result<Xy, DrawingError> {
        let [x, y, _] = self.point(code)?;
        Ok((x, y))
    }

    /// Several points with one code.
    fn points(&self, code: i32) -> Result<Vec<Xy>, DrawingError> {
        let xs = self.all(code).map(Group::real);
        let ys = self.all(code + 10).map(Group::real);
        xs.zip(ys).map(|(x, y)| Ok((x?, y?))).collect()
    }

    fn normal(&self) -> Result<[f64; 3], DrawingError> {
        let n = [self.real(210, 0.0)?, self.real(220, 0.0)?, self.real(230, 1.0)?];
        let length = math::hypot(math::hypot(n[0], n[1]), n[2]);
        Ok(if length > 0.0 {
            n.map(|x| x / length)
        } else {
            [0.0, 0.0, 1.0]
        })
    }

    /// From the plane of the entity to the drawing, seen from above, by the "arbitrary axis" rule of the format.
    fn plane(&self, elevation: f64) -> Result<Affine, DrawingError> {
        let n = self.normal()?;
        if n[0] == 0.0 && n[1] == 0.0 && n[2] > 0.0 {
            return Ok(Affine::IDENTITY);
        }
        let near = n[0].abs() < 1.0 / 64.0 && n[1].abs() < 1.0 / 64.0;
        let up = if near { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let x = cross(up, n);
        let length = math::hypot(math::hypot(x[0], x[1]), x[2]);
        let x = x.map(|v| v / length);
        let y = cross(n, x);
        Ok(Affine::new(
            x[0],
            x[1],
            y[0],
            y[1],
            elevation * n[0],
            elevation * n[1],
        ))
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn lines(paths: Vec<Path>) -> Kind {
    Kind::Mark {
        paths,
        fill: None,
        width: None,
    }
}

fn entity(
    kind: &str,
    raw: &Raw<'_>,
    vertices: &[Raw<'_>],
    notes: &mut Notes,
) -> Result<Vec<Kind>, DrawingError> {
    let one = |path: Path| Ok(vec![lines(vec![path])]);
    match kind {
        "LINE" => {
            let points = [raw.flat(10)?, raw.flat(11)?];
            Ok(Path::lines(&points, false)
                .map(|p| lines(vec![p]))
                .into_iter()
                .collect())
        }
        "CIRCLE" | "ARC" => {
            let [x, y, z] = raw.point(10)?;
            let (from, sweep) = if kind == "ARC" {
                let (from, to) = (raw.real(50, 0.0)?, raw.real(51, 360.0)?);
                (from, turn(to - from, 360.0))
            } else {
                (0.0, 360.0)
            };
            let arc = Ellipse::circle((x, y), raw.real(40, 0.0)?.abs(), from, sweep);
            one(Path::ellipse(arc).map(&raw.plane(z)?))
        }
        "ELLIPSE" => {
            let (center, major, normal) = (raw.flat(10)?, raw.point(11)?, raw.normal()?);
            let ratio = raw.real(40, 1.0)?;
            let minor = cross(normal, major).map(|v| v * ratio);
            let (from, to) = (raw.real(41, 0.0)?, raw.real(42, TAU)?);
            one(Path::ellipse(Ellipse {
                center,
                u: (major[0], major[1]),
                v: (minor[0], minor[1]),
                from,
                sweep: turn(to - from, TAU),
            }))
        }
        "LWPOLYLINE" => {
            let mut points: Vec<Vertex> = Vec::new();
            for group in &raw.0 {
                match (group.code, points.last_mut()) {
                    (10, _) => points.push(Vertex {
                        at: (group.real()?, 0.0),
                        ..Vertex::default()
                    }),
                    (20, Some(v)) => v.at.1 = group.real()?,
                    (40, Some(v)) => v.widths.0 = group.real()?,
                    (41, Some(v)) => v.widths.1 = group.real()?,
                    (42, Some(v)) => v.bulge = group.real()?,
                    _ => {}
                }
            }
            let width = raw.real(43, 0.0)?;
            if width != 0.0 {
                points.iter_mut().for_each(|v| v.widths = (width, width));
            }
            let plane = raw.plane(raw.real(38, 0.0)?)?;
            Ok(polyline(&points, raw.int(70, 0)? & 1 != 0, &plane, notes))
        }
        "POLYLINE" => {
            let flags = raw.int(70, 0)?;
            if flags & (16 | 64) != 0 {
                notes.add("meshes are left out");
                return Ok(Vec::new());
            }
            let widths = (raw.real(40, 0.0)?, raw.real(41, 0.0)?);
            let mut points = Vec::with_capacity(vertices.len());
            for vertex in vertices {
                // The control points of a curve that is there as vertices too.
                if vertex.int(70, 0)? & 16 != 0 {
                    continue;
                }
                points.push(Vertex {
                    at: vertex.flat(10)?,
                    bulge: vertex.real(42, 0.0)?,
                    widths: (vertex.real(40, widths.0)?, vertex.real(41, widths.1)?),
                });
            }
            let plane = if flags & 8 != 0 {
                Affine::IDENTITY
            } else {
                raw.plane(raw.real(30, 0.0)?)?
            };
            Ok(polyline(&points, flags & 1 != 0, &plane, notes))
        }
        "SPLINE" => match spline(raw)? {
            Some(path) => one(path),
            None => {
                notes.add("splines with wrong numbers are left out");
                Ok(Vec::new())
            }
        },
        "SOLID" | "TRACE" | "3DFACE" => {
            let third = raw.flat(12)?;
            let fourth = if raw.all(13).next().is_some() {
                raw.flat(13)?
            } else {
                third
            };
            let (a, b) = (raw.flat(10)?, raw.flat(11)?);
            // The corners of a solid run in the shape of a Z.
            let (corners, fill, plane) = if kind == "3DFACE" {
                ([a, b, third, fourth], None, Affine::IDENTITY)
            } else {
                let [_, _, z] = raw.point(10)?;
                ([a, b, fourth, third], Some(FillRule::NonZero), raw.plane(z)?)
            };
            let path = Path::lines(&corners, true).map(|p| p.map(&plane));
            Ok(vec![Kind::Mark {
                paths: path.into_iter().collect(),
                fill,
                width: None,
            }])
        }
        "HATCH" => hatch(raw, notes),
        "INSERT" => {
            let [x, y, z] = raw.point(10)?;
            let count = |code| Ok::<_, DrawingError>(raw.int(code, 1)?.clamp(1, 1 << 20) as u32);
            let place = Affine::rotate_degrees(raw.real(50, 0.0)?)
                .then(&Affine::translate(x, y))
                .then(&raw.plane(z)?);
            if !vertices.is_empty() {
                notes.left_out("texts are left out");
            }
            Ok(vec![Kind::Insert(Insert {
                block: raw.text(2).unwrap_or("").to_owned(),
                scale: (raw.real(41, 1.0)?, raw.real(42, 1.0)?),
                columns: count(70)?,
                rows: count(71)?,
                spacing: (raw.real(44, 0.0)?, raw.real(45, 0.0)?),
                place,
            })])
        }
        "VIEWPORT" | "POINT" | "SEQEND" | "ATTDEF" => Ok(Vec::new()),
        "TEXT" | "MTEXT" | "ATTRIB" => {
            notes.left_out("texts are left out");
            Ok(Vec::new())
        }
        "DIMENSION" | "LEADER" | "MULTILEADER" | "TOLERANCE" => {
            notes.left_out("dimensions are left out");
            Ok(Vec::new())
        }
        other => {
            let name: String = other.chars().take(32).collect();
            notes.add(format!("{name} is left out"));
            Ok(Vec::new())
        }
    }
}

/// An angle counter-clockwise, more than nothing and at most a whole turn.
fn turn(angle: f64, whole: f64) -> f64 {
    let rest = angle - whole * (angle / whole).floor();
    if rest <= whole * 1e-12 { whole } else { rest }
}

#[derive(Clone, Copy, Debug, Default)]
struct Vertex {
    at: Xy,
    /// The tangent of a quarter of the angle of the arc to the next vertex, positive counter-clockwise.
    bulge: f64,
    widths: (f64, f64),
}

fn polyline(points: &[Vertex], closed: bool, plane: &Affine, notes: &mut Notes) -> Vec<Kind> {
    let Some(path) = bulged(points, closed) else {
        return Vec::new();
    };
    let widths: Vec<f64> = points.iter().flat_map(|v| [v.widths.0, v.widths.1]).collect();
    let (least, most) = widths.iter().fold((f64::INFINITY, 0.0), |(a, b): (f64, f64), w| {
        (a.min(*w), b.max(*w))
    });
    let width = (most > 0.0).then(|| {
        if most - least > 1e-9 * most {
            notes.add("polylines that change their width have the largest one everywhere");
        }
        most
    });
    vec![Kind::Mark {
        paths: vec![path.map(plane)],
        fill: None,
        width,
    }]
}

fn bulged(points: &[Vertex], closed: bool) -> Option<Path> {
    let first = points.first()?;
    let next = points.iter().skip(1).chain(closed.then_some(first));
    let steps = points
        .iter()
        .zip(next)
        .map(|(from, to)| bulge(from.at, to.at, from.bulge));
    let path = Path {
        start: first.at,
        steps: steps.collect(),
        closed,
    };
    (!path.steps.is_empty()).then_some(path)
}

fn bulge(from: Xy, to: Xy, bulge: f64) -> Step {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if bulge.abs() < 1e-12 || (dx == 0.0 && dy == 0.0) {
        return Step::Line(to);
    }
    // The centre lies on the left of the middle of the chord by this part of the chord.
    let away = (1.0 - bulge * bulge) / (4.0 * bulge);
    let center = (
        (from.0 + to.0) / 2.0 - dy * away,
        (from.1 + to.1) / 2.0 + dx * away,
    );
    let u = (from.0 - center.0, from.1 - center.1);
    let arc = Ellipse {
        center,
        u,
        v: (-u.1, u.0),
        from: 0.0,
        sweep: 4.0 * math::atan(bulge),
    };
    Step::Arc(arc, to)
}

fn spline(raw: &Raw<'_>) -> Result<Option<Path>, DrawingError> {
    let control = raw.points(10)?;
    if control.is_empty() {
        return Ok(through(&raw.points(11)?));
    }
    let reals = |code| raw.all(code).map(Group::real).collect::<Result<Vec<_>, _>>();
    let degree = usize::try_from(raw.int(71, 3)?).unwrap_or(0);
    let nurbs = Nurbs::new(degree, reals(40)?, control, reals(41)?);
    Ok(nurbs.map(|nurbs| {
        on_its_own(
            Step::spline(nurbs.clone()),
            nurbs.start(),
            raw.int(70, 0).unwrap_or(0) & 1 != 0,
        )
    }))
}

fn on_its_own(step: Step, start: Xy, closed: bool) -> Path {
    Path {
        start,
        steps: vec![step],
        closed,
    }
}

/// The natural cubic spline through points, over the distances between them.
fn through(points: &[Xy]) -> Option<Path> {
    let mut points = points.to_vec();
    points.dedup_by(|a, b| math::hypot(a.0 - b.0, a.1 - b.1) == 0.0);
    let n = points.len();
    if n < 3 {
        return (n == 2).then(|| Path::lines(&points, false)).flatten();
    }
    let h: Vec<f64> = points
        .windows(2)
        .map(|w| math::hypot(w[1].0 - w[0].0, w[1].1 - w[0].1))
        .collect();
    let bends = |of: fn(&Xy) -> f64| {
        let y: Vec<f64> = points.iter().map(of).collect();
        let (mut bend, mut above) = (vec![0.0; n], vec![0.0; n]);
        for i in 1..n - 1 {
            let slope = (y[i + 1] - y[i]) / h[i] - (y[i] - y[i - 1]) / h[i - 1];
            let pivot = 2.0 * (h[i - 1] + h[i]) - h[i - 1] * above[i - 1];
            above[i] = h[i] / pivot;
            bend[i] = (6.0 * slope - h[i - 1] * bend[i - 1]) / pivot;
        }
        for i in (1..n - 1).rev() {
            bend[i] -= above[i] * bend[i + 1];
        }
        bend
    };
    let (bx, by) = (bends(|p| p.0), bends(|p| p.1));
    let steps = (0..n - 1).map(|i| {
        let (a, b, h) = (points[i], points[i + 1], h[i]);
        // The slopes at both ends of the piece give its Bézier points.
        let one = |a: f64, b: f64, c: f64, d: f64| {
            let first = (b - a) / h - h * (2.0 * c + d) / 6.0;
            let last = (b - a) / h + h * (c + 2.0 * d) / 6.0;
            (a + first * h / 3.0, b - last * h / 3.0)
        };
        let (x1, x2) = one(a.0, b.0, bx[i], bx[i + 1]);
        let (y1, y2) = one(a.1, b.1, by[i], by[i + 1]);
        Step::Cubic((x1, y1), (x2, y2), b)
    });
    Some(Path {
        start: points[0],
        steps: steps.collect(),
        closed: false,
    })
}

// ---- hatches ---------------------------------------------------------------------------------------------------------

/// The boundary of a hatch is a list whose codes mean something by their order.
struct Boundary<'r, 'a> {
    groups: core::slice::Iter<'r, Group<'a>>,
}

impl Boundary<'_, '_> {
    /// The next group, which has to have this code; `None` where the file says something else.
    fn next(&mut self, code: i32) -> Result<Option<f64>, DrawingError> {
        let mut ahead = self.groups.clone();
        match ahead.next() {
            Some(group) if group.code == code => {
                self.groups = ahead;
                group.real().map(Some)
            }
            _ => Ok(None),
        }
    }

    fn real(&mut self, code: i32) -> Result<f64, DrawingError> {
        let broken = || super::super::unreadable("the boundary of a hatch is broken");
        self.next(code)?.ok_or_else(broken)
    }

    fn point(&mut self, code: i32) -> Result<Xy, DrawingError> {
        Ok((self.real(code)?, self.real(code + 10)?))
    }

    fn count(&mut self, code: i32) -> Result<usize, DrawingError> {
        Ok(self.real(code)?.clamp(0.0, 1e7) as usize)
    }
}

fn hatch(raw: &Raw<'_>, notes: &mut Notes) -> Result<Vec<Kind>, DrawingError> {
    if raw.int(70, 0)? != 1 {
        notes.add("hatches with a pattern are left out");
        return Ok(Vec::new());
    }
    let [_, _, z] = raw.point(10)?;
    let plane = raw.plane(z)?;
    let Some(from) = raw.0.iter().position(|g| g.code == 91) else {
        return Ok(Vec::new());
    };
    let mut b = Boundary {
        groups: raw.0[from..].iter(),
    };
    let mut paths = Vec::new();
    for _ in 0..b.count(91)? {
        let flags = b.count(92)?;
        let path = if flags & 2 != 0 {
            let bulges = b.count(72)? != 0;
            b.count(73)?;
            let mut points = Vec::new();
            for _ in 0..b.count(93)? {
                points.push(Vertex {
                    at: b.point(10)?,
                    bulge: if bulges { b.next(42)?.unwrap_or(0.0) } else { 0.0 },
                    ..Vertex::default()
                });
            }
            bulged(&points, true)
        } else {
            edges(&mut b)?
        };
        paths.extend(path.map(|p| p.map(&plane)));
        // The objects the boundary was made from.
        if let Some(n) = b.next(97)? {
            for _ in 0..n.clamp(0.0, 1e7) as usize {
                if b.groups.clone().next().is_none_or(|g| g.code != 330) {
                    break;
                }
                b.groups.next();
            }
        }
    }
    Ok(vec![Kind::Mark {
        paths,
        fill: Some(FillRule::EvenOdd),
        width: None,
    }])
}

fn edges(b: &mut Boundary<'_, '_>) -> Result<Option<Path>, DrawingError> {
    let mut path: Option<Path> = None;
    for _ in 0..b.count(93)? {
        let (start, step) = match b.count(72)? {
            1 => (b.point(10)?, Step::Line(b.point(11)?)),
            kind @ (2 | 3) => {
                let center = b.point(10)?;
                let (u, v) = if kind == 2 {
                    let radius = b.real(40)?;
                    ((radius, 0.0), (0.0, radius))
                } else {
                    let (u, ratio) = (b.point(11)?, b.real(40)?);
                    (u, (-u.1 * ratio, u.0 * ratio))
                };
                let (from, to) = (b.real(50)?, b.real(51)?);
                let ccw = b.count(73)? != 0;
                let sweep = turn(to - from, 360.0) * (PI / 180.0);
                let from = from * (PI / 180.0);
                // Angles of a clockwise edge are measured clockwise.
                let (from, sweep) = if ccw { (from, sweep) } else { (-from, -sweep) };
                let arc = Ellipse {
                    center,
                    u,
                    v,
                    from,
                    sweep,
                };
                (arc.start(), Step::arc(arc))
            }
            4 => {
                let degree = b.count(94)?;
                let rational = b.count(73)? != 0;
                b.count(74)?;
                let (knots, points) = (b.count(95)?, b.count(96)?);
                let knots = (0..knots).map(|_| b.real(40)).collect::<Result<Vec<_>, _>>()?;
                let (mut control, mut weights) = (Vec::new(), Vec::new());
                for _ in 0..points {
                    control.push(b.point(10)?);
                    if rational {
                        weights.push(b.next(42)?.unwrap_or(1.0));
                    }
                }
                if let Some(n) = b.next(97)? {
                    for _ in 0..n.clamp(0.0, 1e7) as usize {
                        b.point(11)?;
                    }
                    if b.next(12)?.is_some() {
                        b.real(22)?;
                        b.point(13)?;
                    }
                }
                match Nurbs::new(degree, knots, control, weights) {
                    Some(nurbs) => (nurbs.start(), Step::spline(nurbs)),
                    None => return Err(super::super::unreadable("the boundary of a hatch is broken")),
                }
            }
            _ => return Err(super::super::unreadable("the boundary of a hatch is broken")),
        };
        path.get_or_insert(Path {
            start,
            steps: Vec::new(),
            closed: true,
        })
        .steps
        .push(step);
    }
    Ok(path)
}
