//! `tune(..)`: the meanders of tracks, made anew from their nodes on every build. What is pinned and what is stated is the
//! course without lobes ([`Board::untuned`] keeps it for tools), so changing a target never touches a node.

use std::collections::BTreeMap;

use zap_base::diag::Diagnostic;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_geom::board::{Board, Footprints, codes};
use zap_geom::layers::Stackup;
use zap_model::{BoardLayout, Design, Path, TuneShape, TuneSide, TuneSpec};

use crate::board::RouteRules;
use crate::board::spacing::Spacing;
use crate::route::interactive::tune::{
    Corner, Medium, Member, Quantity, Request, Shape, Side, Signal, Stretch, Style, Target, Tuning, Verdict,
};
use crate::route::interactive::{LineId, Rules, Vertex, World, from_board};

/// The longest chord an arc is drawn with.
const CHORD: f64 = 50_000.0;

/// The lines of the copper `key` as they lie in `world`, along it.
pub fn lines_of(world: &World, key: u64) -> impl Iterator<Item = LineId> + '_ {
    world.line_ids().filter(move |l| l.key == key)
}

/// The points of a line, arcs as chords.
pub fn flat(path: &[Vertex]) -> Vec<Point2> {
    use zap_base::num::math::{atan2, cos, hypot, sin};
    use zap_base::num::round::round_f64_to_i64;
    let mut out: Vec<Point2> = Vec::with_capacity(path.len());
    for (i, v) in path.iter().enumerate() {
        out.push(v.at);
        let (Some(arc), Some(next)) = (v.arc, path.get(i + 1)) else {
            continue;
        };
        let from = |p: Point2| ((p.x.0 - arc.center.x.0) as f64, (p.y.0 - arc.center.y.0) as f64);
        let ((ax, ay), (bx, by)) = (from(v.at), from(next.at));
        let (radius, start) = (hypot(ax, ay), atan2(ay, ax));
        let mut sweep = atan2(by, bx) - start;
        let turn = core::f64::consts::TAU;
        if arc.clockwise && sweep > 0.0 {
            sweep -= turn;
        } else if !arc.clockwise && sweep < 0.0 {
            sweep += turn;
        }
        let count = round_f64_to_i64((radius * sweep.abs() / CHORD).ceil())
            .unwrap_or(1)
            .clamp(1, 64);
        for k in 1..count {
            let at = start + sweep * k as f64 / count as f64;
            let (Some(x), Some(y)) = (
                round_f64_to_i64(radius * cos(at)),
                round_f64_to_i64(radius * sin(at)),
            ) else {
                continue;
            };
            out.push(Point2::new(Nm(arc.center.x.0 + x), Nm(arc.center.y.0 + y)));
        }
    }
    out
}

/// The points of the copper `key` as it lies in `world`.
pub fn course(world: &World, key: u64) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::new();
    for line in lines_of(world, key).filter_map(|l| world.line(l)) {
        let points = flat(&line.path);
        let joined = out.last() == points.first();
        out.extend(points.into_iter().skip(usize::from(joined)));
    }
    out
}

/// How deep each copper layer lies, for the barrels of vias.
pub fn medium(stackup: &Stackup) -> Medium {
    let mut depth = Vec::new();
    let mut at = 0;
    for (i, layer) in stackup.layers().iter().enumerate() {
        if stackup.copper_position(i).is_some() {
            depth.push(Nm(at + layer.thickness.0 / 2));
        }
        at += layer.thickness.0;
    }
    Medium {
        depth,
        ..Medium::default()
    }
}

/// The question to the engine that `spec` stands for. `signal` gives the lines of a track in their order, each with the
/// span of the track it lies on.
pub fn request(
    spec: &TuneSpec,
    layout: &BoardLayout,
    world: &World,
    medium: Medium,
    signal: impl Fn(&Path) -> Vec<(LineId, usize)>,
) -> Option<Request> {
    let signals: Vec<(&Path, Vec<(LineId, usize)>)> = spec.tracks.iter().map(|t| (t, signal(t))).collect();
    if signals.is_empty() || signals.iter().any(|(_, lines)| lines.is_empty()) {
        return None;
    }
    let of = |i: usize| Signal {
        lines: signals[i].1.iter().map(|(l, _)| *l).collect(),
        ..Signal::default()
    };
    // The two tracks of a bundle of two are a pair and get their lobes together.
    let mut members = Vec::new();
    let mut done = vec![false; signals.len()];
    for i in 0..signals.len() {
        if std::mem::replace(&mut done[i], true) {
            continue;
        }
        let pair = layout.bundles.iter().find_map(|b| match b.members.as_slice() {
            [a, z] if a == signals[i].0 => Some(z),
            [a, z] if z == signals[i].0 => Some(a),
            _ => None,
        });
        let partner = pair.and_then(|p| signals.iter().position(|(t, _)| *t == p));
        members.push(match partner.filter(|j| !done[*j]) {
            Some(j) => {
                done[j] = true;
                Member::Pair {
                    signals: [of(i), of(j)],
                    skew: spec.skew.map(Quantity::Length),
                }
            }
            None => Member::Single(of(i)),
        });
    }
    let mut stretches = Vec::new();
    if let Some((from, to)) = &spec.between {
        let track = layout.tracks.iter().find(|t| t.path == *signals[0].0)?;
        let node = |name: &String| track.nodes.iter().position(|n| n.name == *name);
        let (a, b) = (node(from)?, node(to)?);
        for (line, span) in &signals[0].1 {
            if !(a.min(b)..a.max(b)).contains(span) {
                continue;
            }
            let path = world.line(*line)?.path;
            stretches.push(Stretch {
                line: *line,
                from: path.first()?.at,
                to: path.last()?.at,
            });
        }
        if stretches.is_empty() {
            return None;
        }
    }
    let width = world.line(signals[0].1[0].0).map_or(Nm::ZERO, |l| l.width);
    Some(Request {
        members,
        target: Target::Length {
            to: spec.to,
            tolerance: spec.tolerance,
        },
        style: Style {
            shape: match spec.shape {
                TuneShape::Trombone => Shape::Trombone,
                TuneShape::Accordion => Shape::Accordion,
                TuneShape::Sawtooth => Shape::Sawtooth,
            },
            amplitude: spec.amplitude,
            spacing: spec.spacing,
            corner: Corner::Chamfer(width),
            side: match spec.side {
                TuneSide::Both => Side::Both,
                TuneSide::Left => Side::Left,
                TuneSide::Right => Side::Right,
            },
        },
        stretches,
        medium,
    })
}

/// The lines of a track on a board, in the order of its spans.
fn signal(board: &Board, world: &World, path: &Path) -> Vec<(LineId, usize)> {
    let mut items: Vec<(usize, usize)> = board
        .copper
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.geometry, CopperGeometry::Track { .. }))
        .filter_map(|(i, c)| match &c.by {
            LaidBy::Track { path: p, span, .. } if p == path => Some((span.unwrap_or(0), i)),
            _ => None,
        })
        .collect();
    items.sort_unstable();
    let lines = |(span, i): (usize, usize)| lines_of(world, i as u64).map(move |l| (l, span));
    items.into_iter().flat_map(lines).collect()
}

/// A length for people, to the micrometre.
fn mm(v: Nm) -> String {
    format!("{:.3} mm", v.0 as f64 / 1e6)
}

/// What to say about a tuning that is not met.
fn unmet(spec: &TuneSpec, tuning: &Tuning) -> Option<Diagnostic> {
    if tuning.met {
        return None;
    }
    let target = match tuning.target {
        Quantity::Length(to) => to,
        Quantity::Delay(_) => Nm::ZERO,
    };
    let off = tuning.signals.iter().zip(&spec.tracks);
    let (tuned, track) = off
        .clone()
        .find(|(t, _)| t.verdict != Verdict::Met)
        .or(off.clone().next())?;
    let length = mm(tuned.after.length);
    let (what, hint) = match tuned.verdict {
        Verdict::Long => (
            format!("`{track}` is {length} long without any lobe"),
            "take a shorter way, or raise the target",
        ),
        Verdict::Short => (
            format!("`{track}` reaches {length} only: there is no room for more lobes"),
            "make room beside a straight run, raise `amplitude`, or lower `spacing`",
        ),
        Verdict::Met => (
            format!("the pair of `{track}` differs in length by more than its `skew`"),
            "give the shorter one room for a lobe of its own",
        ),
    };
    let message = format!("{what}; asked are {} ± {}", mm(target), mm(spec.tolerance));
    Some(
        Diagnostic::warning(codes::ROUTE_TUNE, spec.span, message)
            .with_path(track.to_string())
            .with_hint(hint),
    )
}

/// Gives the tracks on `board`, which has no pours yet, the lobes `layout` asks for.
pub(crate) fn lay(
    design: &Design,
    board: &mut Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    rules: &RouteRules,
) -> Vec<Diagnostic> {
    if layout.tunes.is_empty() {
        return Vec::new();
    }
    let (parts, nets) = from_board(design, board, layout, footprints, rules, |_| false);
    let spacing = Spacing::of(design, layout, &nets, rules, None, board);
    let mut world = World::new(parts);
    let mut said = Vec::new();
    let mut changed: BTreeMap<u64, ()> = BTreeMap::new();
    for spec in &layout.tunes {
        let mut spec = spec.clone();
        let first = layout
            .tracks
            .iter()
            .find(|t| spec.tracks.first() == Some(&t.path));
        if first.is_some_and(|t| board.placements.is_mirrored(&t.instance)) {
            spec.side = match spec.side {
                TuneSide::Left => TuneSide::Right,
                TuneSide::Right => TuneSide::Left,
                TuneSide::Both => TuneSide::Both,
            };
        }
        let spec = &spec;
        let of = |path: &Path| signal(board, &world, path);
        // Tracks without copper are reported by the router.
        let Some(asked) = request(spec, layout, &world, medium(&board.stackup), of) else {
            continue;
        };
        let tuning = world.tune(&spacing as &dyn Rules, &asked);
        changed.extend(tuning.lines.iter().map(|(l, _)| (l.key, ())));
        said.extend(unmet(spec, &tuning));
        world = world.with(&tuning.outcome());
    }
    for key in changed.into_keys() {
        let points = course(&world, key);
        let index = key as usize;
        let Some(CopperGeometry::Track { points: old, .. }) =
            board.copper.get_mut(index).map(|c| &mut c.geometry)
        else {
            continue;
        };
        let course = std::mem::replace(old, points);
        // Of a track with round corners it is there already.
        board.untuned.entry(index).or_insert(course);
    }
    said
}
