//! Where the lobes go: straight runs a meander can stand on ([`Strand`]), the search for room along them,
//! and the sizes that meet the target.

use std::collections::BTreeSet;

use zap_base::num::{Nm, Point2};

use super::super::contour::nearest_place;
use super::super::exact::{COST_SHIFT, Cost, Oct, along, dist_sq, nearest_step, pt};
use super::super::path::{CHORD_EXTRA, Path};
use super::super::view::{Against, Mover, View};
use super::super::world::{Form, Owner, Prim, World, boxes_touch};
use super::super::{Arc, Kind, Line, Net, Rules, Vertex};
use super::lobe::{self, Frame, Lane, Pitch};
use super::{
    Corner, Delay, Lobe, Meander, Medium, Member, Quantity, Reading, Request, Shape, Side, Signal, Style,
    Target, Tuned, Tuning, Verdict, course_length,
};
use crate::route::geom::{Shape as ShapeOf, dist_sq_point_segment, segs_within};

/// A trombone runs back at most this often.
const FOLDS: i64 = 4;
/// Sizes are searched to this many steps.
const FINE: i64 = 1_000;

/// A straight run of the first line, with the run of the second beside it for a pair.
#[derive(Clone, Copy, Debug)]
struct Host {
    segments: [usize; 2],
    frame: Frame,
    /// Between these steps both lines run straight.
    lo: i64,
    hi: i64,
    /// Where the second line runs, in steps to the left of the first.
    offset: i64,
    second: Option<Frame>,
}

/// One line, or two that are tuned as one, without the meander.
#[derive(Clone, Debug)]
pub struct Strand {
    style: Style,
    widths: Vec<i64>,
    bases: Vec<Vec<Vertex>>,
    /// The second line runs against the first one.
    against: bool,
    hosts: Vec<Host>,
}

fn reversed(path: &[Vertex]) -> Vec<Vertex> {
    let n = path.len();
    (0..n)
        .rev()
        .map(|i| Vertex {
            at: path[i].at,
            arc: i.checked_sub(1).and_then(|k| path[k].arc).map(|a| Arc {
                clockwise: !a.clockwise,
                ..a
            }),
        })
        .collect()
}

/// The straight runs of a path: the corner each begins at.
fn straights(path: &[Vertex]) -> impl Iterator<Item = (usize, Frame)> + '_ {
    path.windows(2)
        .enumerate()
        .filter(|(_, w)| w[0].arc.is_none())
        .filter_map(|(i, w)| Some((i, Frame::new(w[0].at, w[1].at)?)))
}

/// Where `a b` runs beside the axis of `frame`: from step, to step, and how far to the left, in steps.
fn beside_run(frame: &Frame, a: Point2, b: Point2) -> Option<(i64, i64, i64)> {
    let ((n, ua, va), (_, ub, vb)) = (frame.place(a)?, frame.place(b)?);
    if va != vb || ua == ub {
        return None;
    }
    // Two diagonals may lie half a step apart: the lane is taken as the farther one, never nearer.
    let left = va.signum() * ((va.abs() + n - 1) / n);
    let (lo, hi) = (ua.min(ub), ua.max(ub));
    Some(((lo + n - 1).div_euclid(n), hi.div_euclid(n), left))
}

impl Strand {
    pub fn new(lines: &[Line], style: &Style) -> Option<Strand> {
        let first = lines.first()?;
        let mut strand = Strand {
            style: *style,
            widths: lines.iter().map(|l| l.width.0).collect(),
            bases: lines.iter().map(|l| l.path.clone()).collect(),
            against: false,
            hosts: Vec::new(),
        };
        let Some(second) = lines.get(1) else {
            strand.hosts = straights(&first.path)
                .map(|(i, frame)| Host {
                    segments: [i, 0],
                    frame,
                    lo: 0,
                    hi: frame.len(),
                    offset: 0,
                    second: None,
                })
                .collect();
            return Some(strand);
        };
        // The nearest parallel run of the partner over each run; what lies farther apart is not coupled.
        let mut found: Vec<Host> = Vec::new();
        for (i, frame) in straights(&first.path) {
            for (k, _) in straights(&second.path) {
                let (a, b) = (second.path[k].at, second.path[k + 1].at);
                let Some((lo, hi, offset)) = beside_run(&frame, a, b) else {
                    continue;
                };
                let (from, to) = (lo.max(0), hi.min(frame.len()));
                if offset == 0 || to <= from {
                    continue;
                }
                // The partner's lane on its own grid, in the direction of the first line.
                let (n, ua, _) = frame.place(a)?;
                let (_, ub, _) = frame.place(b)?;
                let near = if ua < ub { a } else { b };
                found.push(Host {
                    segments: [i, k],
                    frame,
                    lo: from,
                    hi: to,
                    offset,
                    second: Some(frame.moved(near, ua.min(ub).div_euclid(n), 0)),
                });
            }
        }
        let gap = |h: &Host| {
            h.frame
                .at(0, 0)
                .x
                .0
                .abs_diff(h.frame.at(0, h.offset).x.0)
                .max(h.frame.at(0, 0).y.0.abs_diff(h.frame.at(0, h.offset).y.0))
        };
        let least = found.iter().map(gap).min()?;
        found.retain(|h| gap(h) <= least + least / 2);
        let direction =
            |path: &[Vertex], k: usize| super::super::exact::direction(path[k].at, path[k + 1].at);
        let opposite =
            |h: &Host| direction(&first.path, h.segments[0]) != direction(&second.path, h.segments[1]);
        strand.against = opposite(found.first()?);
        let against = strand.against;
        found.retain(|h| opposite(h) == against);
        strand.hosts = found;
        Some(strand)
    }

    fn one(&self, frame: &Frame) -> i64 {
        let width = self.widths.iter().copied().max().unwrap_or(0);
        frame.steps(self.style.spacing.0.max(0) + width).max(1)
    }

    fn pitch(&self, host: &Host, left: bool) -> Pitch {
        Pitch::of(self.one(&host.frame), host.offset, left)
    }

    /// The least run a corner of a pair needs.
    fn least(&self, host: &Host) -> i64 {
        lobe::corner_extra(self.style.corner, host.offset.abs()) + i64::from(host.offset != 0)
    }

    /// Each line's points over the host between its straight ends.
    fn piece(&self, host: &Host, lobes: &[Lobe]) -> Option<Vec<Vec<Vertex>>> {
        let least = self.least(host);
        let real: Vec<(Lobe, Pitch)> = lobes
            .iter()
            .map(|l| {
                let pitch = self.pitch(host, l.left);
                let size = lobe::settled(self.style.shape, l, pitch, least);
                (Lobe { size, ..*l }, pitch)
            })
            .filter(|(l, _)| l.size > 0)
            .collect();
        let toward = host.offset.signum();
        let mut lanes = vec![Lane {
            frame: host.frame,
            at: 0,
            partner: toward,
        }];
        lanes.extend(host.second.map(|frame| Lane {
            frame,
            at: host.offset,
            partner: -toward,
        }));
        lobe::lay(&self.style, &real, (host.lo, host.hi), &lanes)
    }

    fn host_of(&self, l: &Lobe) -> Option<usize> {
        self.hosts
            .iter()
            .position(|h| h.segments[0] == l.segment && (h.lo..=h.hi).contains(&l.at))
    }

    /// The lines with `lobes`, which stand in order on each run.
    pub fn build(&self, lobes: &[Lobe]) -> Option<Vec<Vec<Vertex>>> {
        // Per line: after which corner, how far along, what.
        let mut pieces: Vec<Vec<(usize, i64, Vec<Vertex>)>> = vec![Vec::new(); self.bases.len()];
        for (i, host) in self.hosts.iter().enumerate() {
            let on: Vec<Lobe> = lobes
                .iter()
                .filter(|l| self.host_of(l) == Some(i))
                .copied()
                .collect();
            if on.is_empty() {
                continue;
            }
            for (k, piece) in self.piece(host, &on)?.into_iter().enumerate() {
                let turned = k == 1 && self.against;
                let piece = if turned { reversed(&piece) } else { piece };
                pieces[k].push((host.segments[k], if turned { -host.lo } else { host.lo }, piece));
            }
        }
        if lobes.iter().any(|l| self.host_of(l).is_none()) {
            return None;
        }
        let out = self.bases.iter().zip(&mut pieces).map(|(base, pieces)| {
            pieces.sort_by_key(|p| (p.0, p.1));
            let mut out: Vec<Vertex> = Vec::new();
            for (i, v) in base.iter().enumerate() {
                out.push(*v);
                for (_, _, piece) in pieces.iter().filter(|p| p.0 == i) {
                    out.extend(piece);
                }
            }
            out
        });
        Some(out.collect())
    }
}

/// A strand on the board: which runs of the world it is.
struct Placed {
    strand: Strand,
    lines: Vec<u32>,
    lobes: Vec<Lobe>,
    /// Per host, which part of it may be used.
    open: Vec<Option<(i64, i64)>>,
    /// The course lobes turn away from.
    shun: Option<Vec<Point2>>,
    /// The segments of each line without lobes, with the corner their run begins at.
    courses: Vec<Vec<(usize, Point2, Point2)>>,
    /// The lines of the other signal of a pair.
    partner: Vec<u32>,
}

/// The segments of a path, the chords of an arc with the corner the arc begins at.
fn segments(path: &[Vertex]) -> Vec<(usize, Point2, Point2)> {
    let whole = Path::new(path);
    let mut corner = 0;
    let mut out = Vec::new();
    for (j, s) in whole.points().windows(2).enumerate() {
        out.push((corner, s[0], s[1]));
        if whole.arc_range(j).is_none_or(|r| r.1 == j + 1) {
            corner += 1;
        }
    }
    out
}

/// A straight piece of copper; for a chord, the arc it stands for.
#[derive(Clone, Copy, Debug)]
struct Bit {
    a: Point2,
    b: Point2,
    arc: Option<(Point2, Point2, Point2)>,
}

/// What a chord's copper is wider than its line, to hold the arc.
fn extra(bit: &Bit) -> i64 {
    if bit.arc.is_some() { CHORD_EXTRA } else { 0 }
}

fn bits(path: &[Vertex]) -> Vec<Bit> {
    let mut out = Vec::new();
    for w in path.windows(2) {
        let arc = w[0].arc.map(|arc| {
            let (from, to) = if arc.clockwise {
                (w[1].at, w[0].at)
            } else {
                (w[0].at, w[1].at)
            };
            (arc.center, from, to)
        });
        let piece = Path::new(w);
        out.extend(piece.points().windows(2).map(|s| Bit {
            a: s[0],
            b: s[1],
            arc,
        }));
    }
    out
}

impl Bit {
    /// Whether the arc itself, of less than half a turn, keeps `need` to `prim` although the widened chord
    /// does not: a corner that leaves a run at exactly the least distance to its neighbour. `need` counts
    /// the chord's extra width.
    fn arc_keeps(&self, world: &World, prim: &Prim, need: i64) -> bool {
        let Some((center, from, to)) = self.arc else {
            return false;
        };
        let need = need - CHORD_EXTRA / 2;
        let less_than_half = Point2::orientation(center, from, to).is_gt();
        if !less_than_half || prim.within(world, self.a, self.b, need - CHORD_EXTRA) {
            return false;
        }
        let long = |p: Point2| (dist_sq(center, p) << 20).isqrt();
        let radius = i128::midpoint(long(from), long(to));
        // A nanometre for the rounding of centre and ends.
        let least = i128::from(need - 1);
        let clear = |c: Point2, d: Point2| {
            let foot = along(c, d, nearest_step(center, c, d));
            [from, to]
                .iter()
                .all(|p| dist_sq_point_segment(*p, c, d) >= least * least)
                && [c, d, foot].iter().all(|q| {
                    let inside = Point2::orientation(center, from, *q).is_ge()
                        && Point2::orientation(center, *q, to).is_ge();
                    !inside || (long(*q) - radius).abs() >= least << 10
                })
        };
        match prim.form {
            Form::Segment(c, d) => clear(c, d),
            Form::Polygon(i) | Form::Inside(i) => match &world.polygons[i as usize] {
                ShapeOf::Polygon(ring) => (0..ring.len()).all(|k| clear(ring[k], ring[(k + 1) % ring.len()])),
                ShapeOf::Segment { a, b, .. } => clear(*a, *b),
            },
        }
    }
}

/// The box around `points`, `by` larger on all sides.
fn around(points: &[Point2], by: i64) -> (Point2, Point2) {
    let o = Oct::around(points);
    (pt(o.x.0 - by, o.y.0 - by), pt(o.x.1 + by, o.y.1 + by))
}

/// The copper of lobes already placed, for others of the same signals to keep away from.
struct Taken {
    layer: usize,
    a: Point2,
    b: Point2,
    width: i64,
}

struct Tuner<'w, 'a> {
    world: &'w World,
    view: View<'a>,
    request: &'w Request,
    /// What each line looks like by now, where it is no longer as in the world.
    paths: Vec<(u32, Vec<Vertex>)>,
    meanders: Vec<Meander>,
}

/// The value tuning counts in: 1/1024 nm, or attoseconds.
fn value(request: &Request, layer: usize, length: Cost) -> i64 {
    match request.target {
        Target::Length { .. } => length,
        Target::Delay { .. } => {
            let s = request.medium.slowness.get(layer).copied().unwrap_or_default();
            s.times(length).0
        }
    }
}

fn of_reading(target: &Target, r: &Reading) -> i64 {
    match target {
        Target::Length { .. } => r.length.0 << COST_SHIFT,
        Target::Delay { .. } => r.delay.0,
    }
}

pub fn reading(world: &World, medium: &Medium, signal: &Signal, length: &dyn Fn(u32) -> Cost) -> Reading {
    let lines: Vec<u32> = signal.lines.iter().filter_map(|l| world.run_of(*l)).collect();
    let (mut total, mut delay) = (0, 0);
    let mut vias: Vec<(u32, usize, usize)> = Vec::new();
    for &line in &lines {
        let run = &world.runs[line as usize];
        let on = length(line);
        total += on;
        delay += medium
            .slowness
            .get(run.layer)
            .copied()
            .unwrap_or_default()
            .times(on)
            .0;
        for via in run.ends.into_iter().flatten() {
            match vias.iter_mut().find(|v| v.0 == via) {
                Some(v) => (v.1, v.2) = (v.1.min(run.layer), v.2.max(run.layer)),
                None => vias.push((via, run.layer, run.layer)),
            }
        }
    }
    for (_, from, to) in vias {
        if let (Some(a), Some(b)) = (medium.depth.get(from), medium.depth.get(to)) {
            let barrel = (b.0 - a.0).abs() << COST_SHIFT;
            total += barrel;
            delay += medium.barrel.times(barrel).0;
        }
    }
    Reading {
        length: Nm(((total + (1 << (COST_SHIFT - 1))) >> COST_SHIFT) + signal.added.length.0),
        delay: Delay(delay + signal.added.delay.0),
    }
}

impl<'a> Tuner<'_, 'a> {
    fn path(&self, line: u32) -> Vec<Vertex> {
        self.paths
            .iter()
            .find(|p| p.0 == line)
            .map_or_else(|| self.world.runs[line as usize].path.vertices(), |p| p.1.clone())
    }

    fn reading(&self, signal: &Signal) -> Reading {
        reading(self.world, &self.request.medium, signal, &|line| {
            course_length(&self.path(line))
        })
    }

    fn line(&self, line: u32) -> Line {
        let run = &self.world.runs[line as usize];
        Line {
            key: run.key,
            net: run.net,
            layer: run.layer,
            width: Nm(run.width),
            path: self.path(line),
            fixed: run.fixed,
        }
    }

    fn id(&self, line: u32) -> super::super::LineId {
        let run = &self.world.runs[line as usize];
        super::super::LineId {
            key: run.key,
            part: run.part,
        }
    }

    fn placed(&self, signal: &[&Signal], lines: Vec<u32>, shun: Option<Vec<Point2>>) -> Option<Placed> {
        let geometry: Vec<Line> = lines.iter().map(|l| self.line(*l)).collect();
        if geometry.iter().any(|l| l.fixed || l.width.0 <= 0) {
            return None;
        }
        let strand = Strand::new(&geometry, &self.request.style)?;
        // Some line of the signals has a stretch: only stretches count.
        let ours: Vec<_> = self
            .request
            .stretches
            .iter()
            .filter(|s| signal.iter().any(|g| g.lines.contains(&s.line)))
            .collect();
        let axis: Vec<Point2> = geometry[0].path.iter().map(|v| v.at).collect();
        let mut spans = Vec::new();
        for s in &ours {
            if lines.iter().any(|l| self.id(*l) == s.line)
                && let (Some(a), Some(b)) = (nearest_place(&axis, s.from), nearest_place(&axis, s.to))
            {
                spans.push((a.min(b), a.max(b)));
            }
        }
        let open = strand
            .hosts
            .iter()
            .map(|h| {
                if ours.is_empty() {
                    return Some((h.lo, h.hi));
                }
                let i = h.segments[0];
                spans.iter().find_map(|(a, b)| {
                    let lo = if a.0 == i { a.1.max(h.lo) } else { h.lo };
                    let hi = if b.0 == i { b.1.min(h.hi) } else { h.hi };
                    ((a.0..=b.0).contains(&i) && lo < hi).then_some((lo, hi))
                })
            })
            .collect();
        Some(Placed {
            courses: strand.bases.iter().map(|b| segments(b)).collect(),
            strand,
            lines,
            lobes: Vec::new(),
            partner: Vec::new(),
            open,
            shun,
        })
    }

    /// Whether a lobe alone on its run keeps every distance.
    fn fits(&self, p: &Placed, host: &Host, lobe: &Lobe, taken: &[Taken]) -> bool {
        let spacing = self.request.style.spacing.0.max(0);
        let Some(pieces) = p.strand.piece(host, std::slice::from_ref(lobe)) else {
            return false;
        };
        let nets: Vec<(Net, u64)> = p
            .lines
            .iter()
            .map(|l| {
                let run = &self.world.runs[*l as usize];
                (run.net, run.key)
            })
            .collect();
        for (k, piece) in pieces.iter().enumerate() {
            let run = &self.world.runs[p.lines[k] as usize];
            let who = [nets[k]];
            let bits = bits(piece);
            let ends: Vec<Point2> = piece.iter().map(|v| v.at).collect();
            // What of the lines themselves, and of lobes elsewhere on them, is near at all.
            let area = around(&ends, spacing + 2 * (run.width + CHORD_EXTRA));
            let mut own: Vec<(Point2, Point2, i64)> = Vec::new();
            for (m, course) in p.courses.iter().enumerate() {
                let rest = course.iter().filter(|s| s.0 != host.segments[m]);
                own.extend(rest.map(|s| (s.1, s.2, p.strand.widths[m])));
            }
            let elsewhere = taken.iter().filter(|t| t.layer == run.layer);
            own.extend(elsewhere.map(|t| (t.a, t.b, t.width)));
            own.retain(|s| boxes_touch(area, around(&[s.0, s.1], s.2)));
            for bit in &bits {
                let width = run.width + extra(bit);
                let mover = Mover {
                    kind: Kind::Track,
                    layer: run.layer,
                    width,
                    who: &who,
                    owner: Some(Owner::Line(p.lines[k])),
                    touches: None,
                };
                if !self.piece_clear(p, &mover, &nets, bit, spacing) {
                    return false;
                }
                let near = |s: &(Point2, Point2, i64)| {
                    segs_within(
                        bit.a,
                        bit.b,
                        s.0,
                        s.1,
                        i128::from(spacing + (width + s.2 + 1) / 2),
                    )
                };
                if own.iter().any(near) {
                    return false;
                }
            }
        }
        // Nothing foreign is fenced in.
        let mut axis = Vec::new();
        lobe::course(
            self.request.style.shape,
            lobe,
            p.strand.pitch(host, lobe.left),
            &mut axis,
        );
        let ring: Vec<Point2> = axis.iter().map(|q| host.frame.at(q.x.0, q.y.0)).collect();
        let run = &self.world.runs[p.lines[0] as usize];
        let group = Mover {
            kind: Kind::Track,
            layer: run.layer,
            width: run.width,
            who: &nets,
            owner: Some(Owner::Line(p.lines[0])),
            touches: None,
        };
        self.view.nothing_inside(&group, &ring, Against::Everything)
    }

    fn piece_clear(
        &self,
        p: &Placed,
        mover: &Mover<'_>,
        nets: &[(Net, u64)],
        bit: &Bit,
        spacing: i64,
    ) -> bool {
        let grown = |by: i64| around(&[bit.a, bit.b], by);
        let half = mover.width / 2;
        let copper = grown(half + 1);
        let area = grown(half + 2 + spacing.max(self.view.rules.max_clearance().0));
        let mut clear = true;
        self.view
            .near(mover.layer, area, Against::Everything, |prim: &Prim| {
                let ours = matches!(prim.owner, Owner::Line(l) if p.lines.contains(&l));
                if !clear || ours {
                    return;
                }
                let near = spacing + (mover.width + prim.width + 1) / 2;
                let net = prim.copper.net;
                let need = if net.is_some() && net == mover.who[0].0 {
                    near
                } else {
                    let need = self.view.need(mover, copper, prim).unwrap_or(0);
                    if net.is_some() && nets.iter().any(|n| n.0 == net) {
                        need.max(near)
                    } else {
                        need
                    }
                };
                clear = !prim.within(self.world, bit.a, bit.b, need) || bit.arc_keeps(self.world, prim, need);
            });
        clear
    }

    /// The largest lobe from `at` on, up to `hi`: its size, or `None` when not even a small one fits.
    fn largest(
        &self,
        p: &Placed,
        host: &Host,
        (at, hi): (i64, i64),
        left: bool,
        folds: u32,
        taken: &[Taken],
    ) -> Option<Lobe> {
        let style = &self.request.style;
        let pitch = p.strand.pitch(host, left);
        let amplitude = match host.frame.direction() {
            // Not more than asked for: steps are rounded up.
            Some(d) if d & 1 == 1 => host.frame.steps(style.amplitude.0) - 1,
            _ => style.amplitude.0,
        };
        let room = hi - at - pitch.inner;
        let most = match style.shape {
            Shape::Accordion => amplitude,
            Shape::Sawtooth => amplitude.min(room / 2),
            Shape::Trombone if folds == 0 => amplitude,
            Shape::Trombone => lobe::folded(folds, pitch) + room,
        };
        let run = host.frame.steps(p.strand.widths[0]);
        let least = run.max(p.strand.least(host));
        if room < 0 || most < least {
            return None;
        }
        let try_size = |size: i64| {
            let lobe = Lobe {
                segment: host.segments[0],
                at,
                left,
                size,
                folds,
            };
            self.fits(p, host, &lobe, taken).then_some(lobe)
        };
        if let Some(lobe) = try_size(most) {
            return Some(lobe);
        }
        let mut best = try_size(least)?;
        let mut too_much = most;
        while too_much - best.size > FINE {
            let size = i64::midpoint(best.size, too_much);
            match try_size(size) {
                Some(lobe) => best = lobe,
                None => too_much = size,
            }
        }
        Some(best)
    }

    /// What a lobe adds to the first line, in value.
    fn gain(&self, p: &Placed, host: &Host, lobe: &Lobe) -> i64 {
        let Some(pieces) = p.strand.piece(host, std::slice::from_ref(lobe)) else {
            return 0;
        };
        let (Some(piece), Some(line)) = (pieces.first(), p.lines.first()) else {
            return 0;
        };
        let (Some(a), Some(b)) = (piece.first(), piece.last()) else {
            return 0;
        };
        let layer = self.world.runs[*line as usize].layer;
        value(
            self.request,
            layer,
            course_length(piece) - super::super::exact::length(a.at, b.at),
        )
    }

    /// The best lobe that begins where `room` does.
    fn best(
        &self,
        p: &Placed,
        host: &Host,
        room: (i64, i64),
        left: bool,
        need: i64,
        taken: &[Taken],
    ) -> Option<(i64, Lobe)> {
        let pitch = p.strand.pitch(host, left);
        let folds = match self.request.style.shape {
            Shape::Trombone => {
                (host.frame.steps(self.request.style.amplitude.0) / lobe::folded(1, pitch)).min(FOLDS)
            }
            _ => 0,
        };
        let mut best: Option<(i64, Lobe)> = None;
        for folds in 0..=u32::try_from(folds).unwrap_or(0) {
            let Some(lobe) = self.largest(p, host, room, left, folds, taken) else {
                continue;
            };
            let gain = self.gain(p, host, &lobe);
            if best.is_none_or(|b| gain > b.0) {
                best = Some((gain, lobe));
            }
            if gain >= need {
                break;
            }
        }
        best.filter(|b| b.0 > 0)
    }

    /// Which sides lobes may stand on over a run, the preferred one first.
    fn sides(&self, p: &Placed, host: &Host) -> Vec<bool> {
        if let Some(partner) = &p.shun {
            let mid = host.frame.at(i64::midpoint(host.lo, host.hi), 0);
            if let Some((i, k)) = nearest_place(partner, mid) {
                let q = super::super::exact::along(partner[i], partner[i + 1], k);
                let (a, b) = (host.frame.at(0, 0), host.frame.at(host.frame.len(), 0));
                return vec![Point2::orientation(a, b, q).is_lt()];
            }
        }
        match self.request.style.side {
            Side::Left => vec![true],
            Side::Right => vec![false],
            Side::Both => vec![true, false],
        }
    }

    /// Fills the strands with lobes until `enough` says so.
    fn fill(&self, strands: &mut [Placed], need: i64, enough: &dyn Fn(&[Placed]) -> bool) {
        let mut taken: Vec<Taken> = Vec::new();
        let mut got = 0;
        for s in 0..strands.len() {
            for h in 0..strands[s].strand.hosts.len() {
                let host = strands[s].strand.hosts[h];
                let Some((lo, hi)) = strands[s].open[h] else {
                    continue;
                };
                let one = strands[s].strand.one(&host.frame);
                // The partner turns off up to its distance before the first line, with a wider corner.
                let margin = one + 2 * host.offset.abs();
                let (mut at, hi) = (lo.max(host.lo + margin), hi.min(host.hi - margin));
                let sides = self.sides(&strands[s], &host);
                let mut last: Option<(bool, i64)> = None;
                let first = strands[s].lobes.len();
                while at < hi {
                    let p = &strands[s];
                    let mut best: Option<(i64, Lobe)> = None;
                    for &left in &sides {
                        // Right where the last one ends only on the other side.
                        let from = last.map_or(at, |(side, end)| {
                            let apart = end
                                + p.strand
                                    .pitch(&host, left)
                                    .outer
                                    .max(p.strand.pitch(&host, side).outer);
                            let joined =
                                side != left && at == end && self.request.style.shape != Shape::Trombone;
                            if joined { at } else { at.max(apart) }
                        });
                        if from != at {
                            continue;
                        }
                        let found = self.best(p, &host, (at, hi), left, need - got, &taken);
                        let turn = last.is_some_and(|l| l.0 != left);
                        if let Some(f) = found
                            && best.is_none_or(|b| f.0 > b.0 || (f.0 == b.0 && turn))
                        {
                            best = Some(f);
                        }
                    }
                    let Some((gain, lobe)) = best else {
                        at += (one / 4).max(1);
                        continue;
                    };
                    at = lobe::end(self.request.style.shape, &lobe, p.strand.pitch(&host, lobe.left));
                    last = Some((lobe.left, at));
                    got += gain;
                    strands[s].lobes.push(lobe);
                    if got >= need && enough(strands) {
                        return;
                    }
                }
                // Others of the signal keep away from this run's lobes.
                let p = &strands[s];
                if let Some(pieces) = p.strand.piece(&host, &p.lobes[first..]) {
                    for (k, piece) in pieces.iter().enumerate() {
                        let run = &self.world.runs[p.lines[k] as usize];
                        for w in Path::new(piece).points().windows(2) {
                            taken.push(Taken {
                                layer: run.layer,
                                a: w[0],
                                b: w[1],
                                width: run.width + CHORD_EXTRA,
                            });
                        }
                    }
                }
            }
        }
    }

    /// The value the lobes add per signal, the same strands for each of them.
    fn added(&self, strands: &[Placed]) -> Option<Vec<i64>> {
        let count = strands.iter().map(|p| p.lines.len()).max().unwrap_or(0);
        let mut out = vec![0; count];
        for p in strands.iter().filter(|p| !p.lobes.is_empty()) {
            for (k, path) in p.strand.build(&p.lobes)?.iter().enumerate() {
                let layer = self.world.runs[p.lines[k] as usize].layer;
                let more = course_length(path) - course_length(&p.strand.bases[k]);
                out[k] += value(self.request, layer, more);
            }
        }
        Some(out)
    }

    /// Lays lobes over `strands` so that no signal gets more than `needs` (one per line of a strand) and the
    /// one with the least need gets all of it.
    fn meander(&mut self, mut strands: Vec<Placed>, needs: &[i64]) {
        let least = needs.iter().copied().min().unwrap_or(0);
        if least <= 0 {
            return;
        }
        let within = |strands: &[Placed]| {
            self.added(strands)
                .is_none_or(|all| all.iter().zip(needs).all(|(a, need)| a <= need))
        };
        self.fill(&mut strands, least, &|s| !within(s));
        // All lobes get the same size, or what there is room for.
        let caps: Vec<(usize, usize, i64)> = strands
            .iter()
            .enumerate()
            .flat_map(|(s, p)| p.lobes.iter().enumerate().map(move |(l, lobe)| (s, l, lobe.size)))
            .collect();
        let resize = |strands: &mut [Placed], count: i64, total: i64| {
            for (i, &(s, l, cap)) in (0i64..).zip(&caps) {
                let size = if i < count {
                    total / count + i64::from(i < total % count)
                } else {
                    0
                };
                strands[s].lobes[l].size = size.min(cap);
            }
        };
        let most = caps.iter().map(|c| c.2).max().unwrap_or(0);
        let mut count = i64::try_from(caps.len()).unwrap_or(0);
        while count > 0 {
            // The largest total that is not too much.
            let (mut lo, mut hi) = (0, most * count + 1);
            while hi - lo > 1 {
                let mid = i64::midpoint(lo, hi);
                resize(&mut strands, count, mid);
                if within(&strands) { lo = mid } else { hi = mid }
            }
            resize(&mut strands, count, lo);
            if self.added(&strands).is_some_and(|a| a.iter().any(|v| *v > 0)) {
                break;
            }
            // Lobes this small have no room for their corners: fewer, larger ones.
            count -= 1;
        }
        for p in &mut strands {
            p.lobes = p
                .lobes
                .iter()
                .filter_map(|l| {
                    let host = &p.strand.hosts[p.strand.host_of(l)?];
                    let pitch = p.strand.pitch(host, l.left);
                    let size = lobe::settled(self.request.style.shape, l, pitch, p.strand.least(host));
                    (size > 0).then_some(Lobe { size, ..*l })
                })
                .collect();
        }
        for p in strands.into_iter().filter(|p| !p.lobes.is_empty()) {
            self.accept(p);
        }
    }

    /// Everything the line comes too close to by now; `coupled` are the lines of its strand.
    fn hits(&self, line: u32, path: &[Vertex], coupled: &[u32]) -> BTreeSet<Owner> {
        let run = &self.world.runs[line as usize];
        let who = [(run.net, run.key)];
        let mut out = BTreeSet::new();
        for bit in bits(path) {
            let mover = Mover {
                kind: Kind::Track,
                layer: run.layer,
                width: run.width + extra(&bit),
                who: &who,
                owner: Some(Owner::Line(line)),
                touches: None,
            };
            self.view
                .violations(&mover, bit.a, bit.b, Against::Everything, |prim, need| {
                    // Arcs of a pair are concentric at its gap; only as chords do they come nearer.
                    let arcs = match prim.owner {
                        Owner::Line(l) if coupled.contains(&l) => {
                            mover.width - run.width + prim.width - self.world.runs[l as usize].width
                        }
                        _ => 0,
                    };
                    let near = arcs == 0 || prim.within(self.world, bit.a, bit.b, need - arcs);
                    if near && !bit.arc_keeps(self.world, prim, need) {
                        out.insert(prim.owner);
                    }
                });
        }
        out
    }

    /// Takes the lobes over into the board, unless the whole breaks a distance its parts kept (a rule that
    /// holds in a region can).
    fn accept(&mut self, p: Placed) {
        let Some(paths) = p.strand.build(&p.lobes) else {
            return;
        };
        let coupled: Vec<u32> = p.lines.iter().chain(&p.partner).copied().collect();
        let before: Vec<BTreeSet<Owner>> = p
            .lines
            .iter()
            .zip(&p.strand.bases)
            .map(|(l, b)| self.hits(*l, b, &coupled))
            .collect();
        let kept = self.view.clone();
        for (line, path) in p.lines.iter().zip(&paths) {
            self.view.put_line(*line, Path::new(path), true);
        }
        let worse = |((l, path), b): ((&u32, &Vec<Vertex>), &BTreeSet<Owner>)| {
            !self.hits(*l, path, &coupled).is_subset(b)
        };
        if p.lines.iter().zip(&paths).zip(&before).any(worse) {
            self.view = kept;
            return;
        }
        for (line, path) in p.lines.iter().zip(paths) {
            self.paths.retain(|q| q.0 != *line);
            self.paths.push((*line, path));
        }
        self.meanders.push(Meander {
            lines: p.lines.iter().map(|l| self.id(*l)).collect(),
            style: self.request.style,
            lobes: p.lobes,
        });
    }

    fn runs(&self, signal: &Signal) -> Vec<u32> {
        signal
            .lines
            .iter()
            .filter_map(|l| self.world.run_of(*l))
            .collect()
    }

    fn need(&self, signal: &Signal, goal: i64) -> i64 {
        goal - of_reading(&self.request.target, &self.reading(signal))
    }

    /// A signal alone; with `partner` its lobes turn away from that one.
    fn single(&mut self, signal: &Signal, partner: Option<&Signal>, goal: i64) {
        let need = self.need(signal, goal);
        if need <= 0 {
            return;
        }
        let strands: Vec<Placed> = self
            .runs(signal)
            .into_iter()
            .filter_map(|line| {
                let layer = self.world.runs[line as usize].layer;
                let shun = partner.and_then(|other| {
                    let mid = self.path(line);
                    let mid = mid[mid.len() / 2].at;
                    self.runs(other)
                        .into_iter()
                        .filter(|l| self.world.runs[*l as usize].layer == layer)
                        .map(|l| self.path(l).iter().map(|v| v.at).collect::<Vec<_>>())
                        .min_by_key(|path| {
                            path.windows(2)
                                .map(|w| crate::route::geom::dist_sq_point_segment(mid, w[0], w[1]))
                                .min()
                        })
                });
                let mut both = vec![signal];
                both.extend(partner);
                let mut placed = self.placed(&both, vec![line], shun)?;
                placed.partner = partner.map_or_else(Vec::new, |p| self.runs(p));
                Some(placed)
            })
            .collect();
        self.meander(strands, &[need]);
    }

    /// A pair: what both need together, then each what it lacks alone. Where that leaves one without room for its own
    /// part, that part goes first: the lobes of both could stand on the whole run.
    fn pair(&mut self, signals: &[Signal; 2], goal: i64, tolerance: i64) {
        let before = (self.view.clone(), self.paths.clone(), self.meanders.clone());
        let lacks = |tuner: &Self| {
            let needs = signals.iter().map(|s| tuner.need(s, goal));
            needs.max().unwrap_or(0)
        };
        self.together(signals, goal);
        let left = lacks(self);
        if left <= tolerance {
            return;
        }
        let first = (
            std::mem::replace(&mut self.view, before.0),
            std::mem::replace(&mut self.paths, before.1),
            std::mem::replace(&mut self.meanders, before.2),
        );
        // Up to the longer of the two.
        let level = goal - self.need(&signals[0], goal).min(self.need(&signals[1], goal));
        let level = level.min(goal);
        self.single(&signals[0], Some(&signals[1]), level);
        self.single(&signals[1], Some(&signals[0]), level);
        self.together(signals, goal);
        if lacks(self) >= left {
            (self.view, self.paths, self.meanders) = first;
        }
    }

    fn together(&mut self, signals: &[Signal; 2], goal: i64) {
        let needs = [self.need(&signals[0], goal), self.need(&signals[1], goal)];
        let (mut strands, mut used) = (Vec::new(), Vec::new());
        if needs.iter().all(|n| *n > 0) {
            for a in self.runs(&signals[0]) {
                let layer = self.world.runs[a as usize].layer;
                // The line of the partner that runs beside this one the longest.
                let beside = self
                    .runs(&signals[1])
                    .into_iter()
                    .filter(|b| self.world.runs[*b as usize].layer == layer && !used.contains(b))
                    .filter_map(|b| {
                        let p = self.placed(&[&signals[0], &signals[1]], vec![a, b], None)?;
                        let long: i64 = p.strand.hosts.iter().map(|h| h.hi - h.lo).sum();
                        Some((long, b, p))
                    })
                    .max_by_key(|(long, b, _)| (*long, std::cmp::Reverse(*b)));
                if let Some((_, b, p)) = beside {
                    used.push(b);
                    strands.push(p);
                }
            }
            self.meander(strands, &needs);
        }
        self.single(&signals[0], Some(&signals[1]), goal);
        self.single(&signals[1], Some(&signals[0]), goal);
    }
}

fn signals(request: &Request) -> impl Iterator<Item = &Signal> {
    request.members.iter().flat_map(|m| match m {
        Member::Single(s) => std::slice::from_ref(s),
        Member::Pair { signals, .. } => &signals[..],
    })
}

fn differ(a: &Reading, b: &Reading, most: Quantity) -> bool {
    match most {
        Quantity::Length(max) => (a.length.0 - b.length.0).abs() > max.0,
        Quantity::Delay(max) => (a.delay.0 - b.delay.0).abs() > max.0,
    }
}

pub fn tune(world: &World, rules: &dyn Rules, request: &Request) -> Tuning {
    let mut plain = request.clone();
    if let Corner::Chamfer(c) | Corner::Round(c) = &mut plain.style.corner {
        *c = (*c).max(Nm::ZERO);
    }
    let request = &plain;
    let order: Vec<usize> = (0..request.members.len()).collect();
    let (first, open) = attempt(world, rules, request, &order);
    if open.is_empty() || open.len() == request.members.len() {
        return first;
    }
    // Who found no room goes first the second time.
    let mut order = order;
    order.sort_by_key(|i| !open.contains(i));
    let (second, still) = attempt(world, rules, request, &order);
    if still.len() < open.len() { second } else { first }
}

/// Tunes the members in `order`; also gives those that are not within their tolerance.
fn attempt(world: &World, rules: &dyn Rules, request: &Request, order: &[usize]) -> (Tuning, Vec<usize>) {
    let mut tuner = Tuner {
        world,
        view: View::new(world, rules),
        request,
        paths: Vec::new(),
        meanders: Vec::new(),
    };
    let before: Vec<Reading> = signals(request).map(|s| tuner.reading(s)).collect();
    let longest = before
        .iter()
        .map(|r| of_reading(&request.target, r))
        .max()
        .unwrap_or(0);
    let (goal, tolerance) = match request.target {
        Target::Length { to, tolerance } => (
            to.map_or(longest, |t| t.0 << COST_SHIFT),
            tolerance.0 << COST_SHIFT,
        ),
        Target::Delay { to, tolerance } => (to.map_or(longest, |t| t.0), tolerance.0),
    };
    let verdict = |r: &Reading| {
        let off = goal - of_reading(&request.target, r);
        if off > tolerance {
            Verdict::Short
        } else if off < -tolerance {
            Verdict::Long
        } else {
            Verdict::Met
        }
    };
    let good = |tuner: &Tuner<'_, '_>, m: &Member| match m {
        Member::Single(s) => verdict(&tuner.reading(s)) == Verdict::Met,
        Member::Pair {
            signals: [a, b],
            skew,
        } => {
            let (a, b) = (tuner.reading(a), tuner.reading(b));
            [a, b].iter().all(|r| verdict(r) == Verdict::Met) && !skew.is_some_and(|s| differ(&a, &b, s))
        }
    };
    for &i in order {
        let member = &request.members[i];
        if good(&tuner, member) {
            continue;
        }
        match member {
            Member::Single(s) => tuner.single(s, None, goal),
            Member::Pair { signals, .. } => tuner.pair(signals, goal, tolerance),
        }
    }
    let open: Vec<usize> = (0..request.members.len())
        .filter(|i| !good(&tuner, &request.members[*i]))
        .collect();
    let mut lines: Vec<_> = tuner
        .paths
        .iter()
        .map(|(l, p)| (tuner.id(*l), p.clone()))
        .collect();
    lines.sort_by_key(|l| l.0);
    let tuning = Tuning {
        signals: signals(request)
            .zip(before)
            .map(|(s, before)| {
                let after = tuner.reading(s);
                Tuned {
                    before,
                    after,
                    verdict: verdict(&after),
                }
            })
            .collect(),
        target: match request.target {
            Target::Length { .. } => Quantity::Length(Nm(goal >> COST_SHIFT)),
            Target::Delay { .. } => Quantity::Delay(Delay(goal)),
        },
        met: open.is_empty(),
        lines,
        meanders: tuner.meanders,
    };
    (tuning, open)
}
