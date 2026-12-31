//! Painting a laid out sheet: symbols, traces (turns, hops, twisted pairs, junctions), labels and rail
//! symbols, open pins, and the fields and net names placed in the room left.
//!
//! Painting reads the layout and decides nothing about where things go beyond text in free room, so a
//! new look (a theme, a hovered net, an animation) only paints again.

use std::collections::{BTreeMap, BTreeSet};

use crate::{PickId, Source, SourceId};
use zap_base::color::Rgba;
use zap_model::{NodeKind, Path};

use super::{Junction, NetLabel, PickTarget, Wire, sort_wires};
use crate::net_colors::{NetColors, trace_color};
use crate::schematic::draw;
use crate::schematic::draw::Painter;
use crate::schematic::fields as spots;
use crate::schematic::fields::Spots;
use crate::schematic::symbol as symbols;
use crate::schematic::{bus, layers, pair, style};
use zap_geom::schematic::Term;
use zap_geom::schematic::symbol;
use zap_geom::schematic::{
    Arranged, AxisRun, DesignNets, Laid, Metrics, Sheet, Xf, Xy, add, half_cell, label_reach, point,
    polylines_cross, rail_label, scale, text_width, unit, upright_name_box,
};
use zap_model::schematic::{LabelKind, Options, SymbolStyle};

/// A painted sheet: its items by layer, and the structure they show.
pub(super) struct Painted {
    pub painter: Painter,
    pub wires: Vec<Wire>,
    pub junctions: Vec<Junction>,
    pub labels: Vec<NetLabel>,
}

/// Paints `laid`, the sheet of the instance at `sheet`, in `colors`, picking by `ids`.
pub(super) fn paint<'a>(
    r: &'a DesignNets<'a>,
    sheet: &'a Path,
    options: &'a Options,
    laid: &'a Laid<'a>,
    colors: &'a NetColors,
    ids: &'a BTreeMap<PickTarget, PickId>,
    m: Metrics,
) -> Painted {
    let (buses, wires) = laid
        .wired
        .segs
        .iter()
        .map(|(i, list)| (*i, list.clone()))
        .partition(|(i, _)| laid.sheet.nets[*i].bus.is_some());
    let cx = Ctx {
        r,
        sheet,
        options,
        laid,
        wires,
        buses,
        colors,
        ids,
        m,
    };
    let mut painter = Painter::default();
    draw_symbols(&cx, &mut painter);
    // Below the wires, which cross them as they are.
    bus_lines(&cx, &mut painter);
    let traces = traces(&cx, &mut painter);
    let (labels, upright) = labels(&cx, &mut painter);
    let room = fields(&cx, &mut painter, &labels, &upright, &traces);
    net_names(&cx, &mut painter, room, &traces);
    let Traces {
        mut wires,
        mut junctions,
        ..
    } = traces;
    sort_wires(&mut wires, &mut junctions);
    Painted {
        painter,
        wires,
        junctions,
        labels,
    }
}

/// What every part of painting reads: the layout, its colors and pick ids.
struct Ctx<'a> {
    r: &'a DesignNets<'a>,
    /// The path of the sheet's instance.
    sheet: &'a Path,
    options: &'a Options,
    laid: &'a Laid<'a>,
    /// The segments of the wired nets, and those of the buses.
    wires: BTreeMap<usize, Vec<(Xy, Xy)>>,
    buses: BTreeMap<usize, Vec<(Xy, Xy)>>,
    colors: &'a NetColors,
    ids: &'a BTreeMap<PickTarget, PickId>,
    m: Metrics,
}

impl Ctx<'_> {
    fn id(&self, target: PickTarget) -> Option<PickId> {
        self.ids.get(&target).copied()
    }

    fn color_of(&self, net: usize) -> Rgba {
        let net = &self.laid.sheet.nets[net];
        match &net.bus {
            Some(cable) => bus::color(&cable.port),
            None => self.colors.get(&net.name),
        }
    }

    /// The width of the lines of a net.
    fn line_of(&self, net: usize) -> i64 {
        let stated = self.options.net_widths.get(&self.laid.sheet.nets[net].name);
        stated.map_or(self.m.line(), |w| w.0)
    }

    fn net_pick(&self, net: usize) -> Option<PickId> {
        if let Some(cable) = &self.laid.sheet.nets[net].bus {
            return self.id(PickTarget::Bus(cable.port.clone()));
        }
        self.id(PickTarget::Net(self.laid.sheet.pick_name(self.sheet, net)))
    }

    fn kind_of(&self, s: usize, k: usize) -> LabelKind {
        self.laid.sheet.kind_of(s, k)
    }

    /// The color a pin shows: its net's. A pin of a block and a port of this sheet have one before they are
    /// wired too, by the port's name within its component, the same on both sheets.
    fn pin_color(&self, path: &Path) -> Option<Rgba> {
        let sheet = &self.laid.sheet;
        if let Some(i) = sheet.net_at(path) {
            return Some(self.color_of(i));
        }
        if let Some(net) = sheet.bundled_net.get(path) {
            return Some(self.colors.get(net));
        }
        if sheet
            .local
            .iter()
            .flat_map(|sym| &sym.combs)
            .any(|comb| &comb.port == path)
        {
            return Some(bus::color(path));
        }
        let raw = sheet
            .raws
            .iter()
            .find(|raw| !raw.part && raw.pins.contains(&path))?;
        let owner = if raw.port { self.sheet } else { raw.path };
        let name = path.to_string();
        let owner = owner.to_string();
        let within = name
            .strip_prefix(owner.as_str())
            .map_or(name.as_str(), |rest| rest.trim_start_matches('.'));
        Some(trace_color(within))
    }
}
/// The symbols, each in its own frame, moved and turned by the painter. Symbols, labels and text lie over
/// lines, so they glow: what runs behind them fades around their shapes.
fn draw_symbols(cx: &Ctx<'_>, painter: &mut Painter) {
    let m = cx.m;
    let Sheet { raws, local, .. } = &cx.laid.sheet;
    let Arranged { frames, .. } = &cx.laid.arranged;
    let id = |target: PickTarget| cx.id(target);
    let pin_color = |path: &Path| cx.pin_color(path);
    painter.glow = Some(draw::glow_of(m));
    for (s, sym) in local.iter().enumerate() {
        let port = raws[s].port;
        let pin_pick = |path: &Path| {
            if port {
                id(PickTarget::Port(path.clone()))
            } else {
                id(PickTarget::Pin(path.clone()))
            }
        };
        let pick = if port {
            id(PickTarget::Port(sym.instance.clone()))
        } else {
            id(PickTarget::Instance(sym.instance.clone()))
        };
        painter.xf = frames[s];
        painter.look = cx
            .options
            .symbol_styles
            .get(&sym.instance)
            .copied()
            .unwrap_or_default();
        painter.around = Some(painter.know(Source::Instance(sym.instance.clone())));
        symbols::draw(sym, (0, 0), m, painter, pick, (&pin_pick, &pin_color));
    }
    painter.xf = Xf::default();
    painter.around = None;
    painter.look = SymbolStyle::default();
    painter.glow = None;
}
/// What the traces leave for the text placed later.
struct Traces {
    wires: Vec<Wire>,
    junctions: Vec<Junction>,
    /// Vertical segments `(x, low, high, net)` by x.
    verticals: Vec<AxisRun>,
    /// The box of every turn.
    turned: Vec<(Xy, Xy)>,
    twists: Vec<(draw::Twist, usize, usize)>,
}

/// The traces of the wired nets: turns, hops and twisted pairs, junction dots, and an open ring where a
/// net joins two names.
fn traces(cx: &Ctx<'_>, painter: &mut Painter) -> Traces {
    let (m, g, lw) = (cx.m, cx.m.g, cx.m.line());
    let (r, design, sheet, options) = (cx.r, cx.r.design, cx.sheet, cx.options);
    let Sheet {
        raws,
        nets,
        net_index,
        ..
    } = &cx.laid.sheet;
    let Arranged { syms, offset, .. } = &cx.laid.arranged;
    let segs = &cx.wires;
    let color_of = |i: usize| cx.color_of(i);
    let net_pick = |i: usize| cx.net_pick(i);
    // Vertical wire segments `(x, low, high, net)` by x, to find crossings in a range of x quickly.
    let mut verticals: Vec<AxisRun> = segs
        .iter()
        .flat_map(|(&i, list)| {
            list.iter()
                .filter(|(a, b)| a.0 == b.0)
                .map(move |(a, b)| (a.0, a.1.min(b.1), a.1.max(b.1), i))
        })
        .collect();
    verticals.sort_unstable();
    // Horizontal ones `(y, low, high, net)` by y, to find what a turn passes over.
    let mut horizontals: Vec<AxisRun> = segs
        .iter()
        .flat_map(|(&i, list)| {
            list.iter()
                .filter(|(a, b)| a.1 == b.1 && a.0 != b.0)
                .map(move |(a, b)| (a.1, a.0.min(b.0), a.0.max(b.0), i))
        })
        .collect();
    horizontals.sort_unstable();
    // Whether net `i` joins two names declared in this sheet (nets, or ports of the sheet's component).
    let joins_names = |i: usize| -> bool {
        let Some(t) = nets[i].terms.first() else {
            return false;
        };
        let Some(net) = r.net_of(raws[t.sym].pins[t.pin]) else {
            return false;
        };
        let names = net
            .members
            .iter()
            .filter(|p| {
                design.nodes().get(*p).is_some_and(|node| {
                    !node.alias && &node.scope == sheet && matches!(node.kind, NodeKind::Net | NodeKind::Port)
                })
            })
            .count();
        names >= 2
    };
    let mut labelled_at: BTreeMap<usize, Vec<Xy>> = BTreeMap::new();
    for &(i, t) in &cx.laid.wired.labelled {
        let at = add(offset[t.sym], syms[t.sym].pins[t.pin].at);
        labelled_at.entry(i).or_default().push(at);
    }
    let mut wires: Vec<Wire> = Vec::new();
    let mut junctions: Vec<Junction> = Vec::new();
    // The half square from each wired pin's lead to its connection point is drawn with the trace, so a
    // trace leaving a pin sideways turns in it, round, while the pin stays straight.
    let tails_of = |i: usize, list: &[(Xy, Xy)]| -> Vec<(Xy, Xy)> {
        let ends: BTreeSet<Xy> = list.iter().flat_map(|(a, b)| [*a, *b]).collect();
        nets[i]
            .terms
            .iter()
            .map(|t| {
                let pin = &syms[t.sym].pins[t.pin];
                let at = add(offset[t.sym], pin.at);
                (symbol::pin_edge(at, pin.side, m), at)
            })
            .filter(|(_, at)| ends.contains(at))
            .collect()
    };
    let full: BTreeMap<usize, Vec<(Xy, Xy)>> = segs
        .iter()
        .map(|(&i, list)| (i, list.iter().copied().chain(tails_of(i, list)).collect()))
        .collect();
    let nest = draw::nest(full.values().map(Vec::as_slice), g);
    let mut turned: Vec<(Xy, Xy)> = Vec::new();
    let mut over_arcs: Vec<(usize, Vec<Xy>)> = Vec::new();
    // Differential pairs: where the two nets run side by side one square apart, straight or around nested
    // corners, they are drawn twisted instead of as two tracks.
    let mut twists: Vec<(draw::Twist, usize, usize)> = Vec::new();
    let mut cuts: BTreeMap<usize, Vec<draw::Cut>> = BTreeMap::new();
    for (pa, pb) in &options.diff_pairs {
        let index = |p: &Path| r.net_of(p).and_then(|n| net_index.get(n.name.as_str()).copied());
        let (Some(ia), Some(ib)) = (index(pa), index(pb)) else {
            continue;
        };
        if ia == ib {
            continue;
        }
        let (Some(la), Some(lb)) = (full.get(&ia), full.get(&ib)) else {
            continue;
        };
        for found in pair::twists(la, lb, (&verticals, ia, ib), &nest, m) {
            cuts.entry(ia).or_default().extend(found.cuts.0);
            cuts.entry(ib).or_default().extend(found.cuts.1);
            twists.push((found.twist, ia, ib));
        }
    }
    for (&i, list) in segs {
        let tails = tails_of(i, list);
        let drawn: Vec<(Xy, Xy)> = full.get(&i).cloned().unwrap_or_default();
        let drawn = match cuts.get(&i) {
            Some(c) => draw::cut_segments(&drawn, c),
            None => drawn,
        };
        let (boxes, arcs) = draw::traces(
            painter,
            layers::WIRES,
            &drawn,
            (&verticals, i),
            &horizontals,
            (&nest, g),
            m.corner(),
            cx.line_of(i),
            color_of(i),
            net_pick(i),
        );
        turned.extend(boxes);
        over_arcs.extend(arcs.into_iter().map(|arc| (i, arc)));
        // A wire that branches at a pin's connection point meets the pin's lead there.
        let mut degree: BTreeMap<Xy, u32> = tails.iter().map(|(_, at)| (*at, 1)).collect();
        // So does a label at a pin that is wired too.
        for at in labelled_at.get(&i).into_iter().flatten() {
            *degree.entry(*at).or_default() += 1;
        }
        for &(a, b) in list {
            *degree.entry(a).or_default() += 1;
            *degree.entry(b).or_default() += 1;
            wires.push(Wire {
                net: nets[i].name.clone(),
                from: point(a),
                to: point(b),
            });
        }
        // Where two names of this sheet meet on one net, an open ring says so (on the first junction, else
        // the first pin).
        if joins_names(i) {
            let spot = degree
                .iter()
                .find(|(_, d)| **d >= 3)
                .map(|(p, _)| *p)
                .or_else(|| tails.first().map(|t| t.1));
            if let Some(spot) = spot {
                draw::rounded_box(
                    painter,
                    layers::JUNCTIONS,
                    (spot.0 - m.tenths(3), spot.1 - m.tenths(3)),
                    (spot.0 + m.tenths(3), spot.1 + m.tenths(3)),
                    m.tenths(3),
                    lw,
                    color_of(i),
                    Some(style::BACKGROUND),
                    net_pick(i),
                );
            }
        }
        for (at, _) in degree.into_iter().filter(|(_, d)| *d >= 3) {
            painter.push(
                layers::JUNCTIONS,
                draw::dot(at, m.tenths(3).max(cx.line_of(i)), color_of(i)),
                net_pick(i),
            );
            junctions.push(Junction {
                net: nets[i].name.clone(),
                at: point(at),
            });
        }
    }
    // Turns crossing another net's line lie over it on a gap. Where two such turns cross each other, the
    // first (in net order) lies over the other, which stays in its trace below.
    let mut lying: Vec<(usize, (Xy, Xy), Vec<Xy>)> = Vec::new();
    for (i, arc) in &over_arcs {
        let (Some(lo), Some(hi)) = (
            arc.iter().copied().reduce(|a, b| (a.0.min(b.0), a.1.min(b.1))),
            arc.iter().copied().reduce(|a, b| (a.0.max(b.0), a.1.max(b.1))),
        ) else {
            continue;
        };
        let meets = |(a, b): (Xy, Xy)| a.0 < hi.0 && lo.0 < b.0 && a.1 < hi.1 && lo.1 < b.1;
        if lying
            .iter()
            .any(|(j, r, other)| j != i && meets(*r) && polylines_cross(arc, other))
        {
            continue;
        }
        draw::lay_over(
            painter,
            layers::HOPS,
            arc,
            cx.line_of(*i),
            color_of(*i),
            net_pick(*i),
        );
        lying.push((*i, (lo, hi), arc.clone()));
    }
    for &(ref t, ia, ib) in &twists {
        draw::twist(
            painter,
            t,
            (color_of(ia), color_of(ib)),
            (net_pick(ia), net_pick(ib)),
            cx.line_of(ia).max(cx.line_of(ib)),
            m,
        );
    }
    Traces {
        wires,
        junctions,
        verticals,
        turned,
        twists,
    }
}
/// The buses between the symbols, and the entries of the members that leave them on the sheet.
fn bus_lines(cx: &Ctx<'_>, painter: &mut Painter) {
    let (m, g) = (cx.m, cx.m.g);
    let Arranged { syms, offset, .. } = &cx.laid.arranged;
    for (&i, list) in &cx.buses {
        // From the leads of the bus pins on.
        let tails = cx.laid.sheet.nets[i].terms.iter().map(|t| {
            let pin = &syms[t.sym].pins[t.pin];
            let at = add(offset[t.sym], pin.at);
            (symbol::pin_edge(at, pin.side, m), at)
        });
        let full: Vec<(Xy, Xy)> = list.iter().copied().chain(tails).collect();
        let nest = draw::nest(std::iter::once(full.as_slice()), g);
        draw::traces(
            painter,
            layers::WIRES,
            &full,
            (&[], i),
            &[],
            (&nest, g),
            m.corner(),
            bus::width(m),
            cx.color_of(i),
            cx.net_pick(i),
        );
    }
    for tap in &cx.laid.wired.taps {
        bus::entry(
            painter,
            (tap.on, tap.at),
            cx.color_of(tap.net),
            m,
            cx.net_pick(tap.net),
        );
    }
}
/// The labels and rail symbols of the labelled pins, and a cross on each pin left open on purpose; with
/// each label whether its name is written upright (see [`draw::label`]).
fn labels(cx: &Ctx<'_>, painter: &mut Painter) -> (Vec<NetLabel>, Vec<bool>) {
    let (m, g) = (cx.m, cx.m.g);
    let design = cx.r.design;
    let Sheet {
        nets,
        net_of_pin,
        net_index,
        pin_style,
        ..
    } = &cx.laid.sheet;
    let Arranged { syms, offset, .. } = &cx.laid.arranged;
    let segs = &cx.laid.wired.segs;
    let mut labelled = cx.laid.wired.labelled.clone();
    let kind_of = |s: usize, k: usize| cx.kind_of(s, k);
    let id = |target: PickTarget| cx.id(target);
    let color_of = |i: usize| cx.color_of(i);
    let net_pick = |i: usize| cx.net_pick(i);
    let placed_pin = |t: Term| {
        let pin = &syms[t.sym].pins[t.pin];
        (add(offset[t.sym], pin.at), pin.side, &pin.path)
    };
    labelled.sort_by(|a, b| (a.0, placed_pin(a.1).2).cmp(&(b.0, placed_pin(b.1).2)));
    labelled.dedup();
    let mut labels: Vec<NetLabel> = Vec::new();
    let mut uprights: Vec<bool> = Vec::new();
    // The names of rail symbols written across their pins so far. One that would run into another is written along
    // its pin instead; none is left out, every label says what it joins.
    let mut names: Vec<(Xy, Xy)> = Vec::new();
    painter.glow = Some(draw::glow_of(m));
    let label_points: Vec<Xy> = labelled.iter().map(|&(_, t)| placed_pin(t).0).collect();
    for (i, t) in labelled {
        let (at, side, path) = placed_pin(t);
        let kind = kind_of(t.sym, t.pin);
        let name = &nets[i].name;
        let text = nets[i].text.as_str();
        let mut upright = syms[t.sym].pins[t.pin].across();
        if upright && let Some(rect) = upright_name_box(at, side.outward(), kind, text, m) {
            let hits =
                |o: &&(Xy, Xy)| rect.0.0 < o.1.0 && o.0.0 < rect.1.0 && rect.0.1 < o.1.1 && o.0.1 < rect.1.1;
            if names.iter().any(|o| hits(&o)) {
                upright = false;
            } else {
                names.push(rect);
            }
        }
        // A rail symbol is drawn wide only where no other label sits a square beside it (a second rail
        // symbol there would touch it) and no other net's trace passes beside its bars.
        let crowded = label_points.iter().any(|&p| {
            let d = side.outward();
            let r = (p.0 - at.0, p.1 - at.1);
            let along = r.0 * d.0 + r.1 * d.1;
            let across = (r.0 * d.1 - r.1 * d.0).abs();
            p != at && across <= g && along.abs() <= 2 * g
        });
        let wide = syms[t.sym].pins[t.pin].wide && !crowded && {
            let d = side.outward();
            let across = (d.1.abs() * (g - 1), d.0.abs() * (g - 1));
            let (p, q) = (
                add(add(at, scale(d, g / 2)), (-across.0, -across.1)),
                add(add(at, scale(d, 2 * g)), across),
            );
            let (lo, hi) = ((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1)));
            !segs
                .iter()
                .filter(|(j, _)| **j != i)
                .flat_map(|(_, l)| l)
                .any(|&(a, b)| {
                    a.0.min(b.0) <= hi.0
                        && lo.0 <= a.0.max(b.0)
                        && a.1.min(b.1) <= hi.1
                        && lo.1 <= a.1.max(b.1)
                })
        };
        painter.made_by = Some(painter.know(Source::Joint {
            pin: path.clone(),
            net: name.clone(),
        }));
        // The name of a bus member stands on the lead: the line of the label begins after it.
        let over = if syms[t.sym].pins[t.pin].combed { 0 } else { g / 2 };
        let end = draw::label(
            painter,
            layers::LABELS,
            (at, over),
            side.outward(),
            kind,
            text,
            (upright, wide),
            color_of(i),
            m,
            net_pick(i),
        );
        labels.push(NetLabel {
            net: name.clone(),
            text: text.to_owned(),
            pin: Some(path.clone()),
            on: point(at),
            at: point(end),
            kind,
        });
        uprights.push(upright);
    }
    // Labels on wires.
    for flag in &cx.laid.wired.flags {
        let net = &nets[flag.net];
        let style = cx.laid.sheet.net_style.get(&net.name).copied();
        let kind = style.or(net.rail.map(rail_label)).unwrap_or(LabelKind::Net);
        let rail = matches!(kind, LabelKind::Supply | LabelKind::Ground);
        let across = rail && flag.out.0 == 0;
        let (color, pick) = (color_of(flag.net), net_pick(flag.net));
        let end = draw::label(
            painter,
            layers::LABELS,
            (flag.at, 0),
            flag.out,
            kind,
            &net.text,
            (across, false),
            color,
            m,
            pick,
        );
        // A label beside a bus ends the entry there; one on a wire stands on it.
        if !cx.laid.wired.taps.iter().any(|t| t.at == flag.at) {
            painter.push(layers::JUNCTIONS, draw::dot(flag.at, m.tenths(3), color), pick);
        }
        labels.push(NetLabel {
            net: net.name.clone(),
            text: net.text.clone(),
            pin: None,
            on: point(flag.at),
            at: point(end),
            kind,
        });
        uprights.push(across);
    }
    // Pins connected to no other pin that are marked `nc` or stated to be left open: a red cross.
    for (s, sym) in syms.iter().enumerate() {
        for pin in &sym.pins {
            let marked = design
                .nodes()
                .get(&pin.path)
                .is_some_and(|node| node.nc.is_some());
            let alone = net_of_pin
                .get(&pin.path)
                .and_then(|n| net_index.get(n.as_str()))
                .is_none_or(|&i| nets[i].terms.len() <= 1);
            if alone && (marked || pin_style.get(&pin.path) == Some(&LabelKind::NoConnect)) {
                painter.made_by = Some(painter.know(Source::Open(pin.path.clone())));
                let out = pin.side.outward();
                // The name of a bus member stands on the lead: the cross comes after it.
                let past = if pin.combed { g / 2 } else { 0 };
                draw::label(
                    painter,
                    layers::LABELS,
                    (add(add(offset[s], pin.at), scale(out, past)), g / 2),
                    out,
                    LabelKind::NoConnect,
                    "",
                    (true, false),
                    match sym.shape {
                        symbol::Shape::Block { .. } | symbol::Shape::Tab { .. } => style::BLOCK,
                        _ => style::INK,
                    },
                    m,
                    id(PickTarget::Pin(pin.path.clone())),
                );
            }
        }
    }
    painter.glow = None;
    painter.made_by = None;
    (labels, uprights)
}
/// The layers whose lines a text may not lie on.
const WIRES: [crate::LayerId; 4] = [layers::WIRES, layers::HOPS, layers::TWISTS, layers::BUMPS];
/// Names, values and stated fields of drawn symbols and ports, outside them, each in the first clear
/// spot; returns the room left.
fn fields(
    cx: &Ctx<'_>,
    painter: &mut Painter,
    labels: &[NetLabel],
    upright: &[bool],
    traces: &Traces,
) -> Spots {
    let (m, g) = (cx.m, cx.m.g);
    let Sheet { local, .. } = &cx.laid.sheet;
    let Arranged { frames, .. } = &cx.laid.arranged;
    let id = |target: PickTarget| cx.id(target);
    // Fields outside the boxes: names and values of drawn symbols and ports, names and stated fields of
    // traces, each in the first clear spot.
    let mut room = Spots::new(4 * g);
    let mut keep: Vec<((i64, i64), (i64, i64))> = Vec::with_capacity(local.len());
    for (s, sym) in local.iter().enumerate() {
        let xf = frames[s];
        for (k, (a, b)) in symbol::keep_outs(sym, m).into_iter().enumerate() {
            let rect = xf.area(a, b);
            if k == 0 {
                keep.push(rect);
            }
            room.take(rect);
        }
    }
    for (label, &upright) in labels.iter().zip(upright) {
        let at = (label.on.x.0, label.on.y.0);
        let d = unit(at, (label.at.x.0, label.at.y.0));
        let reach = label_reach(label.kind, &label.text, upright, m);
        let end = add(at, scale(d, reach));
        let across = scale((d.1.abs(), d.0.abs()), g);
        let (p, q) = (add(at, (-across.0, -across.1)), add(end, across));
        room.take(((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1))));
    }
    // The wires as they are drawn: turns nest, and pairs swing.
    for item in WIRES.iter().filter_map(|l| painter.layers.get(l)).flatten() {
        let crate::Shape::Polyline(line) = &item.shape else {
            continue;
        };
        if item.style.cutout.is_some() {
            continue;
        }
        for w in line.points.windows(2) {
            let (a, b) = ((w[0].x.0, w[0].y.0), (w[1].x.0, w[1].y.0));
            room.wire(a, b, line.width.0 / 2, item.pick);
        }
    }
    // Junctions and twisted pairs (their strands swing across both tracks) count as wires a field
    // would rather not lie on.
    for j in &traces.junctions {
        let p = (j.at.x.0, j.at.y.0);
        room.mark(((p.0 - g / 2, p.1 - g / 2), (p.0 + g / 2, p.1 + g / 2)));
    }
    for (t, _, _) in &traces.twists {
        for w in t.mid.windows(2) {
            let (a, b) = (w[0], w[1]);
            let pad = g * 3 / 4;
            room.mark((
                (a.0.min(b.0) - pad, a.1.min(b.1) - pad),
                (a.0.max(b.0) + pad, a.1.max(b.1) + pad),
            ));
        }
    }
    let pad = m.tenths(2);
    // Those with a clear spot beside them first, then by how far away theirs is: a spot further out goes to the
    // symbol it is nearest to.
    let beside = |s: usize| {
        let size = symbol::field_size(&local[s].fields, m);
        (size, spots::around_near(keep[s], size, m.tenths(4), g))
    };
    let outside = |s: &usize| {
        let sym = &local[*s];
        !matches!(sym.shape, symbol::Shape::Box { .. } | symbol::Shape::Block { .. })
            && !sym.fields.is_empty()
    };
    let mut order: Vec<(usize, usize)> = (0..local.len())
        .filter(outside)
        .map(|s| {
            let (size, candidates) = beside(s);
            let first = room.first_clear(size, candidates, pad);
            (first.saturating_sub(spots::NEAR), s)
        })
        .collect();
    order.sort_unstable();
    for (s, sym) in order.into_iter().map(|(_, s)| (s, &local[s])) {
        let (size, candidates) = beside(s);
        let pick = id(PickTarget::Instance(sym.instance.clone()));
        if let Some((center, under)) = room.choose(size, candidates, pad) {
            // Over lines the text glows.
            painter.glow = under.then(|| draw::glow_of(m));
            symbols::draw_fields(painter, &sym.fields, center, style::INK, m, pick, layers::FIELDS);
            painter.glow = None;
        }
    }
    room
}
/// Net names on the traces themselves.
fn net_names(cx: &Ctx<'_>, painter: &mut Painter, mut room: Spots, traces: &Traces) {
    let Traces {
        verticals,
        junctions,
        turned,
        twists,
        ..
    } = traces;
    let (m, g) = (cx.m, cx.m.g);
    let options = cx.options;
    let flagged: BTreeSet<usize> = cx.laid.wired.flags.iter().map(|f| f.net).collect();
    let Sheet { nets, net_paths, .. } = &cx.laid.sheet;
    let Arranged { syms, offset, .. } = &cx.laid.arranged;
    let segs = &cx.laid.wired.segs;
    let color_of = |i: usize| cx.color_of(i);
    let net_pick = |i: usize| cx.net_pick(i);
    // Net names on the traces themselves: on every branch, as near its pin as there is room, reading
    // along the trace, on a subtle backdrop; never on another label.
    let half_h = half_cell(m);
    // Crossings (drawn as hops) and junctions are no place for a label.
    for (&i, list) in segs {
        for &(a, b) in list.iter().filter(|(a, b)| a.1 == b.1) {
            let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
            for x in draw::crossings(verticals, i, lo, hi, a.1) {
                room.take(((x - g, a.1 - g / 2), (x + g, a.1 + g / 2)));
            }
        }
    }
    for j in junctions {
        let p = (j.at.x.0, j.at.y.0);
        room.take(((p.0 - g / 2, p.1 - g / 2), (p.0 + g / 2, p.1 + g / 2)));
    }
    // Nor are turns, least of all one grown over a crossing.
    for &(a, b) in turned {
        room.take(((a.0 - g / 4, a.1 - g / 4), (b.0 + g / 4, b.1 + g / 4)));
    }
    // Nor is a twisted pair: its strands swing across both tracks.
    for (t, _, _) in twists {
        for w in t.mid.windows(2) {
            let (a, b) = (w[0], w[1]);
            let pad = g * 3 / 4;
            room.take((
                (a.0.min(b.0) - pad, a.1.min(b.1) - pad),
                (a.0.max(b.0) + pad, a.1.max(b.1) + pad),
            ));
        }
    }
    // The member's name at its entry into a bus, before anything else has the room.
    for tap in cx.laid.wired.taps.iter().filter(|t| !flagged.contains(&t.net)) {
        let cable = nets[tap.bus].bus.iter().flat_map(|c| &c.members);
        let Some((_, name)) = cable.into_iter().find(|(net, _)| net == &nets[tap.net].name) else {
            continue;
        };
        let half = text_width(name, m.text()) / 2 + m.tenths(3);
        let own = segs.get(&tap.net).map_or(&[][..], Vec::as_slice);
        // Without a straight run for it, beside the entry.
        let (at, vertical) = bus::name_spot(own, tap.at, half).unwrap_or((
            add(tap.at, (0, m.tenths(8) * (tap.at.1 - tap.on.1).signum())),
            false,
        ));
        let (hx, hy) = if vertical { (half_h, half) } else { (half, half_h) };
        room.take(((at.0 - hx, at.1 - hy), (at.0 + hx, at.1 + hy)));
        let ink = (color_of(tap.net), m);
        bus::member(painter, at, vertical, name, ink, net_pick(tap.net));
    }
    // A net with labels on its wires needs no more names there.
    for (&i, list) in segs.iter().filter(|(i, _)| !flagged.contains(i)) {
        let net = &nets[i];
        let stated = net_paths
            .get(net.name.as_str())
            .and_then(|p| options.fields.get(*p))
            .cloned()
            .unwrap_or_default();
        let mut text = net.text.clone();
        for field in stated {
            text.push_str("  ");
            text.push_str(&field);
        }
        let half_w = text_width(&text, m.text()) / 2 + m.tenths(3);
        let pins_at: BTreeSet<Xy> = net
            .terms
            .iter()
            .map(|t| add(offset[t.sym], syms[t.sym].pins[t.pin].at))
            .collect();
        for branch in spots::branches(list, &pins_at) {
            let mut found = None;
            'branch: for &(a, b) in &branch {
                let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
                let len = (b.0 - a.0).abs() + (b.1 - a.1).abs();
                let mut s = half_w + g / 2;
                while s + half_w + g / 2 <= len {
                    let c = add(a, scale(d, s));
                    let vertical = d.0 == 0;
                    let (hx, hy) = if vertical {
                        (half_h, half_w)
                    } else {
                        (half_w, half_h)
                    };
                    let rect = ((c.0 - hx, c.1 - hy), (c.0 + hx, c.1 + hy));
                    if room.clear(rect) && !room.crossed(rect, net_pick(i)) {
                        found = Some((c, vertical, rect));
                        break 'branch;
                    }
                    s += g;
                }
            }
            let Some((c, vertical, rect)) = found else {
                continue;
            };
            room.take(rect);
            // The backdrop hugs the text more closely than the room the label keeps free.
            let (tw, th) = (text_width(&text, m.text()) / 2 + m.tenths(1), m.text() * 55 / 100);
            let (hx, hy) = if vertical { (th, tw) } else { (tw, th) };
            painter.made_by = net_pick(i).map(SourceId::from);
            draw::backdrop(
                painter,
                layers::FIELDS,
                (c.0 - hx, c.1 - hy),
                (c.0 + hx, c.1 + hy),
                th,
                m,
            );
            painter.push(
                layers::FIELDS,
                draw::rotated_text(
                    c,
                    &text,
                    m.text(),
                    vertical,
                    crate::HAlign::Center,
                    crate::VAlign::Middle,
                    color_of(i),
                ),
                net_pick(i),
            );
            painter.made_by = None;
        }
    }
}
