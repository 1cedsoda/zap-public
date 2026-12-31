//! Aperture macros (`%AM`): shapes composed of primitives whose modifiers are arithmetic over the parameters of
//! the aperture that uses them.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm, Point2, Vec2, math};
use zap_geom::poly::{ArcFit, Cap, Join, Shape, StrokeStyle, circle_points, stroke};

use super::{TOLERANCE, Unit};

/// A macro as written: its blocks without the terminating `*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Macro {
    blocks: Vec<String>,
}

impl Macro {
    pub(super) fn new(blocks: &[&str]) -> Macro {
        Macro {
            blocks: blocks.iter().map(|b| b.trim().to_owned()).collect(),
        }
    }

    /// The shape around the origin with the aperture's parameters `$1`, `$2`, ..; `None` for one that cannot
    /// be read.
    pub(super) fn shape(&self, parameters: &[f64], unit: Unit) -> Option<Shape> {
        let mut variables: BTreeMap<u32, f64> = (1..).zip(parameters.iter().copied()).collect();
        let mut shape = Shape::empty();
        for block in &self.blocks {
            if block.is_empty() || block.starts_with('0') {
                continue;
            }
            if let Some(rest) = block.strip_prefix('$') {
                let (name, expression) = rest.split_once('=')?;
                let value = evaluate(expression, &variables)?;
                variables.insert(name.trim().parse().ok()?, value);
                continue;
            }
            let mut parts = block.split(',');
            let code: u32 = parts.next()?.trim().parse().ok()?;
            let m: Vec<f64> = parts.map(|p| evaluate(p, &variables)).collect::<Option<_>>()?;
            let (exposed, primitive) = primitive(code, &m, unit)?;
            shape = if exposed {
                shape.union(&primitive)
            } else {
                shape.difference(&primitive)
            };
        }
        Some(shape)
    }
}

/// The primitive `code` with the modifiers `m`, and whether it adds or clears.
fn primitive(code: u32, m: &[f64], unit: Unit) -> Option<(bool, Shape)> {
    let at = |i: usize| m.get(i).copied();
    let len = |i: usize| unit.float(at(i)?);
    let point = |x: usize, y: usize| Some(Point2::new(len(x)?, len(y)?));
    let exposed = || Some(at(0)? > 0.5);
    let ring = |points: &[Point2], rotation: usize| {
        let turn = angle(at(rotation).unwrap_or(0.0))?;
        let points: Vec<Point2> = points.iter().map(|p| turned(*p, turn)).collect::<Option<_>>()?;
        Shape::polygon(&points).ok()
    };
    Some(match code {
        1 => (exposed()?, ring(&circle(point(2, 3)?, len(1)?)?, 4)?),
        2 | 20 => {
            let style = StrokeStyle {
                width: len(1)?,
                cap: Cap::Butt,
                join: Join::Bevel,
            };
            let turn = angle(at(6).unwrap_or(0.0))?;
            let ends = [turned(point(2, 3)?, turn)?, turned(point(4, 5)?, turn)?];
            // A line without length covers nothing (a rounded rectangle whose corners meet).
            let line = if ends[0] == ends[1] || style.width.0 <= 0 {
                Shape::empty()
            } else {
                stroke(&ends, style, TOLERANCE).ok()?
            };
            (exposed()?, line)
        }
        21 | 22 => {
            let (w, h, p) = (len(1)?, len(2)?, point(3, 4)?);
            // 21 states the center, the older 22 the lower left corner.
            let (x0, y0) = if code == 21 {
                (p.x.0 - w.0 / 2, p.y.0 - h.0 / 2)
            } else {
                (p.x.0, p.y.0)
            };
            let corner = |x: i64, y: i64| Point2::new(Nm(x), Nm(y));
            let corners = [
                corner(x0, y0),
                corner(x0 + w.0, y0),
                corner(x0 + w.0, y0 + h.0),
                corner(x0, y0 + h.0),
            ];
            (exposed()?, ring(&corners, 5)?)
        }
        4 => {
            let n = count(at(1)?)?;
            let points: Vec<Point2> = (0..=n)
                .map(|i| point(2 + 2 * i, 3 + 2 * i))
                .collect::<Option<_>>()?;
            (exposed()?, ring(&points, 2 + 2 * (n + 1))?)
        }
        5 => {
            let points = regular(count(at(1)?)?, point(2, 3)?, len(4)?, 0.0)?;
            (exposed()?, ring(&points, 5)?)
        }
        7 => {
            let center = point(0, 1)?;
            let (outer, inner, gap) = (len(2)?, len(3)?, len(4)?);
            let mut shape = Shape::polygon(&circle(center, outer)?).ok()?;
            if inner.0 > 0 {
                shape = shape.difference(&Shape::polygon(&circle(center, inner)?).ok()?);
            }
            for (w, h) in [(gap.0, outer.0), (outer.0, gap.0)] {
                let low = Point2::new(Nm(center.x.0 - w / 2), Nm(center.y.0 - h / 2));
                let high = Point2::new(Nm(center.x.0 + w / 2), Nm(center.y.0 + h / 2));
                if gap.0 > 0 {
                    shape = shape.difference(&Shape::rect(low, high).ok()?);
                }
            }
            (
                true,
                mapped(&shape, &|p| turned(p, angle(at(5).unwrap_or(0.0))?))?,
            )
        }
        _ => return None,
    })
}

/// A disk of `diameter`; empty rings (a zero diameter) are drawn as nothing.
fn circle(center: Point2, diameter: Nm) -> Option<Vec<Point2>> {
    if diameter.0 < 2 {
        return Some(vec![center; 3]);
    }
    circle_points(center, Nm(diameter.0 / 2), TOLERANCE, ArcFit::Inscribed).ok()
}

/// The corners of a regular polygon in a circle of `diameter`, the first one at `rotation` degrees.
pub(super) fn regular(n: usize, center: Point2, diameter: Nm, rotation: f64) -> Option<Vec<Point2>> {
    if !(3..=360).contains(&n) {
        return None;
    }
    let radius = diameter.0 as f64 / 2.0;
    (0..n)
        .map(|i| {
            let a = (rotation / 180.0 + 2.0 * i as f64 / n as f64) * std::f64::consts::PI;
            let offset = |v: f64| zap_base::num::round::round_f64_to_i64(v * radius).map(Nm);
            center.checked_add(Vec2::new(offset(math::cos(a))?, offset(math::sin(a))?))
        })
        .collect()
}

/// `shape` with every point moved by `f` (a similarity, so rings stay rings).
pub(super) fn mapped(shape: &Shape, f: &dyn Fn(Point2) -> Option<Point2>) -> Option<Shape> {
    let rings: Vec<Vec<Point2>> = shape
        .rings()
        .map(|r| r.points().iter().map(|p| f(*p)).collect())
        .collect::<Option<_>>()?;
    Shape::from_contours(&rings).ok()
}

pub(super) fn turned(p: Point2, turn: Angle) -> Option<Point2> {
    let v = Vec2::new(p.x, p.y).rotate(turn)?;
    Some(Point2::new(v.x, v.y))
}

pub(super) fn angle(degrees: f64) -> Option<Angle> {
    zap_base::num::round::round_f64_to_i64(degrees * 1e6).map(Angle)
}

fn count(value: f64) -> Option<usize> {
    let n = zap_base::num::round::round_f64_to_i64(value)?;
    usize::try_from(n).ok().filter(|n| *n <= 5_000)
}

/// Arithmetic of macros: `+ - x X /`, parentheses, numbers and `$n` (0 when unset).
fn evaluate(text: &str, variables: &BTreeMap<u32, f64>) -> Option<f64> {
    let mut parser = Expression {
        rest: text.trim(),
        variables,
        depth: 0,
    };
    let value = parser.sum()?;
    (parser.rest.is_empty() && value.is_finite()).then_some(value)
}

struct Expression<'a> {
    rest: &'a str,
    variables: &'a BTreeMap<u32, f64>,
    depth: u32,
}

impl Expression<'_> {
    fn eat(&mut self, any: &[char]) -> Option<char> {
        self.rest = self.rest.trim_start();
        let c = self.rest.chars().next().filter(|c| any.contains(c))?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        while let Some(op) = self.eat(&['+', '-']) {
            let right = self.product()?;
            value = if op == '+' { value + right } else { value - right };
        }
        self.rest = self.rest.trim_start();
        Some(value)
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.atom()?;
        while let Some(op) = self.eat(&['x', 'X', '/']) {
            let right = self.atom()?;
            value = if op == '/' { value / right } else { value * right };
        }
        Some(value)
    }

    fn atom(&mut self) -> Option<f64> {
        // Deeper than any real macro: a guard against a stack overflow on hostile input.
        self.depth += 1;
        if self.depth > 200 {
            return None;
        }
        let value = if let Some(sign) = self.eat(&['+', '-']) {
            let v = self.atom()?;
            if sign == '-' { -v } else { v }
        } else if self.eat(&['(']).is_some() {
            let v = self.sum()?;
            self.eat(&[')'])?;
            v
        } else if self.eat(&['$']).is_some() {
            let name: u32 = self.take(|c| c.is_ascii_digit()).parse().ok()?;
            self.variables.get(&name).copied().unwrap_or(0.0)
        } else {
            self.take(|c| c.is_ascii_digit() || c == '.').parse().ok()?
        };
        self.depth -= 1;
        Some(value)
    }

    fn take(&mut self, keep: impl Fn(char) -> bool) -> &str {
        let end = self.rest.find(|c| !keep(c)).unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }
}
