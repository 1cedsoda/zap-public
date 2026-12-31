//! From wires as a drag leaves them to the operations that write them: of a track only the items between two ids, of
//! automatic copper a new track.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};
use zap_build::Build;
use zap_geom::sketch::Frame;
use zap_model::{Path, TrackSpec, ViaKind};
use zap_protocol::op::{Operation, PathItem};
use zap_solvers::board::vias::ViaMenu;

use super::wires::{Origin, Run, Stop, Wire, Wires, is_end};
pub(super) use share::Side;

mod share;

/// A via of a wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Drilled {
    pub at: Point2,
    pub diameter: Nm,
    pub drill: Nm,
    /// The positions of the copper layers it is drilled between.
    pub span: (usize, usize),
    pub kind: ViaKind,
}

/// A corner of a wire after the drag.
#[derive(Clone, Copy, Debug)]
struct Corner {
    at: Point2,
    /// The stop it is, counted along the wire, when it did not move.
    kept: Option<usize>,
    /// The layer and the width from here on; of the last corner those before it.
    layer: usize,
    width: Nm,
    via: Option<Drilled>,
    /// The layer before it.
    before: usize,
    last: bool,
}

impl Corner {
    /// Whether the wire goes through the via here; one of another wire may lie at a corner too.
    fn is_via(&self) -> bool {
        self.via.is_some() && (self.last || self.before != self.layer)
    }
}

/// A wire after the drag.
#[derive(Clone, Debug)]
pub(super) struct Course {
    corners: Vec<Corner>,
}

fn collinear(a: Point2, b: Point2, c: Point2) -> bool {
    let d = |p: Point2, q: Point2| (i128::from(q.x.0 - p.x.0), i128::from(q.y.0 - p.y.0));
    let ((ax, ay), (bx, by)) = (d(a, b), d(b, c));
    ax * by == ay * bx && ax * bx + ay * by >= 0
}

/// `points` without those that change nothing, but with all of `keep`.
pub(super) fn tidy(points: &[Point2], keep: impl Fn(Point2) -> bool) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if out.last() == Some(p) {
            continue;
        }
        let between = out.last().zip(points.get(i + 1));
        if !keep(*p) && between.is_some_and(|(a, c)| *p == *c || collinear(*a, *p, *c)) {
            continue;
        }
        out.push(*p);
    }
    out
}

impl Course {
    /// `wire` with the runs of `moved`, by their key; `extra` are places that need an item of their own.
    pub fn of(wire: &Wire, moved: &BTreeMap<u64, Vec<Point2>>, vias: &[Drilled], extra: &[Point2]) -> Course {
        let mut corners: Vec<Corner> = Vec::new();
        let mut first = 0;
        for run in &wire.runs {
            let old: Vec<Point2> = run.stops.iter().map(|s| s.at).collect();
            let new = moved.get(&run.key).unwrap_or(&old);
            let new = tidy(&with_places(new, extra), |p| {
                old.contains(&p) || extra.contains(&p)
            });
            let same = |(a, b): &(&Point2, &Point2)| a == b;
            let front = old.iter().zip(&new).take_while(same).count();
            let room = old.len().min(new.len()) - front.min(old.len().min(new.len()));
            let back = old
                .iter()
                .rev()
                .zip(new.iter().rev())
                .take(room)
                .take_while(same)
                .count();
            let before = corners.last().map_or(run.layer, |c| c.layer);
            for (i, at) in new.iter().enumerate() {
                let kept = match i {
                    i if i < front => Some(first + i),
                    i if i + back >= new.len() => Some(first + old.len() - (new.len() - i)),
                    _ => None,
                };
                let corner = Corner {
                    at: *at,
                    kept,
                    layer: run.layer,
                    width: run.width,
                    via: vias.iter().find(|v| v.at == *at).copied(),
                    before: if i == 0 { before } else { run.layer },
                    last: false,
                };
                if i == 0
                    && let Some(last) = corners.last_mut()
                {
                    // Two runs meet here: it stayed only if it stayed in both.
                    let kept = last.kept.and(kept);
                    *last = Corner { kept, ..corner };
                } else {
                    corners.push(corner);
                }
            }
            first += old.len() - 1;
        }
        if let Some(last) = corners.last_mut() {
            last.last = true;
        }
        Course { corners }
    }

    /// The course of lines drawn one after the other.
    pub fn drawn(runs: &[(usize, Nm, Vec<Point2>)], vias: &[Drilled]) -> Course {
        let wire = Wire {
            origin: Origin::Track(0),
            net: None,
            runs: runs
                .iter()
                .zip(0..)
                .map(|((layer, width, points), key)| Run {
                    key,
                    layer: *layer,
                    width: *width,
                    stops: points.iter().map(|at| Stop { at: *at, node: None }).collect(),
                    span: 0,
                })
                .collect(),
        };
        Course::of(&wire, &BTreeMap::new(), vias, &[])
    }

    pub fn ends(&self) -> Option<(Point2, Point2)> {
        Some((self.corners.first()?.at, self.corners.last()?.at))
    }

    /// Leads the end at `at` to the middle of its pad.
    pub fn reach(&mut self, center: Point2, at: Point2) {
        if center == at {
            return;
        }
        let last = self.corners.len().saturating_sub(1);
        if let Some(first) = self.corners.first().copied().filter(|c| c.at == at) {
            let corner = Corner {
                at: center,
                kept: None,
                via: None,
                ..first
            };
            self.corners.insert(0, corner);
        } else if let Some(end) = self.corners.get_mut(last).filter(|c| c.at == at) {
            end.last = false;
            let corner = Corner {
                at: center,
                kept: None,
                via: None,
                last: true,
                ..*end
            };
            self.corners.push(corner);
        }
    }

    fn reversed(&self) -> Course {
        let mut corners: Vec<Corner> = Vec::with_capacity(self.corners.len());
        for (i, corner) in self.corners.iter().enumerate().rev() {
            // What held from here on holds up to here.
            let from = self.corners.get(i.wrapping_sub(1)).unwrap_or(corner);
            corners.push(Corner {
                layer: from.layer,
                width: from.width,
                before: corner.layer,
                kept: None,
                last: i == 0,
                ..*corner
            });
        }
        Course { corners }
    }
}

/// `points` with the `places` that lie on it as corners.
fn with_places(points: &[Point2], places: &[Point2]) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    for (i, a) in points.iter().enumerate() {
        out.push(*a);
        let Some(b) = points.get(i + 1) else { break };
        let mut on: Vec<Point2> = places
            .iter()
            .copied()
            .filter(|p| p != a && p != b && is_on(*p, *a, *b))
            .collect();
        on.sort_by_key(|p| (p.x.0 - a.x.0).abs() + (p.y.0 - a.y.0).abs());
        out.extend(on);
    }
    out
}

/// Whether `p` lies on the segment `a b`, to the nanometre a place on a diagonal is rounded to.
pub(super) fn is_on(p: Point2, a: Point2, b: Point2) -> bool {
    zap_solvers::route::dist_sq_point_segment(p, a, b) <= 1
}

/// A corner that is still at its node: their positions.
type Anchor = (usize, usize);

/// What the new items of a track go by.
struct Site<'a> {
    spec: &'a TrackSpec,
    stops: &'a [Stop],
    /// The places other tracks name, by the id each gets.
    marks: &'a BTreeMap<Point2, String>,
    frame: &'a Frame,
}

/// A track to state as a new one.
pub(super) struct NewTrack<'a> {
    pub name: &'a str,
    pub ends: &'a [Option<String>; 2],
    pub course: &'a Course,
    pub marks: &'a BTreeMap<Point2, String>,
    pub frame: &'a Frame,
    pub clearance: Option<Nm>,
    /// Without its path the track is left to the router.
    pub path: bool,
}

/// What an operation needs to know about the project.
pub(super) struct Writer<'a> {
    pub build: &'a Build,
    pub wires: &'a Wires,
    pub menu: &'a ViaMenu,
    pub names: super::names::Names<'a>,
}

impl Writer<'_> {
    /// The size of `via` where it is not the one it gets without a word about it, as diameter and drill.
    fn size(&self, via: &Drilled) -> Option<(Nm, Nm)> {
        let copper = self.build.layout().board.stackup.copper();
        let ends = copper.get(via.span.0).zip(copper.get(via.span.1));
        let usual = ends.and_then(|(a, b)| self.menu.smallest(via.at, *a, *b, &[via.kind]));
        let rules = &self.build.setup().rules;
        let usual = usual.map_or((rules.via_diameter, rules.via_drill), |(_, v)| {
            (v.diameter, v.drill)
        });
        Some((via.diameter, via.drill)).filter(|own| *own != usual)
    }

    /// The layers a via joins and its kind, where they have to be said: one through the board joins top and bottom
    /// without a word.
    fn joined(
        &self,
        via: &Drilled,
        (a, b): (usize, usize),
    ) -> (Option<(String, String)>, Option<&'static str>) {
        let outer = |l: usize| l == 0 || l + 1 == self.layers();
        if via.kind == ViaKind::Through {
            let usual = outer(a) && outer(b);
            return ((!usual).then(|| (self.layer(a), self.layer(b))), None);
        }
        let ends = (self.layer(via.span.0), self.layer(via.span.1));
        (Some(ends), Some(via.kind.name()))
    }
    fn layers(&self) -> usize {
        self.wires.world.layers()
    }

    /// The layer as the source names it.
    pub fn layer(&self, position: usize) -> String {
        super::layer_name(position, self.layers())
    }

    /// From the board to the frame the instance states its layout in.
    fn frame(&self, instance: &Path) -> Option<Frame> {
        if instance.is_root() {
            return Some(Frame::IDENTITY);
        }
        self.build.layout().board.placements.frame(instance)?.inverse()
    }

    /// The module an instance is of, as operations name it.
    pub fn module(&self, instance: &Path) -> Option<String> {
        let design = &self.build.elaborated().design;
        let found = design.instance(instance).map(|i| i.type_name().to_owned());
        found.filter(|_| !instance.is_root())
    }

    fn via(&self, corner: &Corner, id: Option<String>, at: Point2, known: bool) -> PathItem {
        // One that is stated already keeps what it says.
        let via = corner.via.as_ref().filter(|_| !known);
        let (span, kind) = via.map_or((None, None), |v| self.joined(v, (corner.before, corner.layer)));
        let size = via.and_then(|v| self.size(v));
        PathItem::Via {
            id,
            at_nm: Some((at.x.0, at.y.0)),
            span,
            kind: kind.map(str::to_owned),
            size_nm: size.map(|(diameter, drill)| (diameter.0, drill.0)),
        }
    }

    /// The operations that write `course` into its track; `marks` are the ids for places others name.
    pub fn track(
        &self,
        index: usize,
        wire: &Wire,
        course: &Course,
        marks: &BTreeMap<Point2, String>,
        whole: bool,
    ) -> Result<Vec<Operation>, String> {
        let layout = &self.build.elaborated().layout;
        let spec = layout.tracks.get(index).ok_or("the track is gone")?;
        let frame = self
            .frame(&spec.instance)
            .ok_or("the module of the track has no place")?;
        let mut stops: Vec<Stop> = Vec::new();
        for run in &wire.runs {
            stops.pop();
            stops.extend(&run.stops);
        }
        // Where a run ends the next one says which node is there.
        let mut at = 0;
        for run in &wire.runs {
            if let (Some(stop), Some(first)) = (stops.get_mut(at), run.stops.first()) {
                stop.node = stop.node.or(first.node);
            }
            at += run.stops.len() - 1;
        }
        let ends: Vec<usize> = (0..spec.nodes.len())
            .filter(|i| is_end(&spec.nodes[*i]))
            .collect();
        let last = spec.nodes.len().saturating_sub(1);
        if ends.iter().any(|e| *e != 0 && *e != last) {
            return self.split(spec, &stops, course, marks);
        }
        // Corners whose node still is where it was: what lies between two of them is rewritten or not.
        let anchor = |c: &Corner| -> Option<usize> { stops.get(c.kept?)?.node };
        let corners = &course.corners;
        let anchors: Vec<Anchor> = (0..corners.len())
            .filter_map(|c| Some((c, anchor(&corners[c])?)))
            .collect();
        let first_is_end = ends.contains(&0);
        let last_is_end = ends.contains(&last);
        let mut out = Vec::new();
        let mut gaps: Vec<(Option<Anchor>, Option<Anchor>)> =
            anchors.windows(2).map(|w| (Some(w[0]), Some(w[1]))).collect();
        match (anchors.first(), anchors.last()) {
            (Some(&a), Some(&b)) => {
                if a.0 > 0 {
                    gaps.insert(0, (None, Some(a)));
                }
                if b.0 + 1 < corners.len() {
                    gaps.push((Some(b), None));
                }
            }
            _ => gaps.push((None, None)),
        }
        let site = Site {
            spec,
            stops: &stops,
            marks,
            frame: &frame,
        };
        let mut ids = 0;
        for (a, b) in gaps {
            let from = a.map_or(0, |(c, _)| c + 1);
            let to = b.map_or(corners.len(), |(c, _)| c);
            let between = corners.get(from..to).unwrap_or(&[]);
            let kept: Vec<usize> = between.iter().filter_map(|c| c.kept).collect();
            let (stop_a, stop_b) = (
                a.and_then(|(c, _)| corners[c].kept),
                b.and_then(|(c, _)| corners[c].kept),
            );
            let expected = stop_a.map_or(0, |s| s + 1)..stop_b.unwrap_or(stops.len());
            let marked = between.iter().any(|c| marks.contains_key(&c.at));
            let automatic = whole && {
                let (i, j) = (a.map_or(0, |(_, n)| n), b.map_or(last, |(_, n)| n));
                let spans = spec.spans.get(i..j).unwrap_or(&[]);
                spans.iter().any(|s| s.mode == zap_model::SpanMode::Auto)
            };
            if kept.len() == between.len() && kept.len() == expected.len() && !marked && !automatic {
                continue;
            }
            let (i, j) = (a.map(|(_, n)| n), b.map(|(_, n)| n));
            let old: Vec<usize> = (i.map_or(0, |n| n + 1)..j.unwrap_or(last + 1)).collect();
            let old: Vec<usize> = old.into_iter().filter(|n| !ends.contains(n)).collect();
            // Ends are no items: their corners come from the pads.
            let skip_first = usize::from(a.is_none() && first_is_end);
            let skip_last = usize::from(b.is_none() && last_is_end);
            let inner = between
                .get(skip_first..between.len().saturating_sub(skip_last))
                .unwrap_or(&[]);
            let begin = a
                .map(|(c, _)| &corners[c])
                .or(between.first().filter(|_| skip_first > 0));
            let mut width = i
                .and_then(|n| spec.nodes.get(..=n)?.iter().rev().find_map(|n| n.width))
                .or(spec.width);
            let mut items = Vec::new();
            // Where the width changes without an item, one at the same place says so.
            let widen = |at: Point2, to: Nm, ids: &mut usize| -> Result<PathItem, String> {
                Ok(PathItem::Node {
                    id: Some(self.fresh(spec, ids)),
                    at_nm: Some(local(&frame, at)?),
                    width_nm: Some(to.0),
                })
            };
            if let Some(first) = begin {
                if width.is_some_and(|w| w != first.width) {
                    items.push(widen(first.at, first.width, &mut ids)?);
                }
                width = Some(first.width);
            }
            items.extend(self.items(&site, inner, &old, &mut width, &mut ids)?);
            if let Some((c, n)) = b
                && n != last
                && spec.nodes[n].width.is_none()
                && width.is_some_and(|w| w != corners[c].width)
            {
                items.push(widen(corners[c].at, corners[c].width, &mut ids)?);
            }
            let name = |n: Option<usize>| {
                let node = n.filter(|n| !ends.contains(n)).and_then(|n| spec.nodes.get(n));
                node.map(|n| n.name.clone())
            };
            let (after, before) = (name(i), name(j));
            let bare = items.is_empty() && after.is_none() && before.is_none();
            out.push(Operation::SetTrackPath {
                in_component: self.module(&spec.instance),
                track: spec.path.last().map(ToString::to_string).unwrap_or_default(),
                after,
                before,
                items: if bare { vec![PathItem::Manual] } else { items },
            });
        }
        Ok(out)
    }

    /// The items of `corners`. Each of the `old` nodes that is still there keeps its id: the nearest corner of its kind
    /// takes it, in their order.
    fn items(
        &self,
        site: &Site,
        corners: &[Corner],
        old: &[usize],
        width: &mut Option<Nm>,
        ids: &mut usize,
    ) -> Result<Vec<PathItem>, String> {
        let Site {
            spec,
            stops,
            marks,
            frame,
        } = *site;
        let place = |n: usize| stops.iter().find(|s| s.node == Some(n)).map(|s| s.at);
        let cost = |n: usize, c: &Corner| -> Option<i64> {
            if spec.nodes[n].via.is_some() != c.is_via() || marks.contains_key(&c.at) {
                return None;
            }
            let at = place(n)?;
            Some((at.x.0 - c.at.x.0).abs() + (at.y.0 - c.at.y.0).abs())
        };
        let taken = assign(old.len(), corners.len(), |i, c| cost(old[i], &corners[c]));
        let mut out = Vec::with_capacity(corners.len());
        for (c, corner) in corners.iter().enumerate() {
            let at = local(frame, corner.at)?;
            let old = taken.iter().position(|t| *t == Some(c)).map(|i| old[i]);
            let id = match (old, marks.get(&corner.at)) {
                (_, Some(mark)) => mark.clone(),
                (Some(n), None) => spec.nodes[n].name.clone(),
                (None, None) => self.fresh(spec, ids),
            };
            let own = (*width != Some(corner.width)).then_some(corner.width.0);
            *width = Some(corner.width);
            let at_nm = Some(at);
            out.push(if corner.is_via() {
                self.via(corner, Some(id), Point2::new(Nm(at.0), Nm(at.1)), old.is_some())
            } else if marks.contains_key(&corner.at) && own.is_none() {
                PathItem::Junction { id: Some(id), at_nm }
            } else {
                PathItem::Node {
                    id: Some(id),
                    at_nm,
                    width_nm: own,
                }
            });
        }
        Ok(out)
    }

    /// An id the track does not use and nothing names.
    fn fresh(&self, spec: &TrackSpec, ids: &mut usize) -> String {
        let track = spec.path.last().map(ToString::to_string).unwrap_or_default();
        loop {
            *ids += 1;
            let id = format!("n{ids}");
            let used = spec.nodes.iter().any(|n| n.name == id);
            if !used && !self.names.has(&format!("{track}.{id}")) {
                return id;
            }
        }
    }

    /// A track over more than two pins has no path: it becomes one track for every two of them, the first with the name.
    fn split(
        &self,
        spec: &TrackSpec,
        stops: &[Stop],
        course: &Course,
        marks: &BTreeMap<Point2, String>,
    ) -> Result<Vec<Operation>, String> {
        let name = spec.path.last().map(ToString::to_string).unwrap_or_default();
        let frame = self
            .frame(&spec.instance)
            .ok_or("the module of the track has no place")?;
        let mut cuts: Vec<(usize, usize)> = Vec::new();
        for (c, corner) in course.corners.iter().enumerate() {
            let node = corner.kept.and_then(|k| stops.get(k)?.node);
            if let Some(node) = node.filter(|n| is_end(&spec.nodes[*n])) {
                cuts.push((c, node));
            }
        }
        let mut out = Vec::new();
        for (i, pair) in cuts.windows(2).enumerate() {
            let [(from, a), (to, b)] = [pair[0], pair[1]];
            let part = Course {
                corners: course.corners[from..=to].to_vec(),
            };
            let end = |n: usize| self.end(&spec.nodes[n], &spec.instance);
            let name = if i == 0 {
                name.clone()
            } else {
                self.names.fresh(&name)
            };
            let changed = part
                .corners
                .iter()
                .any(|c| c.kept.is_none() || marks.contains_key(&c.at));
            let ends = [Some(end(a)?), Some(end(b)?)];
            let text = self.statement(&NewTrack {
                name: &name,
                ends: &ends,
                course: &part,
                marks,
                frame: &frame,
                clearance: spec.clearance,
                path: changed,
            })?;
            out.push(self.fact(&spec.instance, text));
        }
        if cuts.len() != spec.nodes.len() {
            return Err(format!("`{name}` has nodes between its pins that cannot be kept"));
        }
        Ok(out)
    }

    fn end(&self, node: &zap_model::TrackNode, instance: &Path) -> Result<String, String> {
        use zap_model::NodePos;
        Ok(match &node.pos {
            NodePos::Pad { pin, .. } => local_name(pin, instance).ok_or("the pin lies outside its module")?,
            NodePos::Junction { track, node } => {
                let track = local_name(track, instance).ok_or("the junction lies outside its module")?;
                format!("{track}.{node}")
            }
            _ => return Err("an end of the track has no name".to_owned()),
        })
    }

    pub fn fact(&self, instance: &Path, statement: String) -> Operation {
        Operation::SetFact {
            in_component: self.module(instance),
            facet: Some("layout".to_owned()),
            statement,
        }
    }

    /// `let name = track(..)`.
    pub fn statement(&self, track: &NewTrack) -> Result<String, String> {
        let NewTrack {
            name,
            ends,
            course,
            marks,
            frame,
            clearance,
            path,
        } = *track;
        let turned;
        // A single end comes first.
        let (course, ends) = match ends {
            [None, Some(b)] => {
                turned = course.reversed();
                (&turned, [Some(b.clone()), None])
            }
            _ => (course, ends.clone()),
        };
        let first = course.corners.first().ok_or("there is nothing to write")?;
        let last = course.corners.len() - usize::from(ends[1].is_some());
        let from = usize::from(ends[0].is_some());
        let mut text = format!(
            "let {name} = track([{}], width: {}",
            ends.iter().flatten().cloned().collect::<Vec<_>>().join(", "),
            mm(first.width)
        );
        if let Some(clearance) = clearance {
            text.push_str(&format!(", clearance: {}", mm(clearance)));
        }
        if first.layer != 0 {
            text.push_str(&format!(", on: {}", self.layer(first.layer)));
        }
        if !path {
            text.push(')');
            return Ok(text);
        }
        let mut width = first.width;
        let mut items = Vec::new();
        for (i, corner) in course.corners.iter().enumerate().take(last).skip(from) {
            let (x, y) = local(frame, corner.at)?;
            let at = format!("({}, {})", mm(Nm(x)), mm(Nm(y)));
            let mark = marks.get(&corner.at);
            let id = mark
                .cloned()
                .unwrap_or_else(|| format!("{}{i}", if corner.is_via() { 'v' } else { 'n' }));
            let mut item = match corner.via.filter(|_| corner.is_via()) {
                Some(via) => {
                    // At the end of a wire it leads to the copper on the other side.
                    let to = match corner.layer {
                        l if l != corner.before => l,
                        0 => self.layers() - 1,
                        _ => 0,
                    };
                    let mut item = format!("via(id: \"{id}\", at: {at}");

                    let (span, kind) = self.joined(&via, (corner.before, to));
                    if let Some((a, b)) = span {
                        item.push_str(&format!(", span: ({a}, {b})"));
                    }
                    if let Some(kind) = kind {
                        item.push_str(&format!(", kind: {kind}"));
                    }
                    if let Some((diameter, drill)) = self.size(&via) {
                        item.push_str(&format!(", drill: {}, diameter: {}", mm(drill), mm(diameter)));
                    }
                    item
                }
                None => {
                    let mut item = format!("node(id: \"{id}\", at: {at}");
                    if corner.width != width {
                        item.push_str(&format!(", width: {}", mm(corner.width)));
                    }
                    item
                }
            };
            width = corner.width;
            item.push(')');
            items.push(item);
        }
        if items.is_empty() {
            items.push("manual".to_owned());
        }
        text.push_str(&format!(", path: [{}])", items.join(", ")));
        Ok(text)
    }
}

fn local(frame: &Frame, at: Point2) -> Result<(i64, i64), String> {
    let p = frame.apply_point(at).ok_or("a corner lies too far off")?;
    Ok((p.x.0, p.y.0))
}

/// `path` as the module of `instance` writes it.
fn local_name(path: &Path, instance: &Path) -> Option<String> {
    if instance.is_root() {
        return Some(path.to_string());
    }
    Some(path.below(instance)?.to_string())
}

pub(super) fn mm(v: Nm) -> String {
    crate::ops::text::decimal(v.0, 1_000_000, 6, "mm")
}

/// For each of `old` things the one of `new` it becomes: in order, as many as possible, together the cheapest.
fn assign(old: usize, new: usize, cost: impl Fn(usize, usize) -> Option<i64>) -> Vec<Option<usize>> {
    // best[i][j]: how many of the first `i` are placed among the first `j`, negated, and at what cost.
    let mut best = vec![vec![(0i64, 0i64); new + 1]; old + 1];
    for i in 1..=old {
        for j in 1..=new {
            let mut here = best[i - 1][j].min(best[i][j - 1]);
            if let Some(c) = cost(i - 1, j - 1) {
                let (n, sum) = best[i - 1][j - 1];
                here = here.min((n - 1, sum.saturating_add(c)));
            }
            best[i][j] = here;
        }
    }
    let mut out = vec![None; old];
    let (mut i, mut j) = (old, new);
    while i > 0 && j > 0 {
        if best[i][j] == best[i - 1][j] {
            i -= 1;
        } else if best[i][j] == best[i][j - 1] {
            j -= 1;
        } else {
            out[i - 1] = Some(j - 1);
            (i, j) = (i - 1, j - 1);
        }
    }
    out
}
