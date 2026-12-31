//! Drags over a board: the pointer moves as a hand would move it, every position is one call.

use std::time::{Duration, Instant};

use zap_base::num::{Nm, Point2};
use zap_solvers::route::interactive::{
    Action, Bundle, Head, Kind, LineId, Member, Mode, Options, Outcome, SolidShape, Status, ViaId, ViaSpec,
    World,
};

use super::boards::{Bench, Random};
use zap_solvers::route::interactive::tune::{
    Corner, Medium, Member as Tuned, Request, Shape, Side, Signal, Style, Target, line_length,
};

/// Pointer positions per drag, 0.25 mm apart: a move of a fast hand at 60 frames a second.
pub const MOVES: i64 = 60;
const STEP: i64 = 250_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    Route(u8),
    RouteWithVia,
    Pair,
    Segment,
    Via,
}

pub const TOOLS: [(&str, Tool); 8] = [
    ("route walkaround", Tool::Route(0)),
    ("route shove", Tool::Route(1)),
    ("route hug", Tool::Route(2)),
    ("route highlight", Tool::Route(3)),
    ("route shove + via", Tool::RouteWithVia),
    ("pair shove", Tool::Pair),
    ("segment shove", Tool::Segment),
    ("via shove", Tool::Via),
];

/// The tools that draw new copper, for the drags with an [`Aim`].
pub const NEW: [(&str, Tool); 4] = [TOOLS[0], TOOLS[1], TOOLS[2], TOOLS[5]];
const MODES: [Mode; 4] = [Mode::Walkaround, Mode::Shove, Mode::Hug, Mode::Highlight];

/// One drag: what is dragged, from where.
fn action(bench: &Bench, tool: Tool, random: &mut Random) -> Option<(Action, Point2)> {
    let lines: Vec<LineId> = bench.world.line_ids().collect();
    match tool {
        Tool::Route(_) | Tool::RouteWithVia => {
            let start = bench.starts[random.below(bench.starts.len())];
            let head = Head {
                key: 1 << 40,
                net: start.net,
                layer: start.layer,
                width: bench.width,
                from: start.at,
                via: (tool == Tool::RouteWithVia).then_some(ViaSpec {
                    key: 1 << 40,
                    diameter: bench.via.0,
                    drill: bench.via.1,
                    from: 0,
                    to: bench.world.layers() - 1,
                }),
            };
            Some((Action::Route(head), start.at))
        }
        Tool::Pair => {
            // Two neighbouring pads of different nets.
            let i = random.below(bench.starts.len().checked_sub(1)?);
            let (a, b) = (bench.starts[i], bench.starts[i + 1]);
            let member = |s: super::boards::Start, key: u64| Member {
                key,
                net: s.net,
                width: bench.width,
                from: s.at,
                to: None,
            };
            let apart = (a.at.x.0 - b.at.x.0).abs().max((a.at.y.0 - b.at.y.0).abs());
            (a.net != b.net && a.layer == b.layer && apart < 3_000_000).then(|| {
                let bundle = Bundle {
                    layer: a.layer,
                    members: vec![member(a, 1 << 40), member(b, (1 << 40) + 1)],
                    gaps: vec![bench.rules.copper],
                    max_uncoupled: None,
                };
                (Action::Bundle(bundle), a.at)
            })
        }
        Tool::Segment => {
            let line = lines[random.below(lines.len())];
            let path = bench.world.line(line)?.path;
            let vertex = random.below(path.len() - 1);
            let from = path[vertex].at.midpoint(path[vertex + 1].at);
            Some((Action::Segment { line, vertex }, from))
        }
        Tool::Via => {
            let vias = bench.world.vias();
            let via = vias.get(random.below(vias.len()))?;
            Some((Action::Via(ViaId(via.key)), via.at))
        }
    }
}

/// Where the pointer of a drag goes, relative to copper that is known to fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Aim {
    /// From a random pad to a random other one: often into closed ground.
    Random,
    /// The net's copper is gone; straight from the pad to another pad of the net on the same layer.
    Pad,
    /// The net's copper is gone; along the course it had from the pad, up to 0.3 mm beside it: there was a
    /// way for exactly this width, and now and then the pointer is on a neighbour.
    Channel,
}

/// The old course of a net from a pad on its layer, up to its next via or pad, and how wide the line was.
fn channel(bench: &Bench, start: super::boards::Start) -> Option<(Vec<Point2>, Nm)> {
    let world = &bench.world;
    let near = |p: Point2| (p.x.0 - start.at.x.0).abs().max((p.y.0 - start.at.y.0).abs()) <= 100_000;
    let mut best: Option<(Vec<Point2>, Nm)> = None;
    for line in world.line_ids().filter_map(|id| world.line(id)) {
        if line.net != start.net || line.layer != start.layer {
            continue;
        }
        let mut points: Vec<Point2> = line.path.iter().map(|v| v.at).collect();
        if near(*points.last()?) {
            points.reverse();
        }
        if near(points[0]) && best.as_ref().is_none_or(|(b, _)| b.len() < points.len()) {
            best = Some((points, line.width));
        }
    }
    best
}

fn length(points: &[Point2]) -> i64 {
    points
        .windows(2)
        .map(|w| (w[1].x.0 - w[0].x.0).abs().max((w[1].y.0 - w[0].y.0).abs()))
        .sum()
}

/// The point `at` nanometres along `points`, measured along the longer of x and y.
fn along(points: &[Point2], mut at: i64) -> Point2 {
    for w in points.windows(2) {
        let n = length(w).max(1);
        if at <= n {
            return w[0].lerp(w[1], i128::from(at), i128::from(n)).unwrap_or(w[1]);
        }
        at -= n;
    }
    points[points.len() - 1]
}

/// The way the pointer takes from a pad, and how wide the new copper is: a channel has room for what lay there, no more.
fn way(bench: &Bench, aim: Aim, start: super::boards::Start) -> Option<(Vec<Point2>, Nm)> {
    match aim {
        Aim::Random => None,
        Aim::Pad => {
            let same =
                |s: &&super::boards::Start| s.net == start.net && s.layer == start.layer && s.at != start.at;
            let to = bench.starts.iter().find(same)?.at;
            Some((vec![start.at, to], bench.width))
        }
        Aim::Channel => channel(bench, start).filter(|(c, _)| length(c) >= 1_000_000),
    }
}

/// Whether another pad stands between two: nobody draws a pair from such pads.
fn parted(bench: &Bench, a: Point2, b: Point2) -> bool {
    let middle = a.midpoint(b);
    bench.world.solids().iter().any(|s| match &s.shape {
        SolidShape::Polygon(ring) if s.kind == Kind::Pad => {
            let range = |v: fn(&Point2) -> i64| (ring.iter().map(v).min(), ring.iter().map(v).max());
            let ((x0, x1), (y0, y1)) = (range(|p| p.x.0), range(|p| p.y.0));
            x0 < Some(middle.x.0) && Some(middle.x.0) < x1 && y0 < Some(middle.y.0) && Some(middle.y.0) < y1
        }
        _ => false,
    })
}

/// Runs `drags` drags of a new line or pair toward `aim` and calls `f` for every pointer position.
fn run_toward(bench: &Bench, aim: Aim, tool: Tool, drags: usize, mut f: impl FnMut(Move<'_>)) {
    let mut random = Random::new(0x9e37_79b9);
    let options = Options {
        mode: match tool {
            Tool::Route(i) => MODES[usize::from(i)],
            _ => Mode::Shove,
        },
        ..Options::default()
    };
    let (mut done, mut tries) = (0, 0);
    while done < drags && tries < drags * 200 {
        tries += 1;
        let Some((mut action, from)) = action(bench, tool, &mut random) else {
            continue;
        };
        if let Action::Bundle(b) = &action
            && parted(bench, b.members[0].from, b.members[1].from)
        {
            continue;
        }
        let nets: Vec<u32> = match &action {
            Action::Bundle(b) => b.members.iter().filter_map(|m| m.net).collect(),
            Action::Route(h) => h.net.into_iter().collect(),
            _ => continue,
        };
        let Some(start) = bench
            .starts
            .iter()
            .find(|s| s.at == from && s.net == Some(nets[0]))
        else {
            continue;
        };
        let Some((way, width)) = way(bench, aim, *start) else {
            continue;
        };
        match &mut action {
            Action::Bundle(b) => b.members.iter_mut().for_each(|m| m.width = width),
            Action::Route(h) => h.width = width,
            _ => {}
        }
        done += 1;
        let world = &bench.world.without(&nets);
        let total = length(&way);
        for k in 1..=MOVES {
            let at = along(&way, total * k / MOVES);
            // From one side to the other and back three times.
            let sway = ((k * 6 + 30) % 120 - 60).abs() * 10_000 - 300_000;
            let pointer = Point2::new(Nm(at.x.0 + sway), Nm(at.y.0 - sway));
            let (outcome, time) = timed(world, bench, &action, pointer, &options);
            f(Move { time, outcome, world });
        }
    }
}

pub struct Move<'w> {
    pub time: Duration,
    pub outcome: Outcome,
    /// The board the drag runs on.
    pub world: &'w World,
}

/// Runs `drags` drags with `tool` and calls `f` for every pointer position.
pub fn run(bench: &Bench, aim: Aim, tool: Tool, drags: usize, f: impl FnMut(Move<'_>)) {
    match aim {
        Aim::Random => run_random(bench, tool, drags, f),
        _ => run_toward(bench, aim, tool, drags, f),
    }
}

fn run_random(bench: &Bench, tool: Tool, drags: usize, mut f: impl FnMut(Move<'_>)) {
    let mut random = Random::new(0x1234_5678);
    let options = Options {
        mode: match tool {
            Tool::Route(i) => MODES[usize::from(i)],
            _ => Mode::Shove,
        },
        ..Options::default()
    };
    let mut done = 0;
    let mut tries = 0;
    while done < drags && tries < drags * 50 {
        tries += 1;
        let Some((action, from)) = action(bench, tool, &mut random) else {
            continue;
        };
        done += 1;
        // A pair is routed anew: its old copper is gone.
        let ripped = match &action {
            Action::Bundle(b) => {
                let nets: Vec<u32> = b.members.iter().filter_map(|m| m.net).collect();
                Some(bench.world.without(&nets))
            }
            _ => None,
        };
        let world = ripped.as_ref().unwrap_or(&bench.world);
        // A slightly bent way in any direction; dragging existing copper stays within a few millimetres.
        let to = bench.starts[random.below(bench.starts.len())].at;
        let (dx, dy) = (to.x.0 - from.x.0, to.y.0 - from.y.0);
        let far = dx.abs().max(dy.abs()).max(1);
        let short = matches!(tool, Tool::Segment | Tool::Via);
        let step = if short { STEP / 5 } else { STEP };
        for k in 1..=MOVES {
            let sway = (k % 20 - 10).abs() * step / 10;
            let pointer = Point2::new(
                Nm(from.x.0 + dx * (k * step) / far + sway),
                Nm(from.y.0 + dy * (k * step) / far - sway),
            );
            let (outcome, time) = timed(world, bench, &action, pointer, &options);
            f(Move { time, outcome, world });
        }
    }
}

/// One move and what it takes: the best of three, since other processes on the machine only ever add.
fn timed(
    world: &World,
    bench: &Bench,
    action: &Action,
    pointer: Point2,
    options: &Options,
) -> (Outcome, Duration) {
    let run = || {
        let start = Instant::now();
        let outcome = world.drag(&bench.rules, action, pointer, options);
        (outcome, start.elapsed())
    };
    let first = run();
    let time = (0..2).map(|_| run().1).fold(first.1, Duration::min);
    (first.0, time)
}

/// One tuning call per line of at least 5 mm, each to `percent` more than it has: the times, and how many met
/// their target.
pub fn tune(bench: &Bench, shape: Shape, percent: i64) -> (Tally, usize) {
    let (mut tally, mut met) = (Tally::default(), 0);
    for id in bench.world.line_ids() {
        let Some(line) = bench.world.line(id) else {
            continue;
        };
        let length = line_length(&line.path).0;
        if length < 5_000_000 {
            continue;
        }
        let request = Request {
            members: vec![Tuned::Single(Signal {
                lines: vec![id],
                ..Signal::default()
            })],
            target: Target::Length {
                to: Some(Nm(length + length * percent / 100)),
                tolerance: Nm(10_000),
            },
            style: Style {
                shape,
                amplitude: Nm(1_000_000),
                spacing: Nm(2 * bench.width.0),
                corner: Corner::Chamfer(Nm(100_000)),
                side: Side::Both,
            },
            stretches: Vec::new(),
            medium: Medium::default(),
        };
        let run = || {
            let start = Instant::now();
            let tuning = bench.world.tune(&bench.rules, &request);
            (tuning.met, start.elapsed())
        };
        let first = run();
        tally
            .times
            .push((0..2).map(|_| run().1).fold(first.1, Duration::min));
        met += usize::from(first.0);
    }
    (tally, met)
}

/// How the moves of one tool ended.
#[derive(Clone, Debug, Default)]
pub struct Tally {
    pub times: Vec<Duration>,
    pub reached: usize,
    pub short: usize,
    pub blocked: usize,
    pub fell_back: usize,
    pub pushed: usize,
}

impl Tally {
    pub fn add(&mut self, m: &Move<'_>) {
        self.times.push(m.time);
        match m.outcome.status {
            Status::Reached => self.reached += 1,
            Status::Short => self.short += 1,
            Status::Blocked => self.blocked += 1,
        }
        self.fell_back += usize::from(m.outcome.fell_back);
        self.pushed += m.outcome.lines.len() + m.outcome.moved_vias.len();
    }

    /// The time `percent` of the moves stay within, in milliseconds.
    pub fn percentile(&self, percent: usize) -> f64 {
        let mut times = self.times.clone();
        times.sort_unstable();
        let rank = (times.len() * percent).div_ceil(100).max(1) - 1;
        times.get(rank).map_or(0.0, |t| t.as_secs_f64() * 1e3)
    }
}
