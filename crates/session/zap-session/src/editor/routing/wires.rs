//! The wires of a laid-out board for the routing tools: the copper of every track, and of every link the router laid, as
//! one chain from end to end. The engine moves lines between points that stay; what stays is decided here.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_build::Build;
use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_geom::board::{Board, PadCopper, pad_copper};

use zap_geom::board::joins::Terminal;
use zap_model::{BoardLayout, NodePos, Path, SpanMode, TrackNode, TrackSpec};
use zap_solvers::board::spacing::Spacing;
use zap_solvers::route::interactive::tune::Medium;
use zap_solvers::route::interactive::{BoardNets, Line, Parts, Vertex, World, from_board};

/// The keys of the runs of wires start here, below them are the indices of [`Board::copper`].
const RUNS: u64 = 1 << 32;

/// What a wire is in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// By its index in [`BoardLayout::tracks`].
    Track(usize),
    /// Laid by the router between two pins, for the `route` with this index.
    Link {
        route: Option<usize>,
        ends: (Terminal, Terminal),
    },
    /// Laid by the router from a pin to its pour.
    Fan { route: Option<usize>, pin: Terminal },
}

/// A corner of a wire as it lies on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stop {
    pub at: Point2,
    /// The node of the track that is here.
    pub node: Option<usize>,
}

/// The part of a wire on one layer with one width between two places that stay.
#[derive(Clone, Debug)]
pub(super) struct Run {
    /// Its key among the lines of the engine.
    pub key: u64,
    /// The position among the copper layers.
    pub layer: usize,
    pub width: Nm,
    pub stops: Vec<Stop>,
    /// The first span of the track on it.
    pub span: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Wire {
    pub origin: Origin,
    pub net: Option<String>,
    pub runs: Vec<Run>,
}

/// Everything the tools need of one laid-out board. Made once per board; a drag is computed from it alone.
pub(super) struct Wires {
    pub world: World,
    pub nets: BoardNets,
    pub spacing: Spacing,
    pub medium: Medium,
    pub all: Vec<Wire>,
    /// The wire and the run of a line, by its key.
    pub by_key: BTreeMap<u64, (usize, usize)>,
    /// The indices of the tracks that no tool changes, with the reason.
    pub shut: BTreeMap<usize, &'static str>,
    pub pads: Vec<PadCopper>,
    /// The indices in [`Board::copper`] of what is neither a wire nor poured.
    pub loose: Vec<usize>,
    /// The project's own files, for the names they use.
    pub texts: Vec<std::sync::Arc<str>>,
}

/// One piece of copper of a wire while it is put together.
struct Piece {
    span: usize,
    layer: usize,
    width: Nm,
    points: Vec<Point2>,
}

/// `pieces` in order, each turned so that it starts where the one before ends; `None` where they do not meet.
fn chained(mut pieces: Vec<Piece>) -> Option<Vec<Piece>> {
    let ends = |p: &Piece| Some((*p.points.first()?, *p.points.last()?));
    if let [first, second, ..] = pieces.as_mut_slice() {
        let ((_, last), (a, b)) = (ends(first)?, ends(second)?);
        if last != a && last != b {
            first.points.reverse();
        }
    }
    let mut at = ends(pieces.first()?)?.0;
    for piece in &mut pieces {
        let (a, b) = ends(piece)?;
        if a != at {
            if b != at {
                return None;
            }
            piece.points.reverse();
        }
        at = *piece.points.last()?;
    }
    Some(pieces)
}

/// Whether `text` has `wanted` as a name of its own.
pub(super) fn mentions(text: &str, wanted: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(wanted).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + wanted.len()..].chars().next();
        !before.is_some_and(|c| word(c) || c == '.') && !after.is_some_and(word)
    })
}

/// The texts of the project's own files.
pub(super) fn texts(build: &Build) -> Vec<std::sync::Arc<str>> {
    use zap_base::world::Root;
    let files = build.files().files().unwrap_or_default();
    let own = files.into_iter().filter(|f| {
        let path = build.world().path(*f);
        path.is_some_and(|p| p.root == Root::Project && p.path.to_string().ends_with(".zap"))
    });
    own.filter_map(|f| Some(build.world().source(f).ok()?.shared()))
        .collect()
}

/// An end of a track, which is no item of its path.
pub(super) fn is_end(node: &TrackNode) -> bool {
    node.name.is_empty() || matches!(node.pos, NodePos::Pad { .. } | NodePos::Junction { .. })
}

/// By track, the nodes that other statements name or that hang on something: they stay.
fn held(layout: &BoardLayout, texts: &[std::sync::Arc<str>]) -> Vec<BTreeSet<usize>> {
    let mut named: BTreeSet<(&Path, &str)> = BTreeSet::new();
    for track in &layout.tracks {
        for node in &track.nodes {
            if let NodePos::Junction { track, node } = &node.pos {
                named.insert((track, node));
            }
        }
    }
    for tune in &layout.tunes {
        if let (Some((a, b)), Some(track)) = (&tune.between, tune.tracks.first()) {
            named.extend([(track, a.as_str()), (track, b.as_str())]);
        }
    }
    let of = |track: &TrackSpec| {
        let name = track.path.last().map(ToString::to_string).unwrap_or_default();
        let stays = |node: &TrackNode| {
            is_end(node)
                || matches!(node.pos, NodePos::Relative { .. })
                || named.contains(&(&track.path, node.name.as_str()))
                || texts
                    .iter()
                    .any(|t| mentions(t, &format!("{name}.{}", node.name)))
        };
        let nodes = track.nodes.iter().enumerate();
        nodes.filter(|(_, n)| stays(n)).map(|(i, _)| i).collect()
    };
    layout.tracks.iter().map(|t| of(t)).collect()
}

/// Joins `pieces` to runs. `nodes` are the nodes of the track by the span they begin, `held` those that stay, `vias`
/// the places of the wire's vias.
fn runs(
    pieces: Vec<Piece>,
    nodes: usize,
    held: &BTreeSet<usize>,
    vias: &BTreeSet<Point2>,
    next: &mut u64,
) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    // Between two pieces of one span there is no node.
    let mut span = None;
    let count = pieces.len();
    for (i, piece) in pieces.into_iter().enumerate() {
        let node = (span != Some(piece.span) && nodes > 0).then_some(piece.span);
        span = Some(piece.span);
        let first = piece.points.first().copied();
        let joins = out.last().is_some_and(|r| {
            r.layer == piece.layer
                && r.width == piece.width
                && !node.is_some_and(|n| held.contains(&n))
                && !first.is_some_and(|p| vias.contains(&p))
        });
        if joins && let Some(run) = out.last_mut() {
            if let Some(last) = run.stops.last_mut() {
                last.node = node.or(last.node);
            }
        } else {
            if let (Some(run), Some(node)) = (out.last_mut(), node)
                && let Some(last) = run.stops.last_mut()
            {
                last.node = Some(node);
            }
            let node = node.or_else(|| out.last().and_then(|r| r.stops.last()?.node));
            out.push(Run {
                key: *next,
                layer: piece.layer,
                width: piece.width,
                stops: first.map(|at| Stop { at, node }).into_iter().collect(),
                span: piece.span,
            });
            *next += 1;
        }
        if let Some(run) = out.last_mut() {
            let rest = piece.points.into_iter().skip(1);
            run.stops.extend(rest.map(|at| Stop { at, node: None }));
            if i + 1 == count
                && nodes > 0
                && let Some(last) = run.stops.last_mut()
            {
                last.node = Some(nodes - 1);
            }
        }
    }
    out
}

/// The copper of one wire: each piece with its index in the copper of the board.
struct Laid {
    origin: Origin,
    net: Option<String>,
    pieces: Vec<(usize, Piece)>,
}
/// The pieces a wire is made of, by what it is.
fn pieces(board: &Board, untuned: bool) -> BTreeMap<usize, Laid> {
    let copper = board.stackup.copper();
    let mut out: BTreeMap<usize, Laid> = BTreeMap::new();
    let mut known: Vec<Origin> = Vec::new();
    for (index, item) in board.copper.iter().enumerate() {
        let CopperGeometry::Track { points, width } = &item.geometry else {
            continue;
        };
        let Some(layer) = copper.iter().position(|l| *l == item.layer) else {
            continue;
        };
        let (origin, span) = match &item.by {
            LaidBy::Track { index, span, .. } => (Origin::Track(*index), span.unwrap_or(0)),
            LaidBy::Router { route, ends, .. } => {
                let (route, ends) = (*route, ends.clone());
                (Origin::Link { route, ends }, 0)
            }
            LaidBy::FanOut { route, pin, .. } => {
                let (route, pin) = (*route, pin.clone());
                (Origin::Fan { route, pin }, 0)
            }
            _ => continue,
        };
        let at = known.iter().position(|o| *o == origin).unwrap_or_else(|| {
            known.push(origin.clone());
            known.len() - 1
        });
        let course = board.untuned.get(&index).filter(|_| untuned).unwrap_or(points);
        let piece = Piece {
            span,
            layer,
            width: *width,
            points: course.clone(),
        };
        let wire = out.entry(at).or_insert_with(|| Laid {
            origin,
            net: item.net.clone(),
            pieces: Vec::new(),
        });
        wire.pieces.push((index, piece));
    }
    out
}

impl Wires {
    pub fn of(build: &Build) -> Wires {
        let (elaborated, setup) = (build.elaborated(), build.setup());
        let (design, layout) = (&elaborated.design, &elaborated.layout);
        let board = &build.layout().board;
        let poured = |i: usize| matches!(board.copper.get(i).map(|c| &c.by), Some(LaidBy::Zone(_)));
        let (mut parts, nets) = from_board(design, board, layout, &setup.footprints, &setup.rules, poured);
        let spacing = Spacing::of(design, layout, &nets, &setup.rules, build.target(), board);
        let texts = texts(build);
        let held = held(layout, &texts);
        let mut shut = BTreeMap::new();
        for (i, track) in layout.tracks.iter().enumerate() {
            if track.cut.is_some() {
                shut.insert(i, "a `cut` is taken out of its copper");
            } else if !track.instance.is_root() && !is_alone(build, &track.instance) {
                shut.insert(
                    i,
                    "its module is used more than once, and every use has the same tracks",
                );
            }
        }
        let mut all: Vec<Wire> = Vec::new();
        let generated = |i: usize| board.copper.get(i).is_some_and(|c| c.by.is_generated());
        let loose = (0..board.copper.len()).filter(|i| !poured(*i) && !generated(*i));
        let mut loose: BTreeSet<usize> = loose.collect();
        let mut next = RUNS;
        for Laid { origin, net, pieces } in pieces(board, true).into_values() {
            let indices: BTreeSet<u64> = pieces.iter().map(|(i, _)| *i as u64).collect();
            let mut pieces: Vec<Piece> = pieces.into_iter().map(|(_, p)| p).collect();
            pieces.sort_by_key(|p| p.span);
            let none = BTreeSet::new();
            let (track, stays) = match &origin {
                Origin::Track(i) => (layout.tracks.get(*i), held.get(*i).unwrap_or(&none)),
                _ => (None, &none),
            };
            let whole = track.is_none_or(|t| is_whole(t, &pieces));
            let chain = chained(pieces).filter(|_| whole);
            let closed = matches!(origin, Origin::Track(i) if shut.contains_key(&i));
            let Some(chain) = chain.filter(|_| !closed) else {
                if let Origin::Track(i) = origin {
                    shut.entry(i).or_insert("not all of it is laid");
                }
                for line in &mut parts.lines {
                    line.fixed |= indices.contains(&line.key);
                }
                continue;
            };
            let vias = board.vias.iter().filter(|v| v.net == net).map(|v| v.at).collect();
            let nodes = track.map_or(0, |t| t.nodes.len());
            let runs = runs(chain, nodes, stays, &vias, &mut next);
            parts.lines.retain(|l| !indices.contains(&l.key));
            loose.retain(|i| !indices.contains(&(*i as u64)));
            let number = net.as_deref().and_then(|n| nets.number(n));
            parts.lines.extend(runs.iter().map(|r| Line {
                key: r.key,
                net: number,
                layer: r.layer,
                width: r.width,
                path: r.stops.iter().map(|s| Vertex::from(s.at)).collect(),
                fixed: false,
            }));
            fix_vias(&mut parts, &runs, stays);
            all.push(Wire { origin, net, runs });
        }
        let by_key = all.iter().enumerate();
        let by_key = by_key
            .flat_map(|(w, wire)| {
                wire.runs
                    .iter()
                    .enumerate()
                    .map(move |(r, run)| (run.key, (w, r)))
            })
            .collect();
        Wires {
            world: World::new(parts),
            nets,
            spacing,
            medium: zap_solvers::board::tune::medium(&board.stackup),
            all,
            by_key,
            shut,
            pads: pad_copper(design, board, &setup.footprints),
            loose: loose.into_iter().collect(),
            texts,
        }
    }

    /// The wire of a track.
    pub fn of_track(&self, index: usize) -> Option<usize> {
        self.all.iter().position(|w| w.origin == Origin::Track(index))
    }
}

/// Whether every span of a track has copper, or is a manual one of no length.
fn is_whole(track: &TrackSpec, pieces: &[Piece]) -> bool {
    track.spans.iter().enumerate().all(|(i, span)| {
        let laid = pieces.iter().any(|p| p.span == i);
        laid || matches!(&span.mode, SpanMode::Manual(v) if v.is_empty())
    })
}

/// A via at a node that stays stays too.
fn fix_vias(parts: &mut Parts, runs: &[Run], held: &BTreeSet<usize>) {
    let stays: BTreeSet<Point2> = runs
        .iter()
        .flat_map(|r| &r.stops)
        .filter(|s| s.node.is_some_and(|n| held.contains(&n)))
        .map(|s| s.at)
        .collect();
    for via in &mut parts.vias {
        via.fixed |= stays.contains(&via.at);
    }
}

/// Whether no other instance has the module of this one.
fn is_alone(build: &Build, instance: &Path) -> bool {
    let instances = build.elaborated().design.instances();
    let of = |p: &Path| instances.get(p).map(|i| i.type_name());
    let own = of(instance);
    own.is_some() && instances.keys().filter(|p| of(p) == own).count() == 1
}
