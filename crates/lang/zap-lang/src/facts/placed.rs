//! Relations between placeables as rules of the placer (spec section 12.3). The placer and the check `layout.relation`
//! read the same rule ([`zap_geom::board::relation`]), so a relation means one thing.

use std::collections::BTreeSet;

use zap_base::num::{Limits, Nm};
use zap_model::{
    Affinity, AffinityEnd, AffinityKind, Arrangement, BodyGapSpec, LayoutConstraint, LayoutRule, LengthBound,
    Path, PlaceAnchor, PlaceAxis, Pose, RuleEnd, TrackRule, ZoneShape,
};

use super::super::codes as language;
use super::super::program::Space;
use super::super::query::codes as query;
use super::super::query::facts::Fact;
use super::super::query::fragment::{Finding, PointRole};
use super::super::query::quantity::Quantity;
use super::super::query::select::Element;
use super::super::query::value::{MeaningRef, PointRef, Value, Wish};
use super::model::pad_names;
use super::read::Read;
use super::relation::{option, prefer};
use super::shape::{arg, call, contours, given};
use super::{Lowered, codes, layout, track};

/// A pin: an instance and the position of its point.
type Pin = (usize, u32);

/// A relation about the places of things on the board.
pub(super) struct Stated<'s, 'r, 'q, 'a> {
    pub read: &'s Read<'q, 'a>,
    pub at: usize,
    pub fact: &'r Fact,
    pub kind: &'s str,
    pub subjects: &'s [Value],
    /// What the hard part admits.
    pub bound: Option<Quantity>,
    /// The purpose that implies it, by its index.
    pub purpose: Option<usize>,
}

/// Why a relation has no rule.
pub(super) enum Miss {
    /// Geometry computed from where parts lie, which nobody knows here.
    Solved,
    /// A subject the relation cannot be about.
    Subject(String),
    /// Something in it has a finding already.
    Broken,
}

pub(super) type Found<T = ()> = Result<T, Miss>;

pub(super) fn build(stated: &Stated<'_, '_, '_, '_>, out: &mut Lowered) {
    let (read, at, fact) = (stated.read, stated.at, stated.fact);
    let miss = match stated.lower(out) {
        Ok(()) => return,
        Err(miss) => miss,
    };
    match miss {
        Miss::Solved if fact.by.is_none() => {
            let finding = Finding::error(codes::LAYOUT_RELATION, fact.loc, layout::COMPUTED_AREA);
            out.found(read, at, finding);
        }
        // What a meaning says about every net that has it does not fit each of them.
        Miss::Subject(message) if fact.by.is_none() => {
            out.found(
                read,
                at,
                Finding::error(language::TYPE_MISMATCH, fact.loc, message),
            );
        }
        Miss::Solved | Miss::Subject(_) | Miss::Broken => {}
    }
}

impl Stated<'_, '_, '_, '_> {
    fn rule(&self, out: &mut Lowered, rule: LayoutRule) {
        if self.is_about_tracks() {
            return self.track_rule(out, TrackRule::Placed(rule), None, None);
        }
        let constraint = LayoutConstraint {
            rule,
            span: self.fact.loc.span(self.read.w.program),
            scope: self.read.path_of(self.at),
        };
        match self.purpose {
            Some(purpose) => out.layout.implied.push((constraint, purpose)),
            None => out.layout.constraints.push(constraint),
        }
    }

    fn wish(&self, out: &mut Lowered, kind: AffinityKind) {
        let prefer = match given(self.fact.value.field("prefer")) {
            Some(Value::Wish(wish)) => self.prefer(wish),
            _ => None,
        };
        out.affinities.push(Affinity {
            kind,
            bound: self.bound.as_ref().map(|b| b.hull().enclosure()),
            prefer,
            span: self.fact.loc.span(self.read.w.program),
            scope: self.read.path_of(self.at),
            purpose: self.purpose,
        });
    }

    fn prefer(&self, wish: &Wish) -> Option<zap_model::field::Prefer> {
        prefer(self.read, self.at, wish)
    }

    fn lower(&self, out: &mut Lowered) -> Found {
        if self.subjects.iter().any(|s| matches!(s.plain(), Value::Error)) {
            return Err(Miss::Broken);
        }
        if self.is_about_tracks() {
            return self.of_tracks(out);
        }
        let within = given(self.fact.value.field("within"));
        let all = || self.subjects.iter().chain(within);
        if !self.subjects.is_empty() && all().all(|s| self.read.is_fixed(self.at, s)) {
            self.fixed_shapes(out);
            return Ok(());
        }
        self.placed(out)
    }

    /// The relations that say where something lies.
    pub(super) fn placed(&self, out: &mut Lowered) -> Found {
        let within = given(self.fact.value.field("within"));
        match (self.kind, self.subjects) {
            ("near" | "apart", [a, b]) => self.gap(out, a, b),
            ("clearance", [a, b]) if &*self.fact.facet == "body" => self.body_gap(out, a, b),
            ("clearance", [a, b]) => {
                let min = self.least();
                let (a, b) = self.ends(a, b)?;
                self.rule(out, LayoutRule::Clearance { a, b, min });
                Ok(())
            }
            ("dist" | "dist_x" | "dist_y", [a, b]) => {
                let axis = match self.kind {
                    "dist_x" => Some(PlaceAxis::X),
                    "dist_y" => Some(PlaceAxis::Y),
                    _ => None,
                };
                let (a, b) = (self.anchor(a)?, self.anchor(b)?);
                for bound in self.lengths() {
                    let (a, b) = (a.clone(), b.clone());
                    self.rule(out, LayoutRule::Dist { a, b, axis, bound });
                }
                Ok(())
            }
            ("coincident" | "concentric", [a, b]) => {
                let (a, b) = (self.anchor(a)?, self.anchor(b)?);
                let (axis, bound) = (None, LengthBound::Equal(Nm::ZERO));
                self.rule(out, LayoutRule::Dist { a, b, axis, bound });
                Ok(())
            }
            ("on", [a, curve]) => {
                let (point, curve) = (self.anchor(a)?, self.chain(curve)?);
                self.rule(out, LayoutRule::On { point, curve });
                Ok(())
            }
            ("midpoint", [a, of]) => {
                let point = self.anchor(a)?;
                let middle = self.read.middle(self.at, of).ok_or_else(|| self.no_curve(of))?;
                let curve = vec![middle];
                self.rule(out, LayoutRule::On { point, curve });
                Ok(())
            }
            ("fixed", [a]) => self.lock(out, a),
            ("inside" | "outside", [what]) => {
                let area = within.ok_or(Miss::Broken)?;
                let rule = LayoutRule::Region {
                    what: self.end(what, None)?,
                    area: self.area(area)?,
                    margin: self.least(),
                    outside: self.kind == "outside",
                };
                self.rule(out, rule);
                Ok(())
            }
            ("same_side", [a, b]) => {
                let (a, b) = self.ends(a, b)?;
                self.rule(out, LayoutRule::SameSide { a, b });
                Ok(())
            }
            ("align", _) => self.align(out),
            ("symmetric", [a, b, about]) => {
                let (a, b) = (origin(self.anchor(a)?), origin(self.anchor(b)?));
                let line = self.chain(about)?;
                let [p, q] = line.as_slice() else {
                    return Err(Miss::Subject("the line of a mirror image is straight".to_owned()));
                };
                let about = (*p, *q);
                self.rule(out, LayoutRule::Symmetric { a, b, about });
                Ok(())
            }
            ("distribute", _) => {
                let axis = self.axis().ok_or(Miss::Broken)?;
                let parts = self.instances()?;
                self.rule(out, LayoutRule::Distribute { axis, parts });
                Ok(())
            }
            ("order", _) => {
                let (axis, descending) = (self.axis().ok_or(Miss::Broken)?, false);
                let anchors = self.origins()?;
                self.rule(
                    out,
                    LayoutRule::Order {
                        axis,
                        anchors,
                        descending,
                    },
                );
                Ok(())
            }
            ("compact", [group]) => self.compact(out, group),
            ("loop", _) => self.current_loop(out),
            // Parts, pins and nets have no direction, which the types say.
            _ => Err(Miss::Broken),
        }
    }

    // ---- what it is about -----------------------------------------------------------------------------------------------

    /// Whether a value is a track, or an item of one.
    pub(super) fn is_track(&self, value: &Value) -> bool {
        let track = self.read.w.program.std_def("layout", Space::Value, "Track");
        match value.plain() {
            Value::Some(of) => self.is_track(of),
            Value::Fact(_, of) | Value::Struct(of) => Some(of.def) == track,
            // The items of tracks are looked for among the facts, so what the design knows goes first.
            Value::Object(_) => {
                self.read.instance(self.at, value).is_none()
                    && self.read.points(self.at, value).is_empty()
                    && track::item_ref(self.read, self.at, value).is_some()
            }
            Value::Kernel(call) => call.args.iter().any(|(_, v)| self.is_track(v)),
            _ => false,
        }
    }

    /// Shapes that nothing moves meet a relation or do not: what a sketch does with them says which.
    fn fixed_shapes(&self, out: &mut Lowered) {
        let relation = Value::Struct(std::sync::Arc::clone(&self.fact.value));
        for (code, message) in self.read.relation_faults(self.at, &relation) {
            let finding = if code == query::SOLVE_CONFLICT {
                let message = format!(
                    "`{}` does not hold between these shapes, and none of them moves",
                    self.kind
                );
                Finding::error(codes::LAYOUT_RELATION, self.fact.loc, message)
            } else {
                Finding::error(code, self.fact.loc, message)
            };
            out.found(self.read, self.at, finding);
        }
    }

    fn no_curve(&self, value: &Value) -> Miss {
        match self.read.force(self.at, value) {
            Ok(Value::Later(_)) => Miss::Solved,
            Ok(Value::Error) | Err(_) => Miss::Broken,
            Ok(_) => Miss::Subject(format!("`{}` needs a curve here", self.kind)),
        }
    }

    pub(super) fn chain(&self, value: &Value) -> Found<Vec<zap_base::num::Point2>> {
        self.read
            .chain(self.at, value)
            .ok_or_else(|| self.no_curve(value))
    }

    fn area(&self, value: &Value) -> Found<ZoneShape> {
        let read = self.read;
        let found = read
            .solved_area(self.at, value)
            .or_else(|| read.zone_shape(self.at, Some(value)));
        found.ok_or_else(|| match self.read.force(self.at, value) {
            Ok(Value::Later(_)) => Miss::Solved,
            _ => Miss::Broken,
        })
    }

    /// The point a subject names.
    pub(super) fn anchor(&self, value: &Value) -> Found<PlaceAnchor> {
        let (read, at) = (self.read, self.at);
        if let Some(item) = self.item(value) {
            return Ok(item);
        }
        if let Some(anchor) = read.anchor(at, value) {
            return Ok(anchor);
        }
        if let Some(by) = read.point(at, Some(value)) {
            let anchor = Box::new(PlaceAnchor::Origin(read.path_of(at)));
            return Ok(PlaceAnchor::Offset { anchor, by });
        }
        if let Some(call) = call(value).filter(|c| &*c.name == "rel") {
            return self.beside(call);
        }
        if let Some(call) = call(value).filter(|c| &*c.name == "pad_of") {
            return self.pad_of(call);
        }
        let points = read.points(at, value).len();
        if points == 1 {
            let message = format!(
                "`{}` needs a point, and a net is one only where it has one pin: name the pin",
                self.kind
            );
            return Err(Miss::Subject(message));
        }
        if call(value).is_some() {
            return Err(Miss::Solved);
        }
        if points == 0 {
            // What is no object at all is a finding of the types.
            return Err(Miss::Broken);
        }
        Err(Miss::Subject(format!(
            "`{}` needs one point here: a part, a pin or a position",
            self.kind
        )))
    }

    /// `rel(anchor, by)`: a point in the frame of the part of the anchor.
    fn beside(&self, call: &super::super::query::value::KernelCall) -> Found<PlaceAnchor> {
        let by = self.read.point(self.at, arg(call, "by")).ok_or(Miss::Solved)?;
        let anchor = self.anchor(arg(call, "anchor").ok_or(Miss::Broken)?)?;
        Ok(PlaceAnchor::Offset {
            anchor: Box::new(anchor),
            by,
        })
    }

    /// `pad_of(pin, id)`: one pad of a pin that the part gives several.
    fn pad_of(&self, call: &super::super::query::value::KernelCall) -> Found<PlaceAnchor> {
        let read = self.read;
        let points = read.points(self.at, arg(call, "pin").ok_or(Miss::Broken)?);
        let [(i, p)] = points.as_slice() else {
            return Err(Miss::Subject("`pad_of` needs one pin of a part".to_owned()));
        };
        let (part, pin) = self.pin((*i, *p));
        let names = pad_names(arg(call, "id").ok_or(Miss::Broken)?);
        let [pad] = names.as_slice() else {
            return Err(Miss::Subject(
                "`pad_of` names one pad: `pads_of` takes a list".to_owned(),
            ));
        };
        let stated = read.pads_of(*i, *p);
        if !stated.contains(pad) {
            let has = match stated.as_slice() {
                [] => "its part states no pads for it".to_owned(),
                pads => format!("it has {}", pads.join(", ")),
            };
            return Err(Miss::Subject(format!("`{pin}` has no pad `{pad}`: {has}")));
        }
        let pad = pad.clone();
        Ok(PlaceAnchor::Pad { part, pin, pad })
    }

    /// Everything a subject has pads or an area of; no pin of `other` where it is a net.
    fn end(&self, value: &Value, other: Option<usize>) -> Found<RuleEnd> {
        let (read, at) = (self.read, self.at);
        if let Some(track) = self.track(value) {
            return Ok(RuleEnd::Track(track));
        }
        if let Some(item) = self.item(value) {
            return Ok(RuleEnd::Point(item));
        }
        if let Value::Meaning(meaning, _) = value.plain() {
            let nets = self.nets_with(meaning);
            return Ok(self.pins_of(read.w.name(meaning.def).to_owned(), &nets));
        }
        if let Some(i) = read.instance(at, value) {
            let of = read.path_of(i);
            return Ok(RuleEnd::Parts {
                of,
                parts: self.parts(i),
            });
        }
        if call(value).is_some_and(|c| matches!(&*c.name, "origin" | "center" | "rel" | "pad_of")) {
            return self.anchor(value).map(RuleEnd::Point);
        }
        if let Some(area) = read.solved_area(at, value) {
            return Ok(RuleEnd::Area(area));
        }
        let points = read.points(at, value);
        if let Some((i, p)) = points.first() {
            let more = if points.len() > 1 { ", .." } else { "" };
            let of = format!("{}{more}", read.point_path(*i, *p));
            let mut seen = BTreeSet::new();
            let pins = points.iter().flat_map(|p| pins_at(read, *p, other));
            let pins = pins.filter(|p| seen.insert(*p)).map(|p| self.pin(p)).collect();
            return Ok(RuleEnd::Pins { of, pins });
        }
        let members = read.instances(at, value);
        if let Some(first) = members.first() {
            let of = match value.plain() {
                Value::Object(path) => read.path_of(at).join(&super::model::path(path)),
                _ => read.path_of(*first),
            };
            let parts = members.iter().flat_map(|i| self.parts(*i)).collect();
            return Ok(RuleEnd::Parts { of, parts });
        }
        if read.point(at, Some(value)).is_some() {
            return self.anchor(value).map(RuleEnd::Point);
        }
        if let Some(chain) = read.chain(at, value) {
            // Back the way it came: a ring that has no inside.
            let back = chain.iter().rev().skip(1).copied();
            let closed = chain.first() == chain.last();
            let ring = if closed {
                chain
            } else {
                chain.iter().copied().chain(back).collect()
            };
            return Ok(RuleEnd::Area(ZoneShape::Contours(vec![ring])));
        }
        if let Some(shape) = read.shape(at, Some(value)) {
            return Ok(RuleEnd::Area(ZoneShape::Contours(contours(&shape))));
        }
        match read.force(at, value) {
            Ok(Value::Later(_)) => Err(Miss::Solved),
            _ => Err(Miss::Broken),
        }
    }

    fn ends(&self, a: &Value, b: &Value) -> Found<(RuleEnd, RuleEnd)> {
        let (in_a, in_b) = (self.read.instance(self.at, a), self.read.instance(self.at, b));
        Ok((self.end(a, in_b)?, self.end(b, in_a)?))
    }

    fn pin(&self, (i, p): Pin) -> (Path, Path) {
        (self.read.path_of(i), self.read.point_path(i, p))
    }

    /// The parts of an instance: itself, or what is in it.
    fn parts(&self, i: usize) -> Vec<Path> {
        let read = self.read;
        let depth = read.depth(i);
        let inside = (i + 1..read.design.instances.len()).take_while(|j| read.depth(*j) > depth);
        std::iter::once(i)
            .chain(inside)
            .filter(|j| read.is_component(*j))
            .map(|j| read.path_of(j))
            .collect()
    }

    fn nets_with(&self, meaning: &MeaningRef) -> BTreeSet<usize> {
        let nets = 0..self.read.design.nets.len();
        nets.filter(|n| self.read.selection.has(Element::Net(*n), meaning) == Some(true))
            .collect()
    }

    fn pins_of<'n>(&self, of: String, nets: impl IntoIterator<Item = &'n usize>) -> RuleEnd {
        let pins = nets.into_iter().flat_map(|n| self.read.pins(Some(*n)));
        RuleEnd::Pins {
            of,
            pins: pins.map(|p| self.pin(p)).collect(),
        }
    }

    /// The instances in the list of the relation, those of a collection one by one.
    fn instances(&self) -> Found<Vec<Path>> {
        let mut out = Vec::new();
        for subject in self.subjects {
            let found = self.read.instances(self.at, subject);
            if found.is_empty() {
                return Err(Miss::Subject(format!(
                    "`{}` arranges parts and modules, and this is none",
                    self.kind
                )));
            }
            out.extend(found.into_iter().map(|i| self.read.path_of(i)));
        }
        Ok(out)
    }

    /// The points in the list of the relation: the origins of instances, the pads of pins.
    fn origins(&self) -> Found<Vec<PlaceAnchor>> {
        let mut out = Vec::new();
        for subject in self.subjects {
            match self.read.instances(self.at, subject).as_slice() {
                [] => out.push(self.anchor(subject)?),
                found => out.extend(found.iter().map(|i| PlaceAnchor::Origin(self.read.path_of(*i)))),
            }
        }
        Ok(out)
    }

    // ---- bounds ---------------------------------------------------------------------------------------------------------

    fn lengths(&self) -> Vec<LengthBound> {
        self.bound
            .as_ref()
            .map(|b| lengths(&b.hull()))
            .unwrap_or_default()
    }

    /// The least that the hard part admits, nothing where it states none.
    pub(super) fn least(&self) -> Nm {
        let least = self.bound.as_ref().and_then(|b| b.hull().lower());
        least
            .and_then(|b| Nm::round_metres(&b))
            .map_or(Nm::ZERO, |(nm, _)| nm)
    }

    /// A clearance that the mechanics state is one between bodies in space.
    fn body_gap(&self, out: &mut Lowered, a: &Value, b: &Value) -> Found {
        let of = |value: &Value| {
            let found = self.read.instance(self.at, value);
            found.map(|i| self.read.path_of(i)).ok_or_else(|| {
                Miss::Subject("a clearance between bodies is one of parts and modules".to_owned())
            })
        };
        let spec = BodyGapSpec {
            a: of(a)?,
            b: of(b)?,
            min: self.least(),
            board: self.read.path_of(self.read.main_board()),
            span: self.fact.loc.span(self.read.w.program),
        };
        out.layout.body_gaps.push(spec);
        out.statements
            .body_gaps
            .push(self.read.element(self.at, self.fact));
        Ok(())
    }
    /// The largest area that the hard part admits, in square nanometers.
    fn largest(&self) -> Option<i128> {
        let most = self.bound.as_ref()?.hull().upper()?;
        Some((most.to_f64() * 1e18) as i128)
    }

    fn axis(&self) -> Option<PlaceAxis> {
        layout::axis(self.read, option(&self.fact.value, "axis").as_ref())
    }

    // ---- the relations that take more than a line -----------------------------------------------------------------------

    fn gap(&self, out: &mut Lowered, a: &Value, b: &Value) -> Found {
        if let (Value::Meaning(m, _), Value::Meaning(n, _)) = (a.plain(), b.plain()) {
            self.between_meanings(out, m, n);
            return Ok(());
        }
        let (a, b) = self.ends(a, b)?;
        self.keep_gap(out, a, b);
        Ok(())
    }

    fn keep_gap(&self, out: &mut Lowered, a: RuleEnd, b: RuleEnd) {
        if let (Some(a), Some(b)) = (wished(&a), wished(&b)) {
            self.wish(out, AffinityKind::Distance { a, b });
        }
        for bound in self.lengths() {
            let (a, b) = (a.clone(), b.clone());
            self.rule(out, LayoutRule::Gap { a, b, bound });
        }
    }

    /// The nets of two meanings, each of one from each of the other. The nearest pads of all of them decide for every
    /// pair, so it takes one rule; a net with both meanings is no pair with itself and gets one of its own.
    fn between_meanings(&self, out: &mut Lowered, m: &MeaningRef, n: &MeaningRef) {
        let name = |m: &MeaningRef| self.read.w.name(m.def).to_owned();
        let (first, second) = (self.nets_with(m), self.nets_with(n));
        let only: Vec<usize> = first.difference(&second).copied().collect();
        if !only.is_empty() && !second.is_empty() {
            self.keep_gap(out, self.pins_of(name(m), &only), self.pins_of(name(n), &second));
        }
        for net in first.intersection(&second) {
            // Of two nets with both meanings the first one has the rule.
            let others = second
                .iter()
                .filter(|o| *o != net && (!first.contains(o) || *o > net));
            let others: Vec<usize> = others.copied().collect();
            let Some(of) = self.read.design.nets.get(*net).filter(|_| !others.is_empty()) else {
                continue;
            };
            let of = super::model::path(&of.name).to_string();
            self.keep_gap(out, self.pins_of(of, [net]), self.pins_of(name(n), &others));
        }
    }

    /// Keeps the solver away from an instance: it stays where it is written, or where an earlier solution put it.
    fn lock(&self, out: &mut Lowered, value: &Value) -> Found {
        let Some(i) = self.read.instance(self.at, value) else {
            // What is on a part stays where the part does.
            let anchor = self.anchor(value)?;
            lock_part(out, anchor.instance(), self);
            return Ok(());
        };
        lock_part(out, &self.read.path_of(i), self);
        Ok(())
    }

    fn align(&self, out: &mut Lowered) -> Found {
        let [shape, pitch] = ["shape", "pitch"].map(|name| option(&self.fact.value, name));
        let shape = shape.as_ref().and_then(|s| self.read.variant(s));
        let step = self.read.length(self.at, pitch.as_ref());
        let arranged = match shape {
            Some("circle") => Some(Arrangement::Circle),
            Some("grid") => Some(Arrangement::Grid),
            _ => None,
        };
        if let Some(shape) = arranged {
            let parts = self.instances()?;
            if parts.len() > 1 {
                self.rule(out, LayoutRule::Arrange { parts, shape, step });
            }
            return Ok(());
        }
        // On an axis with a pitch they lie as in a row or a column.
        let along = match shape {
            Some("row") => PlaceAxis::X,
            Some("column") => PlaceAxis::Y,
            _ => match self.axis() {
                Some(axis) => axis,
                None => {
                    let message = "`align` needs an `axis` or a `shape`".to_owned();
                    return Err(Miss::Subject(message));
                }
            },
        };
        let anchors = self.origins()?;
        if anchors.len() < 2 {
            return Ok(());
        }
        let origins: Option<Vec<Path>> = anchors
            .iter()
            .map(|a| match a {
                PlaceAnchor::Origin(path) => Some(path.clone()),
                _ => None,
            })
            .collect();
        if let (Some(p), Some(parts)) = (step, origins) {
            let step = match along {
                PlaceAxis::X => (p, Nm::ZERO),
                PlaceAxis::Y => (Nm::ZERO, Nm(-p.0)),
            };
            self.rule(out, LayoutRule::Pattern { parts, step });
            return Ok(());
        }
        // On a line along the x axis the y coordinates are the same.
        let axis = match along {
            PlaceAxis::X => PlaceAxis::Y,
            PlaceAxis::Y => PlaceAxis::X,
        };
        if let Some(p) = step {
            let by = if along == PlaceAxis::X { p } else { Nm(-p.0) };
            for pair in anchors.windows(2) {
                let [a, b] = pair else { continue };
                let rule = LayoutRule::Dist {
                    a: a.clone(),
                    b: b.clone(),
                    axis: Some(along),
                    bound: LengthBound::Equal(by),
                };
                self.rule(out, rule);
            }
        } else if shape.is_some() {
            let order = LayoutRule::Order {
                axis: along,
                anchors: anchors.clone(),
                descending: along == PlaceAxis::Y,
            };
            self.rule(out, order);
        }
        self.rule(out, LayoutRule::Align { axis, anchors });
        Ok(())
    }

    fn compact(&self, out: &mut Lowered, group: &Value) -> Found {
        let of = self.instances()?;
        self.wish(out, AffinityKind::Hull { of });
        if let Some(max) = self.largest() {
            let what = self.end(group, None)?;
            self.rule(out, LayoutRule::Hull { what, max });
        }
        Ok(())
    }

    /// The pins a current goes through, in order.
    fn current_loop(&self, out: &mut Lowered) -> Found {
        let pins = self.around()?;
        let several: BTreeSet<&Pin> = pins.iter().collect();
        if several.len() < 3 {
            let there = several.len();
            let message = format!(
                "a loop goes through at least three pins, and these subjects have {there}: add the pins the \
                 current comes back through"
            );
            return Err(Miss::Subject(message));
        }
        let paths = pins.iter().map(|(i, p)| self.read.point_path(*i, *p)).collect();
        self.wish(out, AffinityKind::Loop { pins: paths });
        if let Some(max) = self.largest() {
            let pins = pins.iter().map(|p| self.pin(*p)).collect();
            self.rule(out, LayoutRule::Loop { pins, max });
        }
        Ok(())
    }

    fn around(&self) -> Found<Vec<Pin>> {
        let (read, at) = (self.read, self.at);
        if let [part, target] = self.subjects
            && let Some(part) = read.instance(at, part)
            && read.instance(at, target).is_none()
        {
            let of = read.points(at, target);
            let target = of
                .first()
                .and_then(|p| pins_at(read, *p, Some(part)).into_iter().next());
            return target.and_then(|target| serves(read, part, target)).ok_or_else(|| {
                let message = "the loop of a part and a pin needs a part with two pins, one of them on the net of the \
                               pin, and a pin of the other's net on the part of the pin";
                Miss::Subject(message.to_owned())
            });
        }
        let mut out = Vec::new();
        for subject in self.subjects {
            match read.instances(at, subject).as_slice() {
                [] => {
                    let points = read.points(at, subject);
                    out.extend(
                        points
                            .iter()
                            .filter_map(|p| pins_at(read, *p, None).into_iter().next()),
                    );
                }
                found => {
                    for part in found {
                        let pins = part_pins(read, *part);
                        if !read.is_component(*part) || pins.len() > 2 {
                            return Err(Miss::Subject(format!(
                                "`{}` has more than two pins: name those the current goes through",
                                read.path_of(*part)
                            )));
                        }
                        out.extend(pins);
                    }
                }
            }
        }
        Ok(out)
    }
}

/// The locked pose of a part that has none, or the lock on the one it has.
fn lock_part(out: &mut Lowered, path: &Path, by: &Stated<'_, '_, '_, '_>) {
    if let Some(placed) = out.placements.get_mut(path) {
        placed.locked = true;
        return;
    }
    let pose = out.layout.poses.entry(path.clone()).or_insert(Pose {
        rotation: zap_base::num::Angle::ZERO,
        bottom: false,
        locked: true,
        span: by.fact.loc.span(by.read.w.program),
    });
    pose.locked = true;
}

/// The origins of instances are what lies on a line, not their centers.
fn origin(anchor: PlaceAnchor) -> PlaceAnchor {
    match anchor {
        PlaceAnchor::Center(path) => PlaceAnchor::Origin(path),
        anchor => anchor,
    }
}

/// An end as a wish measures it; one about places and areas is only a rule.
fn wished(end: &RuleEnd) -> Option<AffinityEnd> {
    match end {
        // A collection has no path that its parts are below.
        RuleEnd::Parts { of, parts } if parts.iter().all(|p| p.starts_with(of)) => {
            Some(AffinityEnd::Part(of.clone()))
        }
        RuleEnd::Parts { .. } | RuleEnd::Point(_) | RuleEnd::Area(_) | RuleEnd::Track(_) => None,
        RuleEnd::Pins { pins, .. } if pins.is_empty() => None,
        RuleEnd::Pins { pins, .. } => Some(AffinityEnd::Pins(
            pins.iter().map(|(_, pin)| pin.clone()).collect(),
        )),
    }
}

fn lengths(bound: &Limits) -> Vec<LengthBound> {
    let nm = |b| Nm::round_metres(&b).map(|(nm, _)| nm);
    let (lower, upper) = (bound.lower().and_then(nm), bound.upper().and_then(nm));
    if let (Some(a), Some(b)) = (lower, upper)
        && a == b
    {
        return vec![LengthBound::Equal(a)];
    }
    let sides = [lower.map(LengthBound::AtLeast), upper.map(LengthBound::AtMost)];
    sides.into_iter().flatten().collect()
}

// ---- pins -----------------------------------------------------------------------------------------------------------------

/// The pins a point stands for: itself, or the pins of its net, those inside the instance it is a port of if there are
/// any; never a pin of `other`.
fn pins_at(read: &Read<'_, '_>, (i, p): Pin, other: Option<usize>) -> Vec<Pin> {
    if read.is_component(i) {
        return vec![(i, p)];
    }
    let inside = |pin: usize, of: usize| read.around(pin).any(|x| x == of);
    let mut pins = read.pins(read.design.net(i, PointRef::Own(p)));
    pins.retain(|(pin, _)| other.is_none_or(|o| !inside(*pin, o)));
    let own: Vec<Pin> = pins
        .iter()
        .copied()
        .filter(|(pin, _)| i != 0 && inside(*pin, i))
        .collect();
    if own.is_empty() { pins } else { own }
}

fn part_pins(read: &Read<'_, '_>, part: usize) -> Vec<Pin> {
    let Some(of) = read.design.instances.get(part) else {
        return Vec::new();
    };
    let points = of.fragment.points.iter().enumerate();
    let ports = points.filter(|(_, p)| p.role == PointRole::Port);
    ports
        .filter_map(|(i, _)| Some((part, u32::try_from(i).ok()?)))
        .collect()
}

/// The loop of a two-pin part that serves a pin: over the pin and the return pin of the pin's part back.
fn serves(read: &Read<'_, '_>, part: usize, target: Pin) -> Option<Vec<Pin>> {
    let net = |(i, p): Pin| read.design.net(i, PointRef::Own(p));
    let pins = part_pins(read, part);
    let [a, b] = pins.as_slice() else { return None };
    let (on, off) = if net(*a) == net(target) {
        (*a, *b)
    } else if net(*b) == net(target) {
        (*b, *a)
    } else {
        return None;
    };
    let back = read.pins(net(off)).into_iter().find(|(i, _)| *i == target.0)?;
    Some(vec![on, target, back, off])
}
