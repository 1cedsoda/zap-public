//! Routing by hand ([`zap_protocol::Query::RouteDrag`]): what a drag of a tool would do to the board, and the operations
//! that write it. The engine is [`zap_solvers::route::interactive`]; here the board becomes its lines ([`wires`]) and its
//! answer source text ([`write`]).
//!
//! A drag is computed from the board alone, never from the one before. What the board costs to prepare is kept while it is
//! the same board ([`Routing`]), so a position of the pointer costs the engine only.

mod names;
mod wires;
mod write;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_build::Build;
use zap_geom::board::Board;
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy, Via, ViaMake};
use zap_geom::sketch::Frame;
use zap_model::{NodePos, Path, SpanMode, TuneShape, TuneSide, TuneSpec, ViaKind};
use zap_protocol::op::Operation;
use zap_protocol::query::{Query, QueryResult, RouteEnd};
use zap_protocol::routing::{
    LayerChange, LobeShape, PreviewLine, PreviewVia, RouteLeg, RouteLength, RouteMarker, RouteMode,
    RoutePreview, RouteStatus, RouteTool,
};
use zap_protocol::scene::{Tool, place};
use zap_rules::drc::moving::{Moving, Pads};
use zap_scene::Source;
use zap_solvers::board::tune::{flat, lines_of, request};
use zap_solvers::board::vias::ViaMenu;
use zap_solvers::route::interactive::tune::{Quantity, Signal, Verdict, line_length};
use zap_solvers::route::interactive::{
    Action, Bundle, Head, Line, LineId, Member, Mode, Options, Outcome, Posture, Status, Vertex, ViaId,
    ViaSpec, World,
};

use super::provenance::of_source;
use names::Names;
use wires::{Origin, Wire, Wires};
use write::{Course, Drilled, NewTrack, Side, Writer, is_on, mm, tidy};

/// The keys of what is drawn, above all others.
const DRAWN: u64 = 1 << 40;
/// How far beside the copper the pointer may be and still mean it.
const NEAR: Nm = Nm(150_000);
/// How far from the pointer the pads of a bundle's other nets are looked for.
const TOGETHER: i64 = 4_000_000;

/// What the tools keep between two positions of the pointer.
#[derive(Default)]
pub(crate) struct Routing {
    warm: Option<(Arc<zap_build::Layout>, Box<Prepared>)>,
}

impl std::fmt::Debug for Routing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Routing")
            .field("warm", &self.warm.is_some())
            .finish()
    }
}

/// One board, ready for drags.
struct Prepared {
    wires: Wires,
    /// The vias that can be made, by place.
    menu: ViaMenu,
    /// For the design rules.
    pads: Pads,
}

impl Prepared {
    fn of(build: &Build) -> Prepared {
        Prepared {
            wires: Wires::of(build),
            menu: ViaMenu::of(&build.layout().board, &build.setup().rules),
            pads: Pads::of(
                &build.elaborated().design,
                &build.layout().board,
                &build.setup().footprints,
            ),
        }
    }
}

impl Routing {
    /// The answer to a [`Query::RouteDrag`]; `None` for another query.
    pub fn answer(&mut self, build: &Build, query: &Query) -> Option<QueryResult> {
        let ask = Ask::of(query)?;
        if !build.elaborated().elaborated {
            return Some(QueryResult::RouteDrag(Box::new(RoutePreview::refused(
                "there is no design to route",
            ))));
        }
        let layout = build.layout();
        if !matches!(&self.warm, Some((of, _)) if Arc::ptr_eq(of, layout)) {
            self.warm = Some((Arc::clone(layout), Box::new(Prepared::of(build))));
        }
        let (_, prepared) = self.warm.as_ref()?;
        let drag = Drag::new(build, prepared, ask);
        let preview = drag.run().unwrap_or_else(RoutePreview::refused);
        Some(QueryResult::RouteDrag(Box::new(preview)))
    }
}

/// The arguments of the query.
#[derive(Clone, Copy)]
struct Ask<'q> {
    tool: RouteTool,
    from: &'q [RouteEnd],
    to: Option<&'q RouteEnd>,
    legs: &'q [RouteLeg],
    layer: Option<&'q str>,
    mode: RouteMode,
    flip: bool,
    width: Option<Nm>,
    gap: Option<Nm>,
    via: Option<(Nm, Nm)>,
    names: &'q [String],
    length: Option<Nm>,
    tolerance: Option<Nm>,
    shape: LobeShape,
    amplitude: Option<Nm>,
    spacing: Option<Nm>,
    finish: bool,
}

impl<'q> Ask<'q> {
    fn of(query: &'q Query) -> Option<Ask<'q>> {
        let Query::RouteDrag {
            tool,
            from,
            to,
            legs,
            layer,
            mode,
            flip,
            width_nm,
            gap_nm,
            via_nm,
            drill_nm,
            names,
            length_nm,
            tolerance_nm,
            shape,
            amplitude_nm,
            spacing_nm,
            finish,
        } = query
        else {
            return None;
        };
        let above = |v: &Option<i64>| v.filter(|v| *v > 0).map(Nm);
        Some(Ask {
            tool: *tool,
            from: from.as_deref().unwrap_or(&[]),
            to: to.as_ref(),
            legs: legs.as_deref().unwrap_or(&[]),
            layer: layer.as_deref(),
            mode: mode.unwrap_or_default(),
            flip: flip.unwrap_or(false),
            width: above(width_nm),
            gap: above(gap_nm),
            via: above(via_nm).zip(above(drill_nm)).filter(|(d, h)| h < d),
            names: names.as_deref().unwrap_or(&[]),
            length: above(length_nm),
            tolerance: tolerance_nm.filter(|v| *v >= 0).map(Nm),
            shape: shape.unwrap_or_default(),
            amplitude: above(amplitude_nm),
            spacing: above(spacing_nm),
            finish: finish.unwrap_or(false),
        })
    }
}

/// A copper layer by its position from the top, as the source names it.
pub(crate) fn layer_name(position: usize, layers: usize) -> String {
    match position {
        0 => "top".to_owned(),
        p if p + 1 == layers => "bottom".to_owned(),
        p => format!("inner({p})"),
    }
}

fn layer_position(name: &str, layers: usize) -> Result<usize, String> {
    let unknown = || format!("the board has no copper layer `{name}`");
    let position = match name.trim() {
        "top" => 0,
        "bottom" => layers.checked_sub(1).ok_or_else(unknown)?,
        inner => {
            let number = inner.strip_prefix("inner(").and_then(|n| n.strip_suffix(')'));
            number.and_then(|n| n.trim().parse().ok()).ok_or_else(unknown)?
        }
    };
    if position < layers {
        Ok(position)
    } else {
        Err(unknown())
    }
}

fn pair(p: Point2) -> (i64, i64) {
    (p.x.0, p.y.0)
}

/// Copper that a line starts or ends on.
#[derive(Clone, Debug)]
struct Touch {
    at: Point2,
    layers: Vec<usize>,
    net: Option<String>,
    width: Option<Nm>,
    on: On,
}

#[derive(Clone, Debug, PartialEq)]
enum On {
    Pin(Path),
    /// A wire, at any place along it.
    Wire(usize),
    /// Nothing that has a name.
    Nothing,
}

/// The wire under the pointer.
#[derive(Clone, Copy, Debug)]
enum Hit {
    Via(u64),
    Line { key: u64, at: Point2 },
}

/// A via that can be made at a place, with the positions of the copper layers it joins.
#[derive(Clone, Copy, Debug)]
struct Offer {
    kind: ViaKind,
    from: usize,
    to: usize,
    diameter: Nm,
    drill: Nm,
}

impl Offer {
    fn spec(self, key: u64) -> ViaSpec {
        ViaSpec {
            key,
            diameter: self.diameter,
            drill: self.drill,
            from: self.from,
            to: self.to,
        }
    }
}

/// A line that is drawn, over all its legs.
#[derive(Clone, Debug, Default)]
struct Drawn {
    net: Option<String>,
    legs: Vec<(usize, Nm, Vec<Point2>)>,
}

struct Drag<'a> {
    build: &'a Build,
    prepared: &'a Prepared,
    wires: &'a Wires,
    ask: Ask<'a>,
    /// The board after the legs that were put down.
    world: World,
    /// What the pointer does to it.
    last: Option<Outcome>,
    drawn: Vec<Drawn>,
    vias: Vec<(Option<String>, Drilled)>,
    /// The kind of the via that is put down.
    kind: ViaKind,
    /// The keys of lines and vias that may have moved.
    lines: BTreeSet<u64>,
    moved: BTreeSet<u64>,
}

impl<'a> Drag<'a> {
    fn new(build: &'a Build, prepared: &'a Prepared, ask: Ask<'a>) -> Drag<'a> {
        Drag {
            build,
            prepared,
            wires: &prepared.wires,
            ask,
            world: prepared.wires.world.clone(),
            last: None,
            drawn: Vec::new(),
            vias: Vec::new(),
            kind: ViaKind::Through,
            lines: BTreeSet::new(),
            moved: BTreeSet::new(),
        }
    }

    fn run(self) -> Result<RoutePreview, String> {
        match self.ask.tool {
            RouteTool::Route | RouteTool::MultiRoute => self.route(),
            RouteTool::Drag => self.pull(),
            RouteTool::Tune => self.tune(),
            RouteTool::Gloss => self.gloss(),
        }
    }

    fn options(&self) -> Options {
        Options {
            mode: match self.ask.mode {
                RouteMode::Walkaround => Mode::Walkaround,
                RouteMode::Shove => Mode::Shove,
                RouteMode::Hug => Mode::Hug,
                RouteMode::Highlight => Mode::Highlight,
            },
            posture: if self.ask.flip {
                Posture::Straight
            } else {
                Posture::Diagonal
            },
            ..Options::default()
        }
    }

    fn layers(&self) -> usize {
        self.world.layers()
    }

    fn asked_layer(&self) -> Result<Option<usize>, String> {
        self.ask
            .layer
            .map(|l| layer_position(l, self.layers()))
            .transpose()
    }

    fn name_of(&self, layer: usize) -> String {
        layer_name(layer, self.layers())
    }

    // ---- what is under the pointer ----------------------------------------------------------------------------------

    /// The copper of an end: of `net` alone where that is known.
    fn touch(&self, end: &RouteEnd, layer: Option<usize>, net: Option<&str>) -> Result<Touch, String> {
        let copper = self.build.layout().board.stackup.copper();
        let pad_layers = |pad: &zap_geom::board::PadCopper| -> Vec<usize> {
            let of = |l: &usize| copper.iter().position(|c| c == l);
            pad.layers.iter().filter_map(of).collect()
        };
        let pads = &self.wires.pads;
        match end {
            RouteEnd::Pin { path } => {
                let wanted = Path::parse(path).ok_or_else(|| format!("`{path}` is no design path"))?;
                let mut of_pin = pads.iter().filter(|p| p.pin.as_ref() == Some(&wanted));
                let pad = of_pin
                    .next()
                    .ok_or_else(|| format!("the board has no pad of `{path}`"))?;
                Ok(Touch {
                    at: pad.center,
                    layers: pad_layers(pad),
                    net: pad.net.clone(),
                    width: None,
                    on: On::Pin(wanted),
                })
            }
            RouteEnd::Point { x_nm, y_nm } => {
                let at = Point2::new(Nm(*x_nm), Nm(*y_nm));
                let fits = |of: &Option<String>| net.is_none() || of.as_deref() == net;
                let pad = pads.iter().find(|p| {
                    let on = |l| pad_layers(p).contains(&l);
                    p.pin.is_some() && layer.is_none_or(on) && fits(&p.net) && p.shape.contains(at)
                });
                let pad = pad.or_else(|| {
                    let any = |p: &&zap_geom::board::PadCopper| {
                        p.pin.is_some() && fits(&p.net) && p.shape.contains(at)
                    };
                    // To begin a line another layer than the one asked for is better than nothing.
                    pads.iter().find(any).filter(|_| net.is_none())
                });
                if let Some(pad) = pad
                    && let Some(pin) = &pad.pin
                {
                    return Ok(Touch {
                        at: pad.center,
                        layers: pad_layers(pad),
                        net: pad.net.clone(),
                        width: None,
                        on: On::Pin(pin.clone()),
                    });
                }
                Ok(match self.hit(at, layer, &fits) {
                    Some(Hit::Via(key)) => {
                        let via = self.world.vias().iter().find(|v| v.key == key);
                        let via = via.ok_or("the via is gone")?;
                        let wire = self.wire_at(via.at, via.net);
                        Touch {
                            at: via.at,
                            layers: (via.from..=via.to).collect(),
                            net: self.net(via.net),
                            width: None,
                            on: wire.map_or(On::Nothing, On::Wire),
                        }
                    }
                    Some(Hit::Line { key, at }) => {
                        let (wire, run) = self.wires.by_key.get(&key).copied().ok_or("the track is gone")?;
                        let run = &self.wires.all[wire].runs[run];
                        Touch {
                            at,
                            layers: vec![run.layer],
                            net: self.wires.all[wire].net.clone(),
                            width: Some(run.width),
                            on: On::Wire(wire),
                        }
                    }
                    None => Touch {
                        at,
                        layers: layer.map_or_else(|| (0..self.layers()).collect(), |l| vec![l]),
                        net: None,
                        width: None,
                        on: On::Nothing,
                    },
                })
            }
        }
    }

    fn net(&self, number: Option<u32>) -> Option<String> {
        self.wires.nets.names.get(number? as usize).cloned()
    }

    /// The wire that has a corner at `at`.
    fn wire_at(&self, at: Point2, net: Option<u32>) -> Option<usize> {
        let net = self.net(net);
        let has = |w: &Wire| w.net == net && w.runs.iter().any(|r| r.stops.iter().any(|s| s.at == at));
        self.wires.all.iter().position(has)
    }

    /// The via, else the nearest line at `at`: of `layer` first, then from the top.
    fn hit(&self, at: Point2, layer: Option<usize>, fits: &dyn Fn(&Option<String>) -> bool) -> Option<Hit> {
        let world = &self.wires.world;
        let dist = |a: Point2, b: Point2| zap_solvers::route::dist_sq_point_segment(at, a, b);
        let within = |sq: i128, half: Nm| sq <= i128::from(half.0 + NEAR.0).pow(2);
        let vias = world.vias().iter().filter(|v| fits(&self.net(v.net)));
        let vias = vias
            .map(|v| (dist(v.at, v.at), v))
            .filter(|(d, v)| within(*d, Nm(v.diameter.0 / 2 - NEAR.0)));
        if let Some((_, via)) = vias.min_by_key(|(d, v)| (*d, v.key)) {
            return Some(Hit::Via(via.key));
        }
        let mut best: Option<((bool, usize, i128), Hit)> = None;
        for wire in self.wires.all.iter().filter(|w| fits(&w.net)) {
            for run in &wire.runs {
                for pair in run.stops.windows(2) {
                    let (a, b) = (pair[0].at, pair[1].at);
                    let d = dist(a, b);
                    let rank = (layer.is_some_and(|l| l != run.layer), run.layer, d);
                    if within(d, Nm(run.width.0 / 2)) && best.as_ref().is_none_or(|(r, _)| rank < *r) {
                        let hit = Hit::Line {
                            key: run.key,
                            at: nearest(at, a, b),
                        };
                        best = Some((rank, hit));
                    }
                }
            }
        }
        best.map(|(_, hit)| hit)
    }

    // ---- drawing ----------------------------------------------------------------------------------------------------

    /// The width of new copper of a net.
    fn width(&self, touch: &Touch) -> Nm {
        if let Some(width) = self.ask.width.or(touch.width) {
            return width;
        }
        let layout = &self.build.elaborated().layout;
        let netlist = self.build.elaborated().design.netlist();
        let of = |r: &&zap_model::AutoRouteSpec| {
            let pin = r.net.as_ref();
            pin.and_then(|p| netlist.net_of(p))
                .is_some_and(|n| Some(&n.name) == touch.net.as_ref())
        };
        let routes = || layout.autoroutes.iter().rev();
        let own = routes().find(of).or_else(|| routes().find(|r| r.net.is_none()));
        own.and_then(|r| r.width)
            .unwrap_or(self.build.setup().rules.width)
    }

    /// The vias that can be made at `at` and have copper on `layer`, those over the fewest layers first.
    fn offers(&self, at: Point2, layer: usize) -> Vec<Offer> {
        let stackup = &self.build.layout().board.stackup;
        let position = |l: usize| stackup.copper_position(l);
        let offers = self.prepared.menu.at(at).filter_map(|(kind, via)| {
            let (from, to) = (position(via.from)?, position(via.to)?);
            let (diameter, drill) = self.ask.via.unwrap_or((via.diameter, via.drill));
            (from..=to).contains(&layer).then_some(Offer {
                kind: *kind,
                from,
                to,
                diameter,
                drill,
            })
        });
        offers.collect()
    }

    /// The via for a leg that goes on from `layer` to `to`.
    fn offer(&self, at: Point2, layer: usize, to: usize, kind: Option<&str>) -> Result<Offer, String> {
        let offers = self.offers(at, layer);
        let mut fitting = offers.iter().filter(|o| (o.from..=o.to).contains(&to));
        let found = match kind {
            Some(kind) => fitting.find(|o| o.kind.name() == kind),
            None => {
                let through = fitting.clone().find(|o| o.kind == ViaKind::Through);
                through.or_else(|| fitting.next())
            }
        };
        found.copied().ok_or_else(|| {
            format!(
                "no {} via can be made here from `{}` to `{}`",
                kind.unwrap_or("such"),
                self.name_of(layer),
                self.name_of(to)
            )
        })
    }

    /// The layers a via at `at` leads to from `layer`, each with the hole it takes, by layer and kind.
    fn changes(&self, at: Point2, layer: usize) -> Vec<LayerChange> {
        let offers = self.offers(at, layer);
        let mut out: Vec<LayerChange> = Vec::new();
        for to in (0..self.layers()).filter(|l| *l != layer) {
            for kind in ViaKind::ALL {
                let mut fitting = offers.iter().filter(|o| o.kind == kind);
                if let Some(offer) = fitting.find(|o| (o.from..=o.to).contains(&to)) {
                    out.push(LayerChange {
                        to: self.name_of(to),
                        span: (self.name_of(offer.from), self.name_of(offer.to)),
                        kind: kind.name().to_owned(),
                    });
                }
            }
        }
        out
    }
    fn route(mut self) -> Result<RoutePreview, String> {
        let asked = self.asked_layer()?;
        let starts: Vec<Touch> = self
            .ask
            .from
            .iter()
            .map(|e| self.touch(e, asked, None))
            .collect::<Result<_, _>>()?;
        let first = starts.first().ok_or("say where the line starts: `from`")?;
        if self.ask.tool == RouteTool::Route && starts.len() > 1 {
            return Err("`route` draws one line; `multi_route` draws several".to_owned());
        }
        if let Some(start) = starts.iter().find(|s| s.on == On::Nothing || s.net.is_none()) {
            let why = self.by_rule(start.at);
            return Err(why.unwrap_or_else(|| "a line starts on a pin or on copper of a net".to_owned()));
        }
        for (i, start) in starts.iter().enumerate() {
            if starts[..i].iter().any(|s| s.net == start.net) {
                return Err("the lines of `multi_route` are of different nets".to_owned());
            }
        }
        let mut layer = asked
            .filter(|l| first.layers.contains(l))
            .or_else(|| first.layers.first().copied())
            .ok_or("the pad has no copper")?;
        if let Some(other) = starts.iter().find(|s| !s.layers.contains(&layer)) {
            let net = other.net.clone().unwrap_or_default();
            return Err(format!(
                "`{net}` has no copper on `{}` there",
                self.name_of(layer)
            ));
        }
        let to = self.ask.to.ok_or("say where the pointer is: `to`")?;
        let goal = match (self.ask.tool, to) {
            (RouteTool::Route, to) => self.touch(to, None, first.net.as_deref())?,
            (_, RouteEnd::Pin { .. }) => self.touch(to, None, None)?,
            (_, to) => Touch {
                on: On::Nothing,
                ..self.touch(to, None, Some(""))?
            },
        };
        let multi = self.ask.tool == RouteTool::MultiRoute;
        let mut starts = starts;
        if multi {
            side_by_side(
                &mut starts,
                self.ask
                    .legs
                    .first()
                    .map_or(goal.at, |l| Point2::new(Nm(l.x_nm), Nm(l.y_nm))),
            );
        }
        let widths: Vec<Nm> = starts.iter().map(|s| self.width(s)).collect();
        self.drawn = starts
            .iter()
            .map(|s| Drawn {
                net: s.net.clone(),
                legs: Vec::new(),
            })
            .collect();
        let gap = self.gap(&starts);
        let mut heads: Vec<Point2> = starts.iter().map(|s| s.at).collect();
        let legs = self.ask.legs;
        let mut ends: Vec<Option<Touch>> = vec![None; starts.len()];
        for i in 0..=legs.len() {
            let leg = legs.get(i);
            let pointer = leg.map_or(goal.at, |l| Point2::new(Nm(l.x_nm), Nm(l.y_nm)));
            let down = leg.and_then(|l| l.via_to.as_deref());
            let next = down.map(|l| layer_position(l, self.layers())).transpose()?;
            let offer = next
                .filter(|n| *n != layer)
                .map(|n| self.offer(pointer, layer, n, leg.and_then(|l| l.via_kind.as_deref())))
                .transpose()?;
            let key = |m: usize| DRAWN + (i * starts.len() + m) as u64;
            let number = |s: &Touch| s.net.as_deref().and_then(|n| self.wires.nets.number(n));
            let via = offer.map(|o| o.spec(key(0)));
            self.kind = offer.map_or(ViaKind::Through, |o| o.kind);
            let action = if multi {
                if next.is_some() {
                    return Err(
                        "`multi_route` stays on its layer: end it and change layers line by line".to_owned(),
                    );
                }
                if leg.is_none() {
                    ends = self.landing(&starts, goal.at, layer);
                }
                Action::Bundle(Bundle {
                    layer,
                    members: (0..starts.len())
                        .map(|m| Member {
                            key: key(m),
                            net: number(&starts[m]),
                            width: widths[m],
                            from: heads[m],
                            to: ends[m].as_ref().map(|t| t.at),
                        })
                        .collect(),
                    gaps: vec![gap],
                    max_uncoupled: None,
                })
            } else {
                Action::Route(Head {
                    key: key(0),
                    net: number(&starts[0]),
                    layer,
                    width: widths[0],
                    from: heads[0],
                    via,
                })
            };
            let outcome = if pointer == heads[0] && !multi && next.is_some() {
                // Down where the line stands.
                self.drop_via(
                    &starts[0],
                    layer,
                    heads[0],
                    via.ok_or("the line is on that layer already")?,
                )?
            } else {
                self.world
                    .drag(&self.wires.spacing, &action, pointer, &self.options())
            };
            if outcome.status == Status::Blocked {
                if leg.is_some() {
                    return Err("there is no way to a corner that was put down".to_owned());
                }
                self.last = Some(outcome);
                break;
            }
            if next.is_some_and(|n| n != layer) && outcome.via.is_none() {
                return Err("there is no room for a via".to_owned());
            }
            let outcome =
                if self.ask.finish && !outcome.heads.is_empty() && self.ask.mode != RouteMode::Highlight {
                    self.world.commit(&self.wires.spacing, &outcome).1
                } else {
                    outcome
                };
            for (m, head) in outcome.heads.iter().enumerate() {
                let points = flat(&head.path);
                heads[m] = points.last().copied().unwrap_or(heads[m]);
                self.drawn[m].legs.push((layer, widths[m], points));
            }
            self.note(&outcome);
            if leg.is_some() {
                self.world = self.world.with(&outcome);
                layer = next.unwrap_or(layer);
            } else {
                self.last = Some(outcome);
            }
        }
        if !multi && goal.on != On::Nothing && heads.first() == Some(&goal.at) && goal.layers.contains(&layer)
        {
            ends = vec![Some(goal)];
        }
        let mut preview = self.preview()?;
        preview.net = starts[0].net.clone();
        preview.layer = Some(self.name_of(layer));
        preview.width_nm = widths[0].0;
        let number = preview.net.as_deref().and_then(|n| self.wires.nets.number(n));
        preview.clearance_nm = self.wires.spacing.of_net(number).0;
        if !multi {
            preview.changes = self.changes(heads[0], layer);
        }
        for drawn in &self.drawn {
            let along = |(_, _, points): &(usize, Nm, Vec<Point2>)| {
                line_length(&points.iter().copied().map(Vertex::from).collect::<Vec<_>>()).0
            };
            preview.lengths.push(RouteLength {
                track: drawn.net.clone().unwrap_or_default(),
                before_nm: 0,
                length_nm: drawn.legs.iter().map(along).sum(),
                target_nm: None,
                tolerance_nm: None,
                met: true,
            });
        }
        if self.ask.finish && preview.status != RouteStatus::Blocked {
            preview.ops = self.write(&starts, &ends, gap)?;
        }
        Ok(preview)
    }

    /// A via where the line already is.
    fn drop_via(&self, start: &Touch, layer: usize, at: Point2, via: ViaSpec) -> Result<Outcome, String> {
        let head = Head {
            key: via.key,
            net: start.net.as_deref().and_then(|n| self.wires.nets.number(n)),
            layer,
            width: self.width(start),
            from: at,
            via: Some(via),
        };
        // The engine draws lines: one there and back shows whether the via fits.
        let near = Point2::new(Nm(at.x.0 + 1_000), at.y);
        let mut out = self
            .world
            .drag(&self.wires.spacing, &Action::Route(head), near, &self.options());
        let via = out.via.as_mut().ok_or("there is no room for a via")?;
        via.at = at;
        out.heads.clear();
        out.status = Status::Reached;
        Ok(out)
    }
    /// The gap between the lines of a bundle.
    fn gap(&self, starts: &[Touch]) -> Nm {
        let number = |s: &Touch| s.net.as_deref().and_then(|n| self.wires.nets.number(n));
        let own = starts.iter().map(|s| self.wires.spacing.of_net(number(s))).max();
        self.ask.gap.or(own).unwrap_or(Nm::ZERO)
    }

    /// The pads near the pointer that the lines of a bundle end on: all of them, or none.
    fn landing(&self, starts: &[Touch], pointer: Point2, layer: usize) -> Vec<Option<Touch>> {
        let copper = self.build.layout().board.stackup.copper();
        let under = self
            .wires
            .pads
            .iter()
            .any(|p| p.pin.is_some() && p.shape.contains(pointer));
        let of = |start: &Touch| -> Option<Touch> {
            let On::Pin(from) = &start.on else { return None };
            let far = |p: Point2| (p.x.0 - pointer.x.0).abs().max((p.y.0 - pointer.y.0).abs());
            let pads = self.wires.pads.iter().filter(|p| {
                let there = copper.get(layer).is_some_and(|l| p.layers.contains(l));
                there
                    && p.net == start.net
                    && p.pin.as_ref().is_some_and(|pin| pin != from)
                    && far(p.center) <= TOGETHER
            });
            let pad = pads.min_by_key(|p| (far(p.center), p.pin.clone()))?;
            Some(Touch {
                at: pad.center,
                layers: vec![layer],
                net: pad.net.clone(),
                width: None,
                on: On::Pin(pad.pin.clone()?),
            })
        };
        let found: Vec<Option<Touch>> = starts.iter().map(of).collect();
        if under && found.iter().all(Option::is_some) {
            found
        } else {
            vec![None; starts.len()]
        }
    }

    // ---- moving -----------------------------------------------------------------------------------------------------

    fn pull(mut self) -> Result<RoutePreview, String> {
        let from = self.ask.from.first().ok_or("say what is dragged: `from`")?;
        let RouteEnd::Point { x_nm, y_nm } = from else {
            return Err("a drag starts at a point on a track or a via".to_owned());
        };
        let at = Point2::new(Nm(*x_nm), Nm(*y_nm));
        let Some(RouteEnd::Point { x_nm, y_nm }) = self.ask.to else {
            return Err("say where the pointer is: `to`, a point".to_owned());
        };
        let pointer = Point2::new(Nm(*x_nm), Nm(*y_nm));
        let layer = self.asked_layer()?;
        let hit = self.hit(at, layer, &|_| true).ok_or_else(|| self.closed(at))?;
        let (action, net, layer) = match hit {
            Hit::Via(key) => {
                let via = self
                    .world
                    .vias()
                    .iter()
                    .find(|v| v.key == key)
                    .ok_or("the via is gone")?;
                if via.fixed {
                    return Err("the via is held: a statement names it, or it hangs on a part".to_owned());
                }
                if self.wire_at(via.at, via.net).is_none() {
                    return Err(self.closed(at));
                }
                (Action::Via(ViaId(key)), via.net, layer.unwrap_or(0))
            }
            Hit::Line { key, .. } => {
                let (line, vertex, corner) = self.grip(key, at).ok_or("the track is gone")?;
                let of = self.world.line(line).ok_or("the track is gone")?;
                let action = if corner {
                    Action::Corner { line, vertex }
                } else {
                    Action::Segment { line, vertex }
                };
                (action, of.net, of.layer)
            }
        };
        let mut outcome = self
            .world
            .drag(&self.wires.spacing, &action, pointer, &self.options());
        if self.ask.finish && outcome.status != Status::Blocked && self.ask.mode != RouteMode::Highlight {
            // The shortest way would take back what was dragged.
            outcome.keep_course = true;
            outcome = self.world.commit(&self.wires.spacing, &outcome).1;
        }
        self.note(&outcome);
        self.last = Some(outcome);
        let mut preview = self.preview()?;
        preview.net = self.net(net);
        preview.layer = Some(self.name_of(layer));
        preview.clearance_nm = self.wires.spacing.of_net(net).0;
        if self.ask.finish && preview.status != RouteStatus::Blocked {
            preview.ops = self.write(&[], &[], Nm::ZERO)?;
        }
        Ok(preview)
    }

    /// Why nothing at `at` can be changed.
    fn closed(&self, at: Point2) -> String {
        let board = &self.build.layout().board;
        for item in &board.copper {
            let CopperGeometry::Track { points, width } = &item.geometry else {
                continue;
            };
            let reach = i128::from(width.0 / 2 + NEAR.0).pow(2);
            let near = |w: &[Point2]| zap_solvers::route::dist_sq_point_segment(at, w[0], w[1]) <= reach;
            if let LaidBy::Track { path, index, .. } = &item.by
                && points.windows(2).any(near)
                && let Some(why) = self.wires.shut.get(index)
            {
                return format!("`{path}` cannot be changed here: {why}");
            }
        }
        self.by_rule(at)
            .unwrap_or_else(|| "there is no track here".to_owned())
    }

    /// Why the copper at `at` is not moved by hand, if a rule made it.
    fn by_rule(&self, at: Point2) -> Option<String> {
        let board = &self.build.layout().board;
        let of = |by: &LaidBy| match by {
            LaidBy::Generated(index) => Some(*index),
            _ => None,
        };
        let is_on = |via: &&Via| {
            let reach = i128::from(via.diameter.0 / 2 + NEAR.0).pow(2);
            via.by.is_generated() && zap_solvers::route::dist_sq_point_segment(at, via.at, via.at) <= reach
        };
        let via = board.vias.iter().find(is_on).and_then(|v| of(&v.by));
        let drop = || {
            board.copper.iter().find_map(|c| match &c.geometry {
                CopperGeometry::Area(shape) if c.by.is_generated() && shape.contains(at) => of(&c.by),
                _ => None,
            })
        };
        let made = of_source(self.build, Source::Generated(via.or_else(drop)?))?;
        let place = place(&made.statement);
        Some(match made.tool? {
            Tool::Fence { .. } => format!(
                "this via is made by the fence at `{place}`: change that statement, or draw a track here and the via makes way"
            ),
            Tool::Stitching { .. } => format!(
                "this via is made by the stitching at `{place}`: change that statement, or draw a track here and the via makes way"
            ),
            _ => format!(
                "this teardrop is made by the statement at `{place}` and follows its track: drag the track"
            ),
        })
    }

    /// The corner or the segment of the line `key` at `at`.
    fn grip(&self, key: u64, at: Point2) -> Option<(LineId, usize, bool)> {
        let mut best: Option<(i128, LineId, usize, bool)> = None;
        for id in lines_of(&self.world, key) {
            let line = self.world.line(id)?;
            let count = line.path.len();
            let near = i128::from(line.width.0 * 3 / 4).pow(2);
            for (i, v) in line.path.iter().enumerate() {
                let sq = zap_solvers::route::dist_sq_point_segment(at, v.at, v.at);
                if i > 0 && i + 1 < count && sq <= near && best.is_none_or(|(d, ..)| sq < d) {
                    best = Some((sq, id, i, true));
                }
            }
        }
        if best.is_none() {
            for id in lines_of(&self.world, key) {
                let line = self.world.line(id)?;
                for (i, w) in line.path.windows(2).enumerate() {
                    let sq = zap_solvers::route::dist_sq_point_segment(at, w[0].at, w[1].at);
                    if best.is_none_or(|(d, ..)| sq < d) {
                        best = Some((sq, id, i, false));
                    }
                }
            }
        }
        best.map(|(_, id, i, corner)| (id, i, corner))
    }

    /// The wires `names` and `from` mean.
    fn chosen(&self) -> Result<Vec<usize>, String> {
        let layout = &self.build.elaborated().layout;
        let mut out: Vec<usize> = Vec::new();
        for name in self.ask.names {
            let mut found: Vec<usize> = Vec::new();
            if let Some(i) = layout.tracks.iter().position(|t| t.path.to_string() == *name) {
                found.extend(self.wires.of_track(i));
                if let (true, Some(why)) = (found.is_empty(), self.wires.shut.get(&i)) {
                    return Err(format!("`{name}` cannot be changed here: {why}"));
                }
            }
            if found.is_empty() {
                let of_net = self
                    .wires
                    .all
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| w.net.as_deref() == Some(name));
                found.extend(of_net.map(|(i, _)| i));
            }
            if found.is_empty() {
                return Err(format!("`{name}` is no track and no net with one"));
            }
            out.extend(found);
        }
        let layer = self.asked_layer()?;
        for end in self.ask.from {
            let touched = self.touch(end, layer, None)?;
            match touched.on {
                On::Wire(wire) => out.push(wire),
                _ => return Err(self.closed(touched.at)),
            }
        }
        let mut seen = BTreeSet::new();
        out.retain(|w| seen.insert(*w));
        if out.is_empty() {
            return Err("say which tracks: `names`, or a point on each in `from`".to_owned());
        }
        Ok(out)
    }

    fn gloss(mut self) -> Result<RoutePreview, String> {
        let chosen = self.chosen()?;
        let mut lines: Vec<LineId> = Vec::new();
        for wire in &chosen {
            for run in &self.wires.all[*wire].runs {
                lines.extend(lines_of(&self.world, run.key));
            }
        }
        let outcome = self.world.gloss(&self.wires.spacing, &lines);
        self.note(&outcome);
        self.last = Some(outcome);
        let mut preview = self.preview()?;
        preview.net = self.wires.all[chosen[0]].net.clone();
        if self.ask.finish {
            preview.ops = self.write(&[], &[], Nm::ZERO)?;
        }
        Ok(preview)
    }

    // ---- lengths ----------------------------------------------------------------------------------------------------

    fn tune(mut self) -> Result<RoutePreview, String> {
        let chosen = self.chosen()?;
        let layout = &self.build.elaborated().layout;
        let names = Names::new(&self.wires.texts);
        // Automatic copper gets a name first: a statement tunes tracks.
        let mut named: BTreeMap<usize, String> = BTreeMap::new();
        let paths: Vec<Path> = chosen
            .iter()
            .map(|w| match self.wires.all[*w].origin {
                Origin::Track(i) => layout.tracks[i].path.clone(),
                _ => {
                    let name = names.track(self.wires.all[*w].net.as_deref());
                    named.insert(*w, name.clone());
                    Path::root().child(name.as_str())
                }
            })
            .collect();
        let scope = |p: &Path| p.parent();
        if paths.iter().any(|p| scope(p) != scope(&paths[0])) {
            return Err("the tracks are of different modules; tune them where they are stated".to_owned());
        }
        let shape = match self.ask.shape {
            LobeShape::Accordion => TuneShape::Accordion,
            LobeShape::Trombone => TuneShape::Trombone,
            LobeShape::Sawtooth => TuneShape::Sawtooth,
        };
        let stated = layout
            .tunes
            .iter()
            .filter(|t| t.tracks.iter().any(|p| paths.contains(p)));
        let stated: Vec<&TuneSpec> = stated.collect();
        let low = shape == TuneShape::Sawtooth;
        let spec = TuneSpec {
            tracks: paths.clone(),
            to: self.ask.length,
            tolerance: self.ask.tolerance.unwrap_or(Nm(100_000)),
            skew: stated.first().and_then(|t| t.skew),
            shape,
            amplitude: self
                .ask
                .amplitude
                .unwrap_or(Nm(if low { 400_000 } else { 1_000_000 })),
            spacing: self.ask.spacing.unwrap_or(Nm(200_000)),
            side: TuneSide::Both,
            between: None,
            span: zap_base::diag::Span::DETACHED,
        };
        let lines = |path: &Path| -> Vec<(LineId, usize)> {
            let Some(at) = paths.iter().position(|p| p == path) else {
                return Vec::new();
            };
            let runs = self.wires.all[chosen[at]].runs.iter();
            runs.flat_map(|r| lines_of(&self.world, r.key).map(|l| (l, r.span)))
                .collect()
        };
        let asked = request(&spec, layout, &self.world, self.wires.medium.clone(), lines)
            .ok_or("the tracks have no copper yet")?;
        let tuning = self.world.tune(&self.wires.spacing, &asked);
        let target = match tuning.target {
            Quantity::Length(to) => Some(to.0),
            Quantity::Delay(_) => None,
        };
        // The engine takes the two of a pair together, so its signals may stand in another order.
        let signals = asked.members.iter().flat_map(|m| match m {
            zap_solvers::route::interactive::tune::Member::Single(s) => vec![s],
            zap_solvers::route::interactive::tune::Member::Pair { signals: [a, b], .. } => vec![a, b],
        });
        let track_of = |s: &Signal| -> Option<usize> {
            let key = s.lines.first()?.key;
            let (wire, _) = self.wires.by_key.get(&key)?;
            chosen.iter().position(|w| w == wire)
        };
        let mut lengths: Vec<(usize, RouteLength)> = signals
            .zip(&tuning.signals)
            .filter_map(|(signal, tuned)| {
                let at = track_of(signal)?;
                let length = RouteLength {
                    track: paths[at].to_string(),
                    before_nm: tuned.before.length.0,
                    length_nm: tuned.after.length.0,
                    target_nm: target,
                    tolerance_nm: Some(spec.tolerance.0),
                    met: tuned.verdict == Verdict::Met,
                };
                Some((at, length))
            })
            .collect();
        lengths.sort_by_key(|(at, _)| *at);
        let outcome = tuning.outcome();
        self.note(&outcome);
        self.last = Some(outcome);
        let mut preview = self.preview()?;
        preview.status = if tuning.met {
            RouteStatus::Reached
        } else {
            RouteStatus::Short
        };
        preview.net = self.wires.all[chosen[0]].net.clone();
        preview.lengths = lengths.into_iter().map(|(_, l)| l).collect();
        preview.tracks = paths.iter().map(ToString::to_string).collect();
        if self.ask.finish {
            preview.ops = self.write_tune(&spec, &stated, &chosen, &named, target.map(Nm), names)?;
        }
        Ok(preview)
    }

    fn write_tune(
        &self,
        spec: &TuneSpec,
        stated: &[&TuneSpec],
        chosen: &[usize],
        named: &BTreeMap<usize, String>,
        target: Option<Nm>,
        names: Names<'_>,
    ) -> Result<Vec<Operation>, String> {
        let texts = crate::editor::query::Texts::of(self.build);
        let writer = self.writer(names);
        let scope = spec.tracks[0].parent().unwrap_or_else(Path::root);
        let mut ops = Vec::new();
        for old in stated {
            ops.push(Operation::RemoveLayout {
                in_component: writer.module(&scope),
                statement: crate::editor::layout::statement_text(&texts, old.span),
            });
        }
        let (still, wires) = (BTreeMap::new(), named.keys().copied().collect());
        let mut marks = Marks::new();
        let links = self.links(&writer, &wires, named, &still, &mut marks)?;
        let tracks = marks.keys().copied().collect();
        ops.extend(self.tracks(&writer, &tracks, &BTreeSet::new(), &still, &marks)?);
        // A link that shares copper with another one is a track for its own stretch only: that gets what the whole way
        // is short of.
        let (mut whole, mut parts): (Vec<String>, Vec<(String, Nm)>) = (Vec::new(), Vec::new());
        for (track, wire) in spec.tracks.iter().zip(chosen) {
            let name = track.last().map(ToString::to_string).unwrap_or_default();
            if !named.contains_key(wire) {
                whole.push(name);
                continue;
            }
            let Some(own) = links.iter().find(|l| l.name == name) else {
                continue;
            };
            let way = Course::of(&self.wires.all[*wire], &still, &self.all_vias(), &[]);
            let (way, ..) = self.link(*wire, way)?;
            let medium = &self.wires.medium;
            let shared = way.length(medium) - own.course.length(medium);
            let shared = Nm(zap_base::num::round::round_f64_to_i64(shared).unwrap_or(0));
            match target.filter(|_| shared.0 > 1) {
                Some(to) if to > shared => parts.push((name, Nm(to.0 - shared.0))),
                Some(_) => {}
                None => whole.push(name),
            }
        }
        for link in &links {
            ops.push(link.operation(&writer)?);
        }
        if whole.is_empty() && parts.is_empty() {
            return Err("all of this copper belongs to other tracks; tune those".to_owned());
        }
        let to = spec.to.or(target.filter(|_| !parts.is_empty()));
        let whole = Some((whole.join(", "), to)).filter(|(names, _)| !names.is_empty());
        for (names, to) in whole
            .into_iter()
            .chain(parts.into_iter().map(|(n, to)| (n, Some(to))))
        {
            ops.push(writer.fact(&scope, tune_text(spec, &names, to)));
        }
        Ok(ops)
    }

    // ---- the answer -------------------------------------------------------------------------------------------------

    fn note(&mut self, outcome: &Outcome) {
        self.lines.extend(outcome.lines.iter().map(|(id, _)| id.key));
        self.moved.extend(outcome.moved_vias.iter().map(|(id, _)| id.0));
        if let Some(via) = &outcome.via {
            let drilled = Drilled {
                at: via.at,
                diameter: via.diameter,
                drill: via.drill,
                span: (via.from, via.to),
                kind: self.kind,
            };
            self.vias.push((self.net(via.net), drilled));
        }
    }

    /// The course of the line `key` with what the pointer does.
    fn course(&self, key: u64) -> Vec<Point2> {
        let moved = self.last.as_ref().map_or(&[][..], |o| &o.lines);
        let mut out: Vec<Point2> = Vec::new();
        for id in lines_of(&self.world, key) {
            let path = moved.iter().find(|(l, _)| *l == id).map(|(_, p)| flat(p));
            let Some(points) = path.or_else(|| self.world.line(id).map(|l: Line| flat(&l.path))) else {
                continue;
            };
            let joined = out.last() == points.first();
            out.extend(points.into_iter().skip(usize::from(joined)));
        }
        out
    }

    /// The runs of wires that are not where they were, with their new course.
    fn changed(&self) -> BTreeMap<u64, Vec<Point2>> {
        let mut out = BTreeMap::new();
        for key in &self.lines {
            let Some((wire, run)) = self.wires.by_key.get(key) else {
                continue;
            };
            let old: Vec<Point2> = self.wires.all[*wire].runs[*run]
                .stops
                .iter()
                .map(|s| s.at)
                .collect();
            let new = tidy(&self.course(*key), |p| old.contains(&p));
            if new != old && new.len() > 1 {
                out.insert(*key, new);
            }
        }
        out
    }

    /// Where the via `key` was and is.
    fn via_now(&self, key: u64) -> Option<(zap_solvers::route::interactive::Via, Point2)> {
        let was = self.wires.world.vias().iter().find(|v| v.key == key)?;
        let moved = self.last.as_ref().map_or(&[][..], |o| &o.moved_vias);
        let now = moved.iter().find(|(id, _)| id.0 == key).map(|(_, at)| *at);
        let now = now.or_else(|| Some(self.world.vias().iter().find(|v| v.key == key)?.at))?;
        Some((*was, now))
    }

    /// A via is of a kind that can be made where it comes to lie: the regions of a board have different ones.
    fn check_vias(&self) -> Result<(), String> {
        let stackup = &self.build.layout().board.stackup;
        let made = |at: Point2, span: (usize, usize)| {
            let position = |l: usize| stackup.copper_position(l);
            let mut offers = self.prepared.menu.at(at);
            offers.any(|(_, v)| (position(v.from), position(v.to)) == (Some(span.0), Some(span.1)))
        };
        let new = self.vias.iter().map(|(_, v)| (v.span, v.at));
        let moved = self.moved.iter().filter_map(|key| self.via_now(*key));
        // One that was stated against the stackup is for the design rules, not for the drag.
        let moved = moved.filter(|(was, _)| made(was.at, (was.from, was.to)));
        let moved = moved.map(|(was, now)| ((was.from, was.to), now));
        match new.chain(moved).find(|(span, at)| !made(*at, *span)) {
            Some(((from, to), _)) => Err(format!(
                "the stackup there has no via from `{}` to `{}`",
                self.name_of(from),
                self.name_of(to)
            )),
            None => Ok(()),
        }
    }

    fn preview(&self) -> Result<RoutePreview, String> {
        let outcome = self.last.as_ref().ok_or("nothing was dragged")?;
        self.check_vias()?;
        let layout = &self.build.elaborated().layout;
        let mut lines = Vec::new();
        for drawn in &self.drawn {
            lines.extend(drawn.legs.iter().map(|(layer, width, points)| PreviewLine {
                layer: self.name_of(*layer),
                net: drawn.net.clone(),
                width_nm: width.0,
                points: points.iter().copied().map(pair).collect(),
                was: Vec::new(),
            }));
        }
        let (mut tracks, mut automatic) = (BTreeSet::new(), BTreeSet::new());
        for (key, points) in self.changed() {
            let (w, r) = self.wires.by_key[&key];
            let wire = &self.wires.all[w];
            let run = &wire.runs[r];
            lines.push(PreviewLine {
                layer: self.name_of(run.layer),
                net: wire.net.clone(),
                width_nm: run.width.0,
                points: points.into_iter().map(pair).collect(),
                was: run.stops.iter().map(|s| pair(s.at)).collect(),
            });
            let by_router = match wire.origin {
                Origin::Track(i) => {
                    tracks.insert(layout.tracks[i].path.to_string());
                    let until = wire.runs.get(r + 1).map_or(usize::MAX, |n| n.span + 1);
                    let spans = layout.tracks[i].spans.iter().enumerate();
                    let mut here = spans.filter(|(s, _)| (run.span..until).contains(s));
                    here.any(|(_, s)| s.mode == SpanMode::Auto)
                }
                _ => true,
            };
            if by_router {
                automatic.extend(wire.net.clone());
            }
        }
        let new = self.vias.iter().map(|(net, via)| PreviewVia {
            net: net.clone(),
            at: pair(via.at),
            diameter_nm: via.diameter.0,
            drill_nm: via.drill.0,
            was: None,
        });
        let moved = self.moved.iter().filter_map(|key| self.via_now(*key));
        let moved = moved
            .filter(|(was, now)| was.at != *now)
            .map(|(was, now)| PreviewVia {
                net: self.net(was.net),
                at: pair(now),
                diameter_nm: was.diameter.0,
                drill_nm: was.drill.0,
                was: Some(pair(was.at)),
            });
        Ok(RoutePreview {
            status: match outcome.status {
                Status::Reached => RouteStatus::Reached,
                Status::Short => RouteStatus::Short,
                Status::Blocked => RouteStatus::Blocked,
            },
            fell_back: outcome.fell_back,
            vias: new.chain(moved).collect(),
            lines,
            markers: self.markers(),
            lengths: Vec::new(),
            tracks: tracks.into_iter().collect(),
            automatic: automatic.into_iter().collect(),
            net: None,
            layer: None,
            width_nm: 0,
            clearance_nm: 0,
            changes: Vec::new(),
            ops: Vec::new(),
            error: None,
        })
    }

    /// What the design rules say about the copper that is drawn or moved, beside what lies around it.
    fn markers(&self) -> Vec<RouteMarker> {
        let layout = &self.build.elaborated().layout;
        let whole = &self.build.layout().board;
        let stack = whole.stackup.copper();
        let item = |layer: usize, net: &Option<String>, points: Vec<Point2>, width: Nm, by: LaidBy| {
            let geometry = CopperGeometry::Track { points, width };
            let net = net.clone();
            stack.get(layer).map(|layer| CopperItem {
                layer: *layer,
                net,
                geometry,
                by,
            })
        };
        let mut board = Board::new(whole.outline.clone(), whole.stackup.clone());
        board.regions = whole.regions.clone();
        board.distances.clone_from(&whole.distances);
        for drawn in &self.drawn {
            for (layer, width, points) in drawn.legs.iter().filter(|(_, _, p)| p.len() > 1) {
                board
                    .copper
                    .extend(item(*layer, &drawn.net, points.clone(), *width, LaidBy::Hand));
            }
        }
        let by = |wire: &Wire, span: usize| match wire.origin {
            Origin::Track(index) => LaidBy::Track {
                path: layout.tracks[index].path.clone(),
                index,
                span: Some(span),
            },
            _ => LaidBy::Hand,
        };
        let changed = self.changed();
        for (key, points) in &changed {
            let (w, r) = self.wires.by_key[key];
            let wire = &self.wires.all[w];
            let run = &wire.runs[r];
            board.copper.extend(item(
                run.layer,
                &wire.net,
                points.clone(),
                run.width,
                by(wire, run.span),
            ));
        }
        let mut other_vias = Vec::new();
        for via in whole.vias.iter().filter(|v| !v.by.is_generated()) {
            let key = whole.vias.iter().position(|v| std::ptr::eq(v, via)).unwrap_or(0) as u64;
            match self.via_now(key) {
                Some((was, now)) if was.at != now => board.vias.push(Via {
                    at: now,
                    ..via.clone()
                }),
                _ => other_vias.push(via.clone()),
            }
        }

        board.vias.extend(self.vias.iter().filter_map(|(net, via)| {
            Some(Via {
                at: via.at,
                drill: via.drill,
                diameter: via.diameter,
                from: *stack.get(via.span.0)?,
                to: *stack.get(via.span.1)?,
                net: net.clone(),
                by: LaidBy::Hand,
                make: ViaMake {
                    micro: via.kind == ViaKind::Micro,
                    ..ViaMake::default()
                },
            })
        }));
        let count = (board.copper.len(), board.vias.len());
        if count == (0, 0) {
            return Vec::new();
        }
        // Only what is near enough to matter is taken along.
        let reach = Moving::reach(whole).0;
        let around = |points: &mut dyn Iterator<Item = Point2>| -> Option<(Point2, Point2)> {
            points.fold(None, |all, p| {
                let (a, b): (Point2, Point2) = all.unwrap_or((p, p));
                Some((
                    Point2::new(a.x.min(p.x), a.y.min(p.y)),
                    Point2::new(b.x.max(p.x), b.y.max(p.y)),
                ))
            })
        };
        let of = |item: &CopperItem| match &item.geometry {
            CopperGeometry::Track { points, .. } => around(&mut points.iter().copied()),
            CopperGeometry::Area(shape) => shape.bbox().map(|b| (b.min, b.max)),
        };
        let mut areas: Vec<(Point2, Point2)> = board.copper.iter().filter_map(of).collect();
        areas.extend(board.vias.iter().map(|v| (v.at, v.at)));
        let near = |(a, b): (Point2, Point2)| {
            areas.iter().any(|(c, d)| {
                a.x.0 - reach <= d.x.0
                    && c.x.0 <= b.x.0 + reach
                    && a.y.0 - reach <= d.y.0
                    && c.y.0 <= b.y.0 + reach
            })
        };
        let mut others: Vec<CopperItem> = Vec::new();
        for wire in &self.wires.all {
            for run in wire.runs.iter().filter(|r| !changed.contains_key(&r.key)) {
                let points = run.stops.iter().map(|s| s.at).collect();
                others.extend(item(run.layer, &wire.net, points, run.width, by(wire, run.span)));
            }
        }
        others.extend(
            self.wires
                .loose
                .iter()
                .filter_map(|i| whole.copper.get(*i).cloned()),
        );
        others.retain(|i| of(i).is_some_and(near));
        other_vias.retain(|v| near((v.at, v.at)));
        board.copper.extend(others);
        board.vias.extend(other_vias);
        let moving = Moving::new(&self.prepared.pads, &board, count);
        let found = self
            .build
            .drc_of(&moving)
            .map(|d| d.violations)
            .unwrap_or_default();
        let marker = |v: zap_rules::drc::Violation| {
            let at = v.at?;
            Some(RouteMarker {
                code: v.code.as_str().to_owned(),
                is_error: v.severity == zap_base::diag::Severity::Error,
                message: v.message,
                min: pair(at.min),
                max: pair(at.max),
            })
        };
        found.into_iter().filter_map(marker).collect()
    }

    // ---- writing ----------------------------------------------------------------------------------------------------

    fn writer<'w>(&'w self, names: Names<'w>) -> Writer<'w> {
        Writer {
            build: self.build,
            wires: self.wires,
            menu: &self.prepared.menu,
            names,
        }
    }

    /// Every via of the board with what the drag did to it.
    fn all_vias(&self) -> Vec<Drilled> {
        let old = self.wires.world.vias().iter().filter_map(|v| {
            let (was, at) = self.via_now(v.key)?;
            let laid = &self.build.layout().board;
            let style = laid.vias.get(usize::try_from(v.key).ok()?)?.style(laid);
            let kind = style.map_or(ViaKind::Through, |s| s.kind);
            Some(Drilled {
                at,
                diameter: was.diameter,
                drill: was.drill,
                span: (was.from, was.to),
                kind,
            })
        });
        old.chain(self.vias.iter().map(|(_, v)| *v)).collect()
    }

    /// The links of the router among `wires` as tracks, every stretch of copper in one of them, and none that a track
    /// has already: the marks of those go to `marks`. `names` are for the longest piece of a link.
    fn links(
        &self,
        writer: &Writer<'_>,
        wires: &BTreeSet<usize>,
        names: &BTreeMap<usize, String>,
        changed: &BTreeMap<u64, Vec<Point2>>,
        marks: &mut Marks,
    ) -> Result<Vec<Written>, String> {
        let vias = self.all_vias();
        let layout = &self.build.elaborated().layout;
        let course = |w: usize| Course::of(&self.wires.all[w], changed, &vias, &[]);
        let mut order: Vec<usize> = wires.iter().copied().collect();
        order.retain(|w| !matches!(self.wires.all[*w].origin, Origin::Track(_)));
        // A stretch goes to the widest that runs there.
        let width = |w: &usize| self.wires.all[*w].runs.iter().map(|r| r.width).max();
        order.sort_by_key(|w| (std::cmp::Reverse(width(w)), *w));
        let nets: BTreeSet<&str> = order
            .iter()
            .filter_map(|w| self.wires.all[*w].net.as_deref())
            .collect();
        let of_root = |origin: &Origin| match origin {
            Origin::Track(i) => layout.tracks.get(*i).is_some_and(|t| t.instance.is_root()),
            _ => false,
        };
        let stated: Vec<(usize, Course)> = self
            .wires
            .all
            .iter()
            .enumerate()
            .filter(|(_, w)| of_root(&w.origin) && w.net.as_deref().is_some_and(|n| nets.contains(n)))
            .map(|(w, _)| (w, course(w)))
            .collect();
        let mut out: Vec<Written> = Vec::new();
        for w in order {
            let of = &self.wires.all[w];
            let (whole, ends, clearance) = self.link(w, course(w))?;
            let same = |other: usize| of.net.is_some() && self.wires.all[other].net == of.net;
            let stated: Vec<&(usize, Course)> = stated.iter().filter(|(t, _)| same(*t)).collect();
            let earlier: Vec<usize> = (0..out.len()).filter(|i| same(out[*i].wire)).collect();
            let known: Vec<&Course> = stated
                .iter()
                .map(|(_, c)| c)
                .chain(earlier.iter().map(|i| &out[*i].course))
                .collect();
            let mut pieces = whole.without(&known, ends[1].is_none());
            let medium = &self.wires.medium;
            pieces.sort_by(|a, b| b.course.length(medium).total_cmp(&a.course.length(medium)));
            let mut name = names.get(&w).cloned();
            for piece in pieces {
                let mut sides = [None, None];
                let at = piece.course.ends().ok_or("there is nothing to write")?;
                let own = ends.iter().zip(&piece.sides);
                for ((side, (own, of)), at) in sides.iter_mut().zip(own).zip([at.0, at.1]) {
                    *side = match of {
                        Side::Own => own.clone(),
                        Side::On(i) => {
                            let place = match stated.get(*i) {
                                Some((track, _)) => self.on_track(writer, *track, at, marks),
                                None => earlier
                                    .get(i - stated.len())
                                    .and_then(|i| out.get_mut(*i))
                                    .and_then(|t| t.place(writer, at)),
                            };
                            Some(place.ok_or("a place on a track cannot be named")?)
                        }
                    };
                }
                out.push(Written {
                    wire: w,
                    name: name
                        .take()
                        .unwrap_or_else(|| writer.names.track(of.net.as_deref())),
                    course: piece.course,
                    ends: sides,
                    clearance,
                    marks: BTreeMap::new(),
                });
            }
        }
        Ok(out)
    }

    /// The course of a link up to the middle of its pads, its pins there and the clearance its `route` states.
    fn link(&self, wire: usize, mut course: Course) -> Result<Link, String> {
        let of = &self.wires.all[wire];
        let (route, pins) = match &of.origin {
            Origin::Link { route, ends: (a, b) } => (*route, [Some(&a.pin), Some(&b.pin)]),
            Origin::Fan { route, pin } => (*route, [Some(&pin.pin), None]),
            Origin::Track(_) => return Err("a track has a name".to_owned()),
        };
        let (first, last) = course.ends().ok_or("there is nothing to write")?;
        let mut ends = [None, None];
        for (end, (at, pin)) in ends.iter_mut().zip([first, last].into_iter().zip(pins)) {
            let Some(pin) = pin else { continue };
            let mut pads = self.wires.pads.iter().filter(|p| p.pin.as_ref() == Some(pin));
            if let Some(pad) = pads.find(|p| p.shape.contains(at)) {
                *end = Some(pin.to_string());
                course.reach(pad.center, at);
            }
        }
        if ends.iter().all(Option::is_none) {
            return Err(format!(
                "the copper of `{}` starts at no pin",
                of.net.clone().unwrap_or_default()
            ));
        }
        let layout = &self.build.elaborated().layout;
        let clearance = route.and_then(|r| layout.autoroutes.get(r)?.clearance);
        Ok((course, ends, clearance))
    }

    /// How a statement names the place `at` on the track `wire`. One without a name gets a mark.
    fn on_track(&self, writer: &Writer<'_>, wire: usize, at: Point2, marks: &mut Marks) -> Option<String> {
        let of = &self.wires.all[wire];
        let Origin::Track(i) = of.origin else {
            return None;
        };
        let tracks = &self.build.elaborated().layout.tracks;
        let spec = tracks.get(i).filter(|t| t.instance.is_root())?;
        let track = spec.path.to_string();
        let stops = of.runs.iter().flat_map(|r| &r.stops);
        let here = stops.filter(|s| s.at == at).find_map(|s| s.node);
        if let Some(node) = here.and_then(|n| spec.nodes.get(n)) {
            return Some(match &node.pos {
                NodePos::Pad { pin, .. } => pin.to_string(),
                _ => format!("{track}.{}", node.name),
            });
        }
        let nodes: Vec<&str> = spec.nodes.iter().map(|n| n.name.as_str()).collect();
        mark(writer, &track, &nodes, marks.entry(wire).or_default(), at)
    }

    /// What writes the drag: the tracks it moved, the copper of the router as tracks, the new lines.
    fn write(&self, starts: &[Touch], ends: &[Option<Touch>], gap: Nm) -> Result<Vec<Operation>, String> {
        let layout = &self.build.elaborated().layout;
        let writer = self.writer(Names::new(&self.wires.texts));
        let changed = self.changed();
        let mut touched: BTreeSet<usize> = changed
            .keys()
            .filter_map(|k| Some(self.wires.by_key.get(k)?.0))
            .collect();
        // What a new line ends on has to have a name.
        let of_lines = starts.iter().chain(ends.iter().flatten());
        touched.extend(of_lines.filter_map(|t| match t.on {
            On::Wire(w) => Some(w).filter(|w| !matches!(self.wires.all[*w].origin, Origin::Track(_))),
            _ => None,
        }));
        // The places on tracks that others end on, with the id each gets.
        let mut marks = Marks::new();
        let mut links = self.links(&writer, &touched, &BTreeMap::new(), &changed, &mut marks)?;
        let mut expression = |touch: &Touch| -> Option<String> {
            let w = match &touch.on {
                On::Pin(pin) => return Some(pin.to_string()),
                On::Nothing => return None,
                On::Wire(w) => *w,
            };
            if matches!(self.wires.all[w].origin, Origin::Track(_)) {
                return self.on_track(&writer, w, touch.at, &mut marks);
            }
            // The stretch may have gone to another track of the net.
            let net = &self.wires.all[w].net;
            let mut own = links.iter_mut().filter(|l| self.wires.all[l.wire].net == *net);
            if let Some(link) = own.find(|l| l.course.has(touch.at, &touch.layers)) {
                return link.place(&writer, touch.at);
            }
            let stated = self.wires.all.iter().enumerate();
            let mut stated = stated.filter(|(_, t)| t.net == *net && matches!(t.origin, Origin::Track(_)));
            let vias = self.all_vias();
            let (track, _) =
                stated.find(|(_, t)| Course::of(t, &changed, &vias, &[]).has(touch.at, &touch.layers))?;
            self.on_track(&writer, track, touch.at, &mut marks)
        };
        let mut drawn_ends: Vec<[Option<String>; 2]> = Vec::new();
        for (i, start) in starts.iter().enumerate() {
            let from = expression(start).ok_or("the line starts on copper that has no name")?;
            let to = ends.get(i).and_then(Option::as_ref);
            drawn_ends.push([Some(from), to.and_then(&mut expression)]);
        }
        touched.extend(marks.keys().copied());
        // One track of a bundle by hand and the other by the router are no bundle: all of them are written.
        let mut whole: BTreeSet<usize> = BTreeSet::new();
        for bundle in &layout.bundles {
            let member = |p: &Path| layout.tracks.iter().position(|t| t.path == *p);
            let wires: Vec<usize> = bundle
                .members
                .iter()
                .filter_map(|p| self.wires.of_track(member(p)?))
                .collect();
            if wires.iter().any(|w| touched.contains(w)) {
                whole.extend(wires);
            }
        }
        touched.extend(whole.iter().copied());
        let mut ops = self.tracks(&writer, &touched, &whole, &changed, &marks)?;
        for link in links {
            ops.push(link.operation(&writer)?);
        }
        let none = BTreeMap::new();
        let new_vias: Vec<Drilled> = self.vias.iter().map(|(_, v)| *v).collect();
        let mut members = Vec::new();
        for (drawn, ends) in self.drawn.iter().zip(&drawn_ends) {
            let name = writer.names.track(drawn.net.as_deref());
            let course = Course::drawn(&drawn.legs, &new_vias);
            let number = drawn.net.as_deref().and_then(|n| self.wires.nets.number(n));
            let clearance =
                Some(self.wires.spacing.of_net(number)).filter(|c| *c != self.build.setup().rules.clearance);
            let text = writer.statement(&NewTrack {
                name: &name,
                ends,
                course: &course,
                marks: &none,
                frame: &Frame::IDENTITY,
                clearance,
                path: true,
            })?;
            ops.push(writer.fact(&Path::root(), text));
            members.push(name);
        }
        if members.len() > 1 {
            let text = format!("bundle([{}], spacing: {})", members.join(", "), mm(gap));
            ops.push(writer.fact(&Path::root(), text));
        }
        Ok(ops)
    }

    /// The operations for the stated tracks among `wires`; those of `whole` are written without anything automatic.
    fn tracks(
        &self,
        writer: &Writer<'_>,
        wires: &BTreeSet<usize>,
        whole: &BTreeSet<usize>,
        changed: &BTreeMap<u64, Vec<Point2>>,
        marks: &Marks,
    ) -> Result<Vec<Operation>, String> {
        let (vias, none) = (self.all_vias(), BTreeMap::new());
        let mut ops = Vec::new();
        for w in wires {
            let wire = &self.wires.all[*w];
            let Origin::Track(i) = wire.origin else { continue };
            let marks = marks.get(w).unwrap_or(&none);
            let extra: Vec<Point2> = marks.keys().copied().collect();
            let course = Course::of(wire, changed, &vias, &extra);
            ops.extend(writer.track(i, wire, &course, marks, whole.contains(w))?);
        }
        Ok(ops)
    }
}

/// The places on tracks that others name, by wire, with the id each gets.
type Marks = BTreeMap<usize, BTreeMap<Point2, String>>;

/// The course of a link, the pins at its ends, its clearance.
type Link = (Course, [Option<String>; 2], Option<Nm>);

/// Copper of the router as the track it becomes.
struct Written {
    /// The link it comes from.
    wire: usize,
    name: String,
    course: Course,
    ends: [Option<String>; 2],
    clearance: Option<Nm>,
    marks: BTreeMap<Point2, String>,
}

impl Written {
    /// How a statement names the place `at` on it.
    fn place(&mut self, writer: &Writer<'_>, at: Point2) -> Option<String> {
        // Ends are no items of the path: they are called like what they end on.
        let (first, last) = self.course.ends()?;
        for (end, place) in self.ends.iter().zip([first, last]) {
            if let Some(end) = end.as_ref().filter(|_| place == at) {
                return Some(end.clone());
            }
        }
        self.course.mark(at);
        mark(writer, &self.name, &[], &mut self.marks, at)
    }

    fn operation(&self, writer: &Writer<'_>) -> Result<Operation, String> {
        let text = writer.statement(&NewTrack {
            name: &self.name,
            ends: &self.ends,
            course: &self.course,
            marks: &self.marks,
            frame: &Frame::IDENTITY,
            clearance: self.clearance,
            path: true,
        })?;
        Ok(writer.fact(&Path::root(), text))
    }
}

/// `track.id` for the place `at`, with the id it has in `marks` or gets there; `nodes` are those in use.
fn mark(
    writer: &Writer<'_>,
    track: &str,
    nodes: &[&str],
    marks: &mut BTreeMap<Point2, String>,
    at: Point2,
) -> Option<String> {
    if let Some(id) = marks.get(&at) {
        return Some(format!("{track}.{id}"));
    }
    let free = |id: &String| {
        !nodes.contains(&id.as_str())
            && !marks.values().any(|o| o == id)
            && !writer.names.has(&format!("{track}.{id}"))
    };
    let id = (1..).map(|k| format!("j{k}")).find(free)?;
    marks.insert(at, id.clone());
    Some(format!("{track}.{id}"))
}

/// `tune(names, ..)` as `spec` has it, to the length `to`.
fn tune_text(spec: &TuneSpec, names: &str, to: Option<Nm>) -> String {
    let mut text = format!("tune({names}, ");
    if let Some(to) = to {
        text.push_str(&format!("to: {}, ", mm(to)));
    }
    text.push_str(&format!("tol: {}", mm(spec.tolerance)));
    // Only two tracks can differ.
    if let Some(skew) = spec.skew.filter(|_| names.contains(',')) {
        text.push_str(&format!(", skew: {}", mm(skew)));
    }
    let style = match spec.shape {
        TuneShape::Trombone => "trombone",
        TuneShape::Accordion => "accordion",
        TuneShape::Sawtooth => "sawtooth",
    };
    let (amplitude, spacing) = (mm(spec.amplitude), mm(spec.spacing));
    text.push_str(&format!(
        ", style: {style}(amplitude: {amplitude}, spacing: {spacing}))"
    ));
    text
}

/// `starts` in the order they lie next to each other, seen towards `goal`.
fn side_by_side(starts: &mut [Touch], goal: Point2) {
    let count = starts.len().max(1) as i128;
    let sum = |f: fn(&Touch) -> i64| starts.iter().map(|s| i128::from(f(s))).sum::<i128>() / count;
    let (x, y) = (sum(|s| s.at.x.0), sum(|s| s.at.y.0));
    let (dx, dy) = (i128::from(goal.x.0) - x, i128::from(goal.y.0) - y);
    starts.sort_by_key(|s| {
        let (px, py) = (i128::from(s.at.x.0) - x, i128::from(s.at.y.0) - y);
        (dx * py - dy * px, s.net.clone())
    });
}

/// The place on the segment `a b` nearest to `p`.
fn nearest(p: Point2, a: Point2, b: Point2) -> Point2 {
    let (dx, dy) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let len = dx * dx + dy * dy;
    if len == 0 {
        return a;
    }
    let t = (i128::from(p.x.0 - a.x.0) * dx + i128::from(p.y.0 - a.y.0) * dy).clamp(0, len);
    let at = |v: i64, d: i128| Nm(v + i64::try_from(d * t / len).unwrap_or(0));
    let q = Point2::new(at(a.x.0, dx), at(a.y.0, dy));
    if is_on(q, a, b) { q } else { a }
}
