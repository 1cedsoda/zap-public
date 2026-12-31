//! Sketches (spec section 13.2): shapes by name and relations between them, solved with least change by
//! [`crate::solve`]. This module turns values into entities of the solver and the solved entities back into values. A
//! shape that did not move stays the value that was written.

use zap_base::abi::Segment;
use zap_base::diag::{Code, Diagnostic, FileId, Severity, Span};
use zap_base::num::{Angle, Bound, Decimal, Limits, Nm, Point2, Vec2, math};

use super::outline::{Piece, delta, gap};
use super::{Axis, Curve, GeomError, Motion, Region, Turn};
use crate::sketch::{
    self as model, AnchorRole, AnchorValue, Constraint, ConstraintKind as K, Dir, EdgePart, EdgeSel,
    Entity as Shape, Pattern, Ref, Resolved, Sketch, Target,
};
use crate::solve::{Soft, Solution, SolveOptions, codes, solve};

/// An entity as written, and as solved.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Entity {
    Point(Point2),
    Curve(Curve),
    Region(Region),
}

/// What a relation is about.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Written {
    /// An entity of the sketch by its position, and the members named after it: `edge.start`.
    Entity(usize, Vec<String>),
    /// A shape that stays where it is.
    Constant(Entity),
}

/// A relation as `std::relations` states it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Relation {
    /// The name of its function.
    pub kind: String,
    pub subjects: Vec<Written>,
    /// Where the value has to lie, in coherent units (metres, degrees).
    pub bounds: Option<Limits>,
    /// The area of `inside` and `outside`.
    pub area: Option<Written>,
    pub axis: Option<Axis>,
    /// `row`, `column`, `circle` or `grid`.
    pub arrangement: Option<String>,
    /// In metres.
    pub pitch: Option<Bound>,
    /// An option that has no meaning in a sketch, by its name.
    pub foreign: Option<String>,
}

/// A sketch as written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Problem {
    pub entities: Vec<(String, Entity)>,
    pub relations: Vec<Relation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Trouble {
    pub code: Code,
    pub message: String,
    pub hint: Option<String>,
    /// The relation at fault; of a conflict the last one of the smallest set. `None` where no relation is.
    pub relation: Option<usize>,
    /// The other relations of the conflict.
    pub others: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SolvedSketch {
    /// In the order they are written.
    pub entities: Vec<(String, Entity)>,
    /// What the next solve starts from.
    pub solution: Solution,
    pub troubles: Vec<Trouble>,
}

/// Moves the entities as little as possible until the relations hold: from `start`, an earlier solution, else from where
/// they are written. Where relations contradict each other the entities they join stay where they start.
pub fn solve_sketch(problem: &Problem, start: Option<&Solution>) -> SolvedSketch {
    let mut build = Build::new(problem);
    for (i, relation) in problem.relations.iter().enumerate() {
        build.at = i;
        if let Err(why) = build.relation(relation) {
            build.troubles.push(Trouble {
                code: codes::UNSUPPORTED,
                message: format!("the sketch solver cannot keep `{}`: {why}", relation.kind),
                hint: None,
                relation: Some(i),
                others: Vec::new(),
            });
        }
    }
    let Build {
        sketch,
        mut troubles,
        soft,
        ..
    } = build;
    for d in sketch.validate() {
        troubles.extend(trouble(&d, codes::UNSUPPORTED));
    }
    let options = SolveOptions {
        report_dof: false,
        soft,
        ..SolveOptions::default()
    };
    let written = Solution::from_sketch(&sketch);
    let solved = solve(&sketch, start.unwrap_or(&written), &options);
    // What rows cannot express is left out; the validation above may have said so already.
    let wrong = |d: &&Diagnostic| d.severity == Severity::Error || d.code == codes::UNSUPPORTED;
    for d in solved.diagnostics.iter().filter(wrong) {
        if let Some(t) = trouble(d, d.code)
            && !troubles
                .iter()
                .any(|o| o.code == t.code && o.relation == t.relation)
        {
            troubles.push(t);
        }
    }
    let mut entities = Vec::with_capacity(problem.entities.len());
    for (name, entity) in &problem.entities {
        let moved = solved
            .solution
            .get(name)
            .filter(|now| sketch.get(name).is_some_and(|then| then.entity != **now));
        let entity = match moved.map(|now| back(now, entity)) {
            None => entity.clone(),
            Some(Ok(entity)) => entity,
            Some(Err(error)) => {
                troubles.push(Trouble {
                    code: codes::INVALID_RESULT,
                    message: format!("the solved `{name}` is no shape: {}", error.description()),
                    hint: None,
                    relation: None,
                    others: Vec::new(),
                });
                entity.clone()
            }
        };
        entities.push((name.clone(), entity));
    }
    let mut solution = solved.solution;
    solution
        .entities
        .retain(|name, _| problem.entities.iter().any(|(n, _)| n == name));
    SolvedSketch {
        entities,
        solution,
        troubles,
    }
}

/// The solver reports places; a relation's place is its number.
fn place(relation: usize) -> Span {
    let at = u32::try_from(relation).unwrap_or(u32::MAX);
    Span {
        file: FileId(0),
        start: at,
        end: at,
    }
}

fn number(span: Span) -> Option<usize> {
    (span.file == FileId(0)).then_some(span.start as usize)
}

fn trouble(d: &Diagnostic, code: Code) -> Option<Trouble> {
    let mut all: Vec<usize> = number(d.span).into_iter().collect();
    all.extend(d.labels.iter().filter_map(|l| number(l.span)));
    all.sort_unstable();
    all.dedup();
    let relation = all.pop();
    Some(Trouble {
        code,
        message: d.message.clone(),
        hint: d.hints.first().cloned(),
        relation,
        others: all,
    })
}

type Why = String;

struct Build<'p> {
    problem: &'p Problem,
    sketch: Sketch,
    /// Whether the solver's entity runs against the written curve.
    reversed: Vec<bool>,
    /// Shapes the solver has no entity for.
    missing: Vec<bool>,
    soft: Vec<Soft>,
    troubles: Vec<Trouble>,
    constants: usize,
    /// The relation at hand.
    at: usize,
}

impl<'p> Build<'p> {
    fn new(problem: &'p Problem) -> Build<'p> {
        let mut build = Build {
            problem,
            sketch: Sketch::new(),
            reversed: Vec::new(),
            missing: Vec::new(),
            soft: Vec::new(),
            troubles: Vec::new(),
            constants: 0,
            at: 0,
        };
        for (name, entity) in &problem.entities {
            let (shape, reversed) = shape(entity);
            let known = shape.is_some_and(|s| {
                let ring =
                    matches!(entity, Entity::Curve(c) if c.is_closed()) && matches!(s, Shape::Polyline(_));
                let added = build.sketch.add(name, s, Span::DETACHED).is_ok();
                if added && ring {
                    let end = |role| Ref::anchor(name.as_str(), role);
                    let kind = K::Coincident(end(AnchorRole::Start), end(AnchorRole::End));
                    build.sketch.constrain(Constraint::detached(kind));
                }
                added
            });
            build.reversed.push(reversed);
            build.missing.push(!known);
        }
        build
    }

    fn add(&mut self, kind: K, relation: &Relation) {
        self.sketch
            .constrain(Constraint::new(kind, place(self.at)).labelled(relation.kind.as_str()));
    }

    /// A shape that no relation moves.
    fn constant(&mut self, entity: &Entity) -> Result<Ref, Why> {
        if let Entity::Point(p) = entity {
            return Ok(Ref::point(*p));
        }
        let Some(shape) = shape(entity).0 else {
            return Err("it has no form for this shape".to_owned());
        };
        // No name of the language looks like this.
        let name = format!("[{}]", self.constants);
        self.constants += 1;
        let failed = |_| "a shape is not well formed".to_owned();
        self.sketch
            .add_construction(name.as_str(), shape, Span::DETACHED)
            .map_err(failed)?;
        let fixed = K::Fixed(Ref::entity(name.as_str()));
        self.sketch.constrain(Constraint::detached(fixed));
        Ok(Ref::entity(name))
    }

    fn reference(&mut self, written: &Written) -> Result<Ref, Why> {
        let (at, members) = match written {
            Written::Constant(entity) => return self.constant(entity),
            Written::Entity(at, members) => (*at, members),
        };
        let Some((name, entity)) = self.problem.entities.get(at) else {
            return Err("there is no such entity".to_owned());
        };
        if self.missing.get(at).copied().unwrap_or(true) {
            return Err(format!("it has no form for the shape of `{name}`"));
        }
        let reversed = self.reversed.get(at).copied().unwrap_or(false);
        let names: Vec<&str> = members.iter().map(String::as_str).collect();
        let round = matches!(self.sketch.get(name).map(|e| &e.entity), Some(Shape::Circle(_)));
        let end = |start: bool| {
            if start != reversed {
                AnchorRole::Start
            } else {
                AnchorRole::End
            }
        };
        let role = match names.as_slice() {
            [] => return Ok(Ref::entity(name.as_str())),
            // The solver's circle starts to the right.
            ["start" | "end"] if round => match entity {
                Entity::Curve(c) => AnchorRole::AtAngle(angle_of(c)),
                _ => return Err("an area has no ends".to_owned()),
            },
            ["start"] => end(true),
            ["end"] => end(false),
            ["center"] => AnchorRole::Center,
            ["centroid"] => AnchorRole::Centroid,
            [edge, rest @ ..] => {
                let edge = match *edge {
                    "left" => EdgeSel::Left,
                    "right" => EdgeSel::Right,
                    "top" => EdgeSel::Top,
                    "bottom" => EdgeSel::Bottom,
                    other => return Err(format!("`{other}` is nothing it can hold on to")),
                };
                let part = match rest {
                    [] => None,
                    ["start"] => Some(EdgePart::Start),
                    ["end"] => Some(EdgePart::End),
                    _ => return Err("it is nothing it can hold on to".to_owned()),
                };
                AnchorRole::Edge(edge, part)
            }
        };
        Ok(Ref::anchor(name.as_str(), role))
    }

    fn resolved(&self, r: &Ref) -> Option<Resolved> {
        self.sketch.resolve(r).ok()
    }

    /// A point of a subject: itself, or the origin of a shape.
    fn anchor(&self, r: Ref) -> Ref {
        match (&r, self.resolved(&r)) {
            (Ref::Entity(name), Some(Resolved::Entity(e))) if !matches!(e, Shape::Point(_)) => {
                Ref::anchor(name.as_str(), AnchorRole::Origin)
            }
            _ => r,
        }
    }

    fn direction(&self, r: &Ref) -> Option<Dir> {
        match self.resolved(r)? {
            Resolved::Value(AnchorValue::Dir(d)) => Some(d),
            Resolved::Value(AnchorValue::Line(l)) | Resolved::Entity(Shape::Line(l)) => Some(l.dir),
            Resolved::Value(AnchorValue::Segment(s)) | Resolved::Entity(Shape::Segment(s)) => s.dir(),
            _ => None,
        }
    }

    fn relation(&mut self, r: &Relation) -> Result<(), Why> {
        if let Some(option) = &r.foreign {
            return Err(format!("`{option}` has no meaning in a sketch"));
        }
        let mut refs = Vec::with_capacity(r.subjects.len());
        for subject in &r.subjects {
            refs.push(self.reference(subject)?);
        }
        let mut one = refs.clone().into_iter();
        let mut next = || one.next().ok_or_else(|| "a subject is missing".to_owned());
        match r.kind.as_str() {
            "dist" => {
                let (a, b) = (next()?, next()?);
                for value in lengths(r, true)? {
                    let (a, b) = (a.clone(), b.clone());
                    self.add(K::Dist { a, b, value }, r);
                }
            }
            "dist_x" | "dist_y" => {
                let (a, b) = (self.anchor(next()?), self.anchor(next()?));
                for value in lengths(r, false)? {
                    let (a, b) = (a.clone(), b.clone());
                    let kind = if r.kind == "dist_x" {
                        K::DistX { a, b, value }
                    } else {
                        K::DistY { a, b, value }
                    };
                    self.add(kind, r);
                }
            }
            "near" | "apart" | "clearance" => {
                let (a, b) = (next()?, next()?);
                for value in lengths(r, true)? {
                    let (a, b) = (a.clone(), b.clone());
                    self.add(K::Clearance { a, b, value }, r);
                }
                if r.kind == "near" {
                    let value = Target::AtMost(Nm::ZERO);
                    self.soft.push(Soft {
                        kind: K::Dist { a, b, value },
                        weight: 1,
                    });
                }
            }
            "parallel" => self.add(K::Parallel(next()?, next()?), r),
            "perpendicular" => self.add(K::Perpendicular(next()?, next()?), r),
            "collinear" => self.add(K::Collinear(next()?, next()?), r),
            "tangent" => self.add(K::Tangent(next()?, next()?), r),
            "horizontal" | "vertical" => self.level(next()?, r),
            "angle" => {
                let (a, b) = (next()?, next()?);
                self.angle(a, b, r)?;
            }
            "dir" => {
                let b = next()?;
                self.angle(Ref::Value(AnchorValue::Dir(Dir::EAST)), b, r)?;
            }
            "coincident" => {
                let (a, b) = (self.anchor(next()?), self.anchor(next()?));
                self.add(K::Coincident(a, b), r);
            }
            "concentric" => {
                let (a, b) = (self.middle(next()?), self.middle(next()?));
                self.add(K::Coincident(a, b), r);
            }
            "on" => {
                let (point, curve) = (self.anchor(next()?), next()?);
                self.add(K::On { point, curve }, r);
            }
            "midpoint" => {
                let (point, of) = (self.anchor(next()?), next()?);
                self.add(K::Midpoint { point, of }, r);
            }
            "fixed" => self.add(K::Fixed(next()?), r),
            "inside" | "outside" => {
                let what = next()?;
                let area = r.area.as_ref().ok_or("the area is missing")?;
                let margin = r.bounds.as_ref().and_then(Limits::lower);
                let region = self.area(area, margin, r.kind == "inside")?;
                self.add(
                    if r.kind == "inside" {
                        K::Inside { what, region }
                    } else {
                        K::Outside { what, region }
                    },
                    r,
                );
            }
            "align" => self.align(refs, r)?,
            "symmetric" => {
                let (a, b, about) = (next()?, next()?, next()?);
                self.symmetric(a, b, about, r);
            }
            "distribute" | "order" => {
                let axis = match r.axis.ok_or("the axis is missing")? {
                    Axis::X => model::Axis::X,
                    Axis::Y => model::Axis::Y,
                };
                let refs = refs.into_iter().map(|x| self.anchor(x)).collect();
                self.add(
                    if r.kind == "order" {
                        K::Order { axis, refs }
                    } else {
                        K::Distribute { axis, refs }
                    },
                    r,
                );
            }
            "equal" => self.add(K::Equal(next()?, next()?), r),
            "ratio" => {
                let (a, b) = (next()?, next()?);
                let of = |v: &Bound| {
                    let billionths = v.round_scaled(1_000_000_000)?.0;
                    (billionths > 0).then(|| Decimal::new(i128::from(billionths), 9))
                };
                for value in targets(r, of)? {
                    let (a, b) = (a.clone(), b.clone());
                    self.add(K::Ratio { a, b, value }, r);
                }
            }
            _ => return Err("it is no relation between shapes of a sketch".to_owned()),
        }
        Ok(())
    }

    /// The center of a round shape, else the point itself.
    fn middle(&self, r: Ref) -> Ref {
        match (&r, self.resolved(&r)) {
            (Ref::Entity(name), Some(Resolved::Entity(e))) if !matches!(e, Shape::Point(_)) => {
                Ref::anchor(name.as_str(), AnchorRole::Center)
            }
            _ => r,
        }
    }

    /// Lines have no front: of the two angles that differ by half a turn, the one nearer to what is written.
    fn angle(&mut self, a: Ref, b: Ref, r: &Relation) -> Result<(), Why> {
        let (Some(u), Some(v)) = (self.direction(&a), self.direction(&b)) else {
            return Err("it needs straight curves".to_owned());
        };
        let now = v.to_angle().0 - u.to_angle().0;
        let half = Angle::FULL_TURN.0 / 2;
        let bounds = r.bounds.as_ref().ok_or("the angle is missing")?;
        let ends = [bounds.lower(), bounds.upper()].map(|b| b.and_then(|b| Angle::round_degrees(&b)));
        let [Some((low, _)), Some((high, _))] = ends else {
            return Err("the angle is not bounded".to_owned());
        };
        let middle = low.0 / 2 + high.0 / 2;
        let turns = (now - middle + half / 2).div_euclid(half);
        // The solver measures directed angles between minus and plus half a turn.
        let into = |v: i64| {
            let v = (v + turns * half).rem_euclid(2 * half);
            Angle(if v > half { v - 2 * half } else { v })
        };
        let (low, high) = (into(low.0), into(high.0));
        // Its targets are not negative: the other way round it is the same relation.
        let (a, b, low, high) = if high.0 < 0 || low.0 < 0 && low.0 + high.0 < 0 {
            (b, a, Angle(-high.0), Angle(-low.0))
        } else {
            (a, b, low, high)
        };
        let value = if low == high {
            Target::Equal(low)
        } else if low.0 < 0 {
            return Err("a range of angles around zero has no form".to_owned());
        } else {
            Target::Between(low, high)
        };
        self.add(K::Angle { a, b, value }, r);
        Ok(())
    }

    fn area(&mut self, area: &Written, margin: Option<Bound>, inside: bool) -> Result<Ref, Why> {
        let margin = margin
            .and_then(|m| Nm::round_metres(&m))
            .map_or(Nm::ZERO, |(m, _)| m);
        if margin == Nm::ZERO {
            return self.reference(area);
        }
        let Written::Constant(Entity::Region(region)) = area else {
            return Err("a margin needs an area that stays where it is".to_owned());
        };
        let by = if inside { Nm(-margin.0) } else { margin };
        let grown = match circle(region.outlines()) {
            Some((center, radius)) => Region::circle(center, Nm(radius.0 + by.0)),
            // Straight sides: the round corners of a grown area have no form, its mitred ones have.
            None if inside => region.offset(by),
            None => match rectangle(region) {
                Some((center, w, h, r)) => {
                    Region::rect(center, Nm(w.0 + by.0), Nm(h.0 + by.0), Nm(r.0 + by.0))
                }
                None => return Err("a margin around this area has no form".to_owned()),
            },
        };
        let grown = grown.map_err(|e| e.description().to_owned())?;
        self.constant(&Entity::Region(grown))
    }

    fn align(&mut self, refs: Vec<Ref>, r: &Relation) -> Result<(), Why> {
        let refs: Vec<Ref> = refs.into_iter().map(|x| self.anchor(x)).collect();
        if refs.len() < 2 {
            return Ok(());
        }
        // The solver names an alignment by the coordinate that becomes equal.
        let line = |axis: Axis| match axis {
            Axis::X => model::Axis::Y,
            Axis::Y => model::Axis::X,
        };
        let pitch = match &r.pitch {
            None => None,
            Some(p) => Some(Nm::round_metres(p).ok_or("the pitch is too large")?.0),
        };
        let row = |step: Vec2| Pattern::Linear { step };
        let pattern = match (r.arrangement.as_deref(), pitch) {
            (None, _) => {
                let axis = line(r.axis.ok_or("it needs an axis or a shape")?);
                self.add(K::Align { axis, refs }, r);
                return Ok(());
            }
            (Some("row"), Some(p)) => row(Vec2::new(p, Nm::ZERO)),
            (Some("column"), Some(p)) => row(Vec2::new(Nm::ZERO, Nm(-p.0))),
            (Some("grid"), Some(p)) => {
                let columns = (1u32..).find(|c| (*c as usize).pow(2) >= refs.len()).unwrap_or(1);
                Pattern::Matrix {
                    columns,
                    step_x: Vec2::new(p, Nm::ZERO),
                    step_y: Vec2::new(Nm::ZERO, Nm(-p.0)),
                }
            }
            (Some(shape @ ("row" | "column")), None) => {
                let (along, down) = if shape == "row" {
                    (Axis::X, false)
                } else {
                    (Axis::Y, true)
                };
                self.add(
                    K::Align {
                        axis: line(along),
                        refs: refs.clone(),
                    },
                    r,
                );
                let mut refs = refs;
                if down {
                    refs.reverse();
                }
                let axis = if down { model::Axis::Y } else { model::Axis::X };
                self.add(K::Order { axis, refs }, r);
                return Ok(());
            }
            _ => return Err("this shape needs a pitch and is a row, a column or a grid".to_owned()),
        };
        self.add(K::Pattern { items: refs, pattern }, r);
        Ok(())
    }
    /// Of a segment as a difference of coordinates, which is linear: as a direction its rows bend, and correcting them would
    /// move what the relation does not name.
    fn level(&mut self, line: Ref, r: &Relation) {
        let flat = r.kind == "horizontal";
        let segment = matches!(self.resolved(&line), Some(Resolved::Entity(Shape::Segment(_))));
        let kind = match &line {
            Ref::Entity(name) if segment => {
                let a = Ref::anchor(name.as_str(), AnchorRole::Start);
                let b = Ref::anchor(name.as_str(), AnchorRole::End);
                let value = Target::Equal(Nm::ZERO);
                if flat {
                    K::DistY { a, b, value }
                } else {
                    K::DistX { a, b, value }
                }
            }
            _ if flat => K::Horizontal(line),
            _ => K::Vertical(line),
        };
        self.add(kind, r);
    }

    fn symmetric(&mut self, a: Ref, b: Ref, about: Ref, r: &Relation) {
        let line = |x: &Ref| match (x, self.resolved(x)) {
            (Ref::Entity(name), Some(Resolved::Entity(Shape::Segment(s)))) => Some((name.clone(), s)),
            _ => None,
        };
        let point = |x: &Ref| self.resolved(x).is_some_and(|v| v.point().is_some());
        if point(&a) || point(&b) {
            self.add(K::Symmetric { a, b, about }, r);
            return;
        }
        let (Some((a_name, p)), Some((b_name, q))) = (line(&a), line(&b)) else {
            self.add(K::Mirror { a, b, about }, r);
            return;
        };
        // A mirrored segment may run either way; the way it is written decides.
        let axis = self.direction(&about).unwrap_or(Dir::NORTH);
        let reflect = |v: (i128, i128)| {
            let (x, y) = (v.0 as f64, v.1 as f64);
            let (ux, uy) = (axis.dx() as f64, axis.dy() as f64);
            let k = 2.0 * (x * ux + y * uy) / (ux * ux + uy * uy);
            (k * ux - x, k * uy - y)
        };
        let image = reflect(delta(p.start, p.end));
        let other = delta(q.start, q.end);
        let same = image.0 * other.0 as f64 + image.1 * other.1 as f64 >= 0.0;
        let ends = [AnchorRole::Start, AnchorRole::End];
        for (i, role) in ends.into_iter().enumerate() {
            let facing = if same { ends[i] } else { ends[1 - i] };
            self.add(
                K::Symmetric {
                    a: Ref::anchor(a_name.as_str(), role),
                    b: Ref::anchor(b_name.as_str(), facing),
                    about: about.clone(),
                },
                r,
            );
        }
    }
}

fn targets<T: PartialEq>(r: &Relation, of: impl Fn(&Bound) -> Option<T>) -> Result<Vec<Target<T>>, Why> {
    let Some(bounds) = &r.bounds else {
        return Ok(Vec::new());
    };
    let end = |b: Option<Bound>| match b {
        None => Ok(None),
        Some(b) => of(&b)
            .map(Some)
            .ok_or_else(|| "its value is out of range".to_owned()),
    };
    if bounds.is_empty() {
        return Err("no value meets its bounds".to_owned());
    }
    Ok(match (end(bounds.lower())?, end(bounds.upper())?) {
        (None, None) => Vec::new(),
        (Some(a), Some(b)) if a == b => vec![Target::Equal(a)],
        (Some(a), Some(b)) => vec![Target::Between(a, b)],
        (Some(a), None) => vec![Target::AtLeast(a)],
        (None, Some(b)) => vec![Target::AtMost(b)],
    })
}

/// The bounds of a length; a distance is not negative.
fn lengths(r: &Relation, positive: bool) -> Result<Vec<Target<Nm>>, Why> {
    targets(r, |b| {
        let nm = Nm::round_metres(b)?.0;
        (!positive || nm.0 >= 0).then_some(nm)
    })
}

// ---- values to entities ---------------------------------------------------------------------------------------------

/// The direction from the center to the start of a circle.
fn angle_of(curve: &Curve) -> Angle {
    let center = curve.center().unwrap_or(curve.start());
    let (x, y) = delta(center, curve.start());
    Angle::from_radians_f64(math::atan2(y as f64, x as f64)).unwrap_or(Angle::ZERO)
}

fn nearest(x: f64) -> Nm {
    Nm(zap_base::num::round::round_f64_to_i64(x).unwrap_or(i64::MAX))
}

/// The solver's entity for a value, and whether it runs the other way.
fn shape(entity: &Entity) -> (Option<Shape>, bool) {
    match entity {
        Entity::Point(p) => (Some(Shape::Point(model::Point { at: *p })), false),
        Entity::Curve(c) => curve_shape(c),
        Entity::Region(r) => (region_shape(r), false),
    }
}

fn curve_shape(c: &Curve) -> (Option<Shape>, bool) {
    if let Some((center, radius)) = circle(std::slice::from_ref(c)) {
        return (Some(Shape::Circle(model::Circle { center, radius })), false);
    }
    let pieces: Vec<Piece> = c.pieces().collect();
    if let [one] = pieces.as_slice() {
        return match one.arc {
            None => (Some(Shape::Segment(model::Segment::new(one.from, one.to))), false),
            Some((center, ccw)) => {
                let ahead = if ccw { *one } else { one.reversed() };
                let arc = ahead.arc().and_then(|arc| {
                    let start = Angle::from_radians_f64(arc.start)?;
                    let end = Angle::from_radians_f64(arc.start + arc.sweep)?;
                    Some(Shape::Arc(model::Arc {
                        center,
                        radius: nearest(arc.radii.0),
                        start,
                        sweep: Angle(end.0 - start.0).normalized(),
                    }))
                });
                (arc, !ccw)
            }
        };
    }
    // The chords of a spline are not its points.
    if c.slack() > Nm::ZERO || pieces.iter().any(|p| p.arc.is_some()) {
        return (None, false);
    }
    let points = std::iter::once(c.start()).chain(pieces.iter().map(|p| p.to));
    let points = points.collect();
    (Some(Shape::Polyline(model::Polyline { points })), false)
}

/// Center and radius of one whole circle.
fn circle(outlines: &[Curve]) -> Option<(Point2, Nm)> {
    let [one] = outlines else { return None };
    let center = one.center().filter(|_| one.is_closed())?;
    Some((center, nearest(gap(center, one.start()))))
}

/// Center, half width, half height and corner radius.
fn rectangle(region: &Region) -> Option<(Point2, Nm, Nm, Nm)> {
    let bounds = region.bbox().ok()?;
    let (w, h) = (bounds.max.x.0 - bounds.min.x.0, bounds.max.y.0 - bounds.min.y.0);
    if w % 2 != 0 || h % 2 != 0 {
        return None;
    }
    let center = Point2::new(Nm(bounds.min.x.0 + w / 2), Nm(bounds.min.y.0 + h / 2));
    let radius = region
        .pieces()
        .find_map(|p| p.arc())
        .map_or(Nm::ZERO, |a| nearest(a.radii.0));
    let made = Region::rect(center, Nm(w / 2), Nm(h / 2), radius).ok()?;
    (made.outlines().iter().map(Curve::segments))
        .eq(region.outlines().iter().map(Curve::segments))
        .then_some((center, Nm(w / 2), Nm(h / 2), radius))
}

fn region_shape(r: &Region) -> Option<Shape> {
    if let Some((center, radius)) = circle(r.outlines()) {
        return Some(Shape::Circle(model::Circle { center, radius }));
    }
    if let Some((center, w, h, radius)) = rectangle(r) {
        let rect = model::Rect::new(center, Nm(2 * w.0), Nm(2 * h.0));
        return Some(if radius == Nm::ZERO {
            Shape::Rect(rect)
        } else {
            Shape::RoundRect(model::RoundRect { rect, radius })
        });
    }
    if let Some(slot) = slot(r) {
        return Some(Shape::Slot(slot));
    }
    let (outer, holes) = r.outlines().split_first()?;
    let ring = |c: &Curve| {
        let straight = c.segments().iter().all(|s| matches!(s, Segment::Line { .. }));
        straight.then(|| c.segments().iter().map(Segment::end).collect::<Vec<_>>())
    };
    let clockwise = |c: &Curve| {
        ring(c)
            .and_then(|r| Point2::ring_area2(&r))
            .is_some_and(|a| a < 0)
    };
    if r.slack() > Nm::ZERO || !holes.iter().all(clockwise) {
        return None;
    }
    Some(Shape::Polygon(model::Polygon {
        outer: ring(outer)?,
        holes: holes.iter().map(ring).collect::<Option<_>>()?,
    }))
}

fn slot(r: &Region) -> Option<model::Slot> {
    let pieces: Vec<Piece> = r.pieces().collect();
    let arcs: Vec<_> = pieces.iter().filter_map(|p| p.arc()).collect();
    let ([_, _, _, _], [a, b]) = (pieces.as_slice(), arcs.as_slice()) else {
        return None;
    };
    let half_turn = |sweep: f64| (sweep - core::f64::consts::PI).abs() < 1e-3;
    if pieces[0].arc.is_some() == pieces[1].arc.is_some() || !half_turn(a.sweep) || !half_turn(b.sweep) {
        return None;
    }
    let width = nearest(a.radii.0 + b.radii.0);
    let (x, y) = delta(a.center, b.center);
    Some(model::Slot {
        center: a.center.midpoint(b.center),
        length: Nm(nearest(gap(a.center, b.center)).0 + width.0),
        width,
        rotation: Angle::from_radians_f64(math::atan2(y as f64, x as f64))?,
    })
}

// ---- and back ----------------------------------------------------------------------------------------------------------

fn back(solved: &Shape, written: &Entity) -> Result<Entity, GeomError> {
    Ok(match written {
        Entity::Point(_) => match solved {
            Shape::Point(p) => Entity::Point(p.at),
            _ => return Err(GeomError::too_few_points()),
        },
        Entity::Curve(c) => {
            let curve = curve_back(solved, c)?;
            Entity::Curve(if c.is_construction() {
                curve.as_construction()
            } else {
                curve
            })
        }
        Entity::Region(r) => {
            let region = region_back(solved)?;
            Entity::Region(if r.is_construction() {
                region.as_construction()
            } else {
                region
            })
        }
    })
}

fn out<T, E>(value: Result<T, E>) -> Result<T, GeomError> {
    value.map_err(|_| GeomError::out_of_range())
}

fn curve_back(solved: &Shape, written: &Curve) -> Result<Curve, GeomError> {
    match solved {
        Shape::Segment(s) => Curve::segment(s.start, s.end),
        Shape::Circle(c) => {
            let start = model::Arc::full(c.center, c.radius).point_at_angle(angle_of(written));
            let start = out(start)?;
            Curve::arc(start, start, c.center)
        }
        Shape::Arc(a) => {
            let from = out(a.point_at_angle(a.start))?;
            let to = out(a.point_at_angle(a.end_angle()))?;
            let arc = Segment::Arc {
                end: to,
                center: a.center,
                ccw: true,
            };
            let arc = Curve::new(from, &[arc], from == to)?;
            let clockwise = matches!(written.segments(), [Segment::Arc { ccw: false, .. }]);
            Ok(if clockwise { arc.reversed() } else { arc })
        }
        Shape::Polyline(l) => {
            let mut points = l.points.clone();
            // Solved to coincide, each rounded on its own.
            if written.is_closed()
                && let (Some(first), Some(last)) = (l.points.first(), points.last_mut())
            {
                *last = *first;
            }
            Curve::polyline(&points)
        }
        _ => Err(GeomError::too_few_points()),
    }
}

fn region_back(solved: &Shape) -> Result<Region, GeomError> {
    let framed = |rect: &model::Rect, radius: Nm| {
        let half = |v: Nm| Nm(v.0 / 2);
        let upright = Region::rect(Point2::ORIGIN, half(rect.width), half(rect.height), radius)?;
        let turn = Turn::degrees(&degrees(rect.rotation));
        let turned = upright.map(&Motion::Rotate {
            turn,
            about: Point2::ORIGIN,
        })?;
        turned.map(&Motion::Translate(Vec2::new(rect.center.x, rect.center.y)))
    };
    match solved {
        Shape::Circle(c) => Region::circle(c.center, c.radius),
        Shape::Rect(r) => framed(r, Nm::ZERO),
        Shape::RoundRect(r) => framed(&r.rect, r.radius),
        Shape::Slot(s) => Region::slot(
            out(s.arc_center(false))?,
            out(s.arc_center(true))?,
            out(s.radius())?,
        ),
        Shape::Polygon(p) => {
            let ring = |points: &Vec<Point2>| {
                let mut points = points.clone();
                points.extend(points.first().copied());
                Curve::polyline(&points)
            };
            let rings = std::iter::once(&p.outer).chain(&p.holes).map(ring);
            Region::from_outlines(rings.collect::<Result<_, _>>()?)
        }
        _ => Err(GeomError::no_area()),
    }
}

fn degrees(angle: Angle) -> Bound {
    Bound::Exact(Decimal::new(i128::from(angle.0), 6).into())
}
