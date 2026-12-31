//! Laying out one schematic sheet: automatic arrangement and wiring as a pure function of the design
//! and the options ([`lay_out`]); drawing the result is `zap_scene::schematic`.
//!
//! - *Symbols.* A part's `symbol` parameter (`std::symbol::Symbol`) picks its drawing from the
//!   [`zap_model::schematic::Library`] (generators by enum variant: passives, transistors, op-amps with
//!   units, a crystal with its case, connectors, boxes with stated pin groups); without one, a two-pin part
//!   named like a passive ([`zap_model::schematic::passive_kind`]) gets the passive's symbol and anything
//!   else a box with its ports as pins (inputs left, outputs right, supply top, return bottom, from
//!   [`Options::roles`], which [`zap_model::schematic::roles_from_meanings`] fills from meanings, or the
//!   name rules in [`zap_model::schematic::role_from_name`]; pins without a role take a side per array or
//!   interface port from what they connect to (see `infer.rs`), the rest split evenly between left and
//!   right), grouped by interface or name stem. A hierarchical instance is a puzzle piece with
//!   its ports on one concave edge; laying out its own path gives its sheet, whose port tab has the same ports
//!   on the convex edge that fits it.
//! - *Arrangement.* Passives turn to fit what they connect, helpers sit by the pins they serve, those on rails
//!   alone below the part that the design says they serve (`hosts.rs`), columns follow signal flow, the order
//!   within a column reduces crossings by barycenter, heights line pins up, separate circuits are packed into
//!   a landscape sheet in the order the supply flows, ties go by path, and everything lies on the grid
//!   ([`Options::grid`]). The design and its rules are in `rules.rs`; see `place.rs` for what stays stable
//!   under small changes.
//! - *Wiring.* A net whose pins all leave into one gap between columns is drawn as orthogonal wires on its
//!   own track there (tracks ordered to save crossings), with junction dots where three segments meet; any
//!   other net gets a label at each pin, and rails (supply and ground nets) get a rail symbol at each pin
//!   instead of wires.
//! - *Buses.* Two interface ports whose nets meet are joined by one line that is laid out like a wire with more
//!   room (`buses.rs`); pins on the net of a member join it by an entry (`taps.rs`).
//! - *Labels.* A net drawn in several pieces has a label on every one of them, at a pin or on a wire: what no
//!   wire shows, two labels with the same text do (`pieces.rs`).
//!
//! `collect` collects what the design says about a sheet, `arrange` places the symbols, `wiring` wires the
//! nets.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::schematic::{
    DesignNets, Laid, Metrics, Xy, add, label_reach, round_down, round_up, scale, symbol, text_width,
};
use zap_model::schematic::{LabelKind, Options, PassiveKind, PinRole, RailKind};
use zap_model::{Path, Value};

pub use crate::schematic::layouts::Layouts;
use crate::schematic::layouts::{Round, Settled};
use crate::schematic::maze::Maze;
use crate::schematic::open::Interiors;

mod arrange;
mod buses;
mod cluster;
mod collect;
mod flow;
mod hosts;
mod infer;
mod layouts;
mod loops;
mod maze;
pub mod open;
mod order;
mod orient;
mod pack;
mod pieces;
pub mod pinned;
mod place;
mod relate;
pub use relate::{stacked, unmet};
mod route;
mod rules;
mod taps;
mod wiring;
pub mod work;

#[cfg(test)]
mod tests;

/// Lays out the sheet of the instance at `sheet` (the root path for the top component): collects it,
/// arranges it and wires it. What `options` states (positions, wires, label styles) is kept; the rest is
/// arranged and routed around it.
pub fn lay_out<'a>(nets: &'a DesignNets<'_>, sheet: &'a Path, options: &'a Options) -> Laid<'a> {
    lay_out_kept(nets, sheet, options, None)
}

/// [`lay_out`], taking what `kept` has and leaving there what it makes. The result is the same with and without.
fn lay_out_kept<'a>(
    nets: &'a DesignNets<'_>,
    sheet: &'a Path,
    options: &'a Options,
    kept: Option<&Layouts>,
) -> Laid<'a> {
    lay_out_with(nets, sheet, options, &Interiors::new(), kept)
}

/// [`lay_out_kept`] with the blocks of `inside` drawn open.
fn lay_out_with<'a>(
    nets: &'a DesignNets<'_>,
    sheet: &'a Path,
    options: &'a Options,
    inside: &Interiors,
    kept: Option<&Layouts>,
) -> Laid<'a> {
    let m = Metrics::of(options);
    // A bus that finds no way is taken apart beside its blocks, and the sheet laid out again without it.
    let mut loose: BTreeSet<Path> = BTreeSet::new();
    loop {
        let mut collected = collect::collect(nets, sheet, options, &loose, m);
        open::open(&mut collected, inside, m);
        let kept = kept.map(|kept| (kept, layouts::key(&collected, &loose, options, m)));
        match kept.and_then(|(kept, key)| kept.find(key)).as_deref() {
            Some(Round::Loose(ports)) => {
                loose.clone_from(ports);
                continue;
            }
            Some(Round::Settled(settled)) => return settled.with(collected, options),
            None => {}
        }
        let mut arranged = arrange::arrange(&mut collected, options, &BTreeMap::new(), m);
        let held = relate::hold(&collected, &arranged, options, m);
        if !held.is_empty() {
            arranged = arrange::arrange(&mut collected, options, &held, m);
        }
        pieces::settle_names(&collected, &mut arranged, m);
        let mut wired = wiring::wire(&collected, &arranged, m);
        // Blocks order their pins by how their lines leave, and the sheet is laid out again around them.
        if arrange::order_block_pins(&mut collected, &arranged, &wired, m) {
            arranged = arrange::arrange(&mut collected, options, &held, m);
            pieces::settle_names(&collected, &mut arranged, m);
            wired = wiring::wire(&collected, &arranged, m);
        }
        let cramped = match arranged.auto.is_empty() {
            true => BTreeSet::new(),
            false => pieces::cramped(&collected, &arranged, &wired, m),
        };
        if !cramped.is_empty() {
            for i in cramped {
                collected.nets[i].roomy = true;
            }
            arranged = arrange::arrange(&mut collected, options, &held, m);
            pieces::settle_names(&collected, &mut arranged, m);
            wired = wiring::wire(&collected, &arranged, m);
        }
        let mut broken = taps::broken(&collected, &wired);
        if broken.is_empty() {
            broken = taps::tap(&collected, &arranged, &mut wired, m);
        }
        let before = loose.len();
        for t in broken.iter().flat_map(|i| &collected.nets[*i].terms) {
            loose.insert(collected.raws[t.sym].pins[t.pin].clone());
        }
        // Each round takes at least one bus apart; what is stated stays.
        if loose.len() != before {
            if let Some((kept, key)) = kept {
                kept.keep(key, Round::Loose(loose.clone()));
            }
            continue;
        }
        pieces::join_rails(&collected, &mut arranged, &mut wired, m);
        pieces::label_pieces(&collected, &arranged, &mut wired, m);
        arrange::compact_passives(&mut collected.local, &arranged.frames, &wired.segs, m);
        let laid = Laid {
            sheet: collected,
            arranged,
            wired,
        };
        if let Some((kept, key)) = kept {
            kept.keep(key, Round::Settled(Box::new(Settled::of(&laid, options))));
        }
        return laid;
    }
}

/// The stated wires of several nets that draw no bus, as indices into [`Options::wires`], each with an end that can have
/// none: no interface port, or one whose symbol does not have the members side by side. Nothing is arranged for it.
pub fn refused_buses(nets: &DesignNets<'_>, options: &Options) -> Vec<(usize, Path)> {
    let design = nets.design;
    let whole = |p: &Path| !design.nodes().contains_key(p);
    let wires = || {
        let all = options.wires.iter().enumerate();
        all.filter(|(_, w)| whole(&w.from) || whole(&w.to))
    };
    // An end is a port of the sheet, or of an instance that stands on it.
    let mut sheets: BTreeSet<Path> = BTreeSet::new();
    for end in wires().flat_map(|(_, w)| [&w.from, &w.to]) {
        let owner = end.owner(|p| design.instance(p).is_some());
        sheets.extend(owner.scope());
        sheets.insert(owner);
    }
    let m = Metrics::of(options);
    let ports: Vec<BTreeSet<Path>> = sheets
        .iter()
        .map(|sheet| collect::collect(nets, sheet, options, &BTreeSet::new(), m).bus_ports)
        .map(|ports| ports.into_iter().cloned().collect())
        .collect();
    let has = |p: &Path| ports.iter().any(|on| on.contains(p));
    wires()
        .filter(|(_, w)| !ports.iter().any(|on| on.contains(&w.from) && on.contains(&w.to)))
        .map(|(k, w)| {
            (
                k,
                if has(&w.from) {
                    w.to.clone()
                } else {
                    w.from.clone()
                },
            )
        })
        .collect()
}
/// `path` without the leading `prefix`.
fn relative(path: &Path, prefix: &Path) -> Path {
    Path::from_segments(
        path.segments()
            .get(prefix.segments().len()..)
            .unwrap_or_default()
            .to_vec(),
    )
}

/// The parameters a symbol may show as its value, by kind (see [`value_label`]).
pub const SHOWN_PARAMS: &[&str] = &[
    "value",
    "resistance",
    "capacitance",
    "inductance",
    "color",
    "part",
    "z_100mhz",
    "v_z",
    "v_rwm",
    "frequency",
];

/// The parameter shown under a symbol: `value`, else the quantity the kind is about.
fn value_label(params: &BTreeMap<String, Value>, kind: Option<PassiveKind>) -> Option<String> {
    value_names(kind)
        .iter()
        .find_map(|name| params.get(*name))
        .map(|value| short_text(value).unwrap_or_else(|| value.to_string()))
}

/// The fields a struct-valued parameter shows by, most specific first: a curated part's `part`
/// (`PartId { mpn, manufacturer, datasheet, .. }`) shows as its part number.
const SHOWN_FIELDS: &[&str] = &["mpn", "value", "name"];

/// The short form of a parameter value a symbol shows, where it differs from the value as written: text
/// without quotes, a struct by its first [`SHOWN_FIELDS`] field (else its type), an enum variant by its
/// name. `None` for any other value (counts, quantities, ranges), which callers format themselves.
pub fn short_text(value: &Value) -> Option<String> {
    match value {
        Value::Str(text) => Some(text.clone()),
        Value::Struct { ty, fields } => Some(
            SHOWN_FIELDS
                .iter()
                .find_map(|name| fields.get(*name))
                .map_or_else(|| ty.clone(), |v| short_text(v).unwrap_or_else(|| v.to_string())),
        ),
        Value::Variant { variant, .. } => Some(variant.to_string()),
        _ => None,
    }
}

/// The parameters that make the value of a symbol of `kind`, most specific first.
fn value_names(kind: Option<PassiveKind>) -> &'static [&'static str] {
    match kind {
        Some(PassiveKind::Resistor) => &["value", "resistance", "r"],
        Some(PassiveKind::Capacitor | PassiveKind::PolarizedCapacitor) => &["value", "capacitance", "c"],
        Some(PassiveKind::Inductor) => &["value", "inductance", "l"],
        Some(PassiveKind::Ferrite) => &["value", "z_100mhz"],
        Some(PassiveKind::Zener) => &["value", "v_z"],
        Some(PassiveKind::Tvs) => &["value", "v_rwm"],
        Some(PassiveKind::Crystal) => &["value", "frequency"],
        Some(PassiveKind::Diode | PassiveKind::Schottky | PassiveKind::Led) => &["value", "color", "part"],
        None => &["value"],
    }
}

fn rail_of_role(role: Option<PinRole>) -> Option<RailKind> {
    match role? {
        PinRole::Supply => Some(RailKind::Supply),
        PinRole::Return => Some(RailKind::Ground),
        PinRole::Input | PinRole::Output => None,
    }
}

/// The area a label at a pin (connection point `at`) covers, its text included, a little beyond: from
/// the point, which is not in it, along the pin to its far end, and across either one square to each side or, for
/// a rail name written upright beside a vertical pin, half the text's width and a quarter square.
fn label_box(kind: LabelKind, text: &str, pin: &symbol::SymPin, at: Xy, m: Metrics) -> (Xy, Xy) {
    label_area((kind, text, pin.across()), at, pin.side.outward(), m)
}

/// [`label_box`] of a label that leaves the point `at` along `d`; `across`: a rail name written across it.
fn label_area((kind, name, across): (LabelKind, &str, bool), at: Xy, d: Xy, m: Metrics) -> (Xy, Xy) {
    let g = m.g;
    let reach = label_reach(kind, name, across, m).max(g);
    let rail = matches!(kind, LabelKind::Supply | LabelKind::Ground);
    let half = if rail && across && d.0 == 0 {
        g.max(text_width(name, m.text()) / 2 + g / 4)
    } else {
        g
    };
    let across = (d.1.abs() * half, d.0.abs() * half);
    let (p, q) = (
        add(at, (-across.0, -across.1)),
        add(add(at, scale(d, reach + g / 2)), across),
    );
    ((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1)))
}

/// One tree for net `net` through `pins` (connection point, outward direction), grown from `tree` (stated
/// wires, or nothing: then from the first pin to the second): every pin not yet on it is joined by the
/// cheapest path to it. The paths are recorded in `grid`. `None` when a pin cannot be reached.
fn grow(
    grid: &mut Maze,
    net: usize,
    pins: &[(Xy, Xy)],
    mut tree: Vec<(Xy, Xy)>,
    g: i64,
) -> Option<Vec<(Xy, Xy)>> {
    let ends: BTreeSet<Xy> = pins.iter().map(|p| p.0).collect();
    let before = tree.clone();
    let mut joined: BTreeSet<Xy> = tree
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .filter(|p| ends.contains(p))
        .collect();
    for (k, &(at, out)) in pins.iter().enumerate() {
        if joined.contains(&at) {
            continue;
        }
        let mut targets: BTreeMap<Xy, Option<Xy>> = BTreeMap::new();
        for &(a, b) in &tree {
            let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
            let mut p = a;
            loop {
                if !ends.contains(&p) {
                    targets.insert(p, None);
                }
                if p == b {
                    break;
                }
                p = add(p, scale(d, g));
            }
        }
        if tree.is_empty() {
            // The first connection: from this pin to the next one, arriving against its outward.
            let &(next, nout) = pins.get(k + 1)?;
            targets.insert(next, Some((-nout.0, -nout.1)));
        }
        let path = grid.route(net, at, out, &targets)?;
        let end = path.last().copied();
        for pair in path.windows(2) {
            grid.occupy(net, pair[0], pair[1]);
            tree.push((pair[0], pair[1]));
        }
        joined.insert(at);
        if let Some(end) = end.filter(|e| ends.contains(e)) {
            joined.insert(end);
        }
    }
    Some(loops::without_loops(tree, &before, &ends, grid.square()))
}

/// Where the automatic part goes, as a shift of its layout, beside the stated symbols (`fixed`, a box)
/// with room for a track per net that runs between them (`nets`): right, below, left or above, whichever
/// makes the nets between them shortest, at the median offset of their pins along that side. `between`
/// holds, per pin of the automatic part on such a net, the pin, the direction it leaves in and the center
/// of the net's stated pins. Without such nets the part goes right, tops aligned.
fn beside(fixed: (Xy, Xy), auto: (Xy, Xy), between: &[(Xy, Xy, Xy)], nets: usize, g: i64) -> Xy {
    let ((fmin, fmax), (amin, amax)) = (fixed, auto);
    let gap = (4 + i64::try_from(nets).unwrap_or(0)) * g;
    let median = |mut v: Vec<i64>, default: i64| {
        v.sort_unstable();
        v.get(v.len() / 2).copied().unwrap_or(default)
    };
    let dy = median(
        between.iter().map(|(at, _, c)| c.1 - at.1).collect(),
        fmax.1 - amax.1,
    );
    let dx = median(
        between.iter().map(|(at, _, c)| c.0 - at.0).collect(),
        fmin.0 - amin.0,
    );
    let candidates: [Xy; 4] = [
        (fmax.0 + gap - amin.0, dy),
        (dx, fmin.1 - gap - amax.1),
        (fmin.0 - gap - amax.0, dy),
        (dx, fmax.1 + gap - amin.1),
    ];
    let cost = |d: Xy| -> i64 {
        between
            .iter()
            .map(|&(at, out, c)| {
                let p = add(at, d);
                let (ex, ey) = (c.0 - p.0, c.1 - p.1);
                // A pin that leaves away from where its net goes needs a detour around its symbol.
                let away = if out.0 * ex + out.1 * ey < 0 { 4 * g } else { 0 };
                ex.abs() + ey.abs() + away
            })
            .sum()
    };
    let best = if between.is_empty() {
        (candidates[0].0, fmax.1 - amax.1)
    } else {
        candidates
            .into_iter()
            .min_by_key(|&d| cost(d))
            .unwrap_or(candidates[0])
    };
    (round_up(best.0, g), round_down(best.1, g))
}
