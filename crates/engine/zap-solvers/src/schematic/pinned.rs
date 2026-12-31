//! The arrangement of a schematic sheet on the solver contract ([`crate::solver`]): where the symbols lie whose position
//! nobody states, one item per symbol.
//!
//! An edit moves no symbol it is not about. What is pinned stays where it is, a new symbol goes by a pin it connects to,
//! and a symbol is placed anew only when something else needs its place: it has grown, or a stated position is there now.
//! The wires are no part of the result. They follow from where the symbols are. The pins of a box stay on the edges they were
//! first put on, whatever is connected later; a box at a stated position has an item for these alone.
//!
//! The first arrangement of a sheet is [`super::lay_out`] as it is, wires in the gaps between its columns included. As long as
//! nothing changed since ([`from::ANEW`]) the sheet is drawn that way; afterwards around the symbols that are there.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zap_base::num::{Nm, Point2};
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::schematic::symbol::Drawn;
use zap_geom::schematic::symbol::{self, Sym};
use zap_geom::schematic::{DesignNets, Laid, Metrics, PinPlan, Raw, Sheet, Xf, Xy};
use zap_model::schematic::{Fixed, Held, Near, Options, PinSlot, Side, SymbolKind};
use zap_model::{Designators, Path};

use super::{Layouts, collect, lay_out_kept, relative};
use crate::board::pinned::{Asker, Outcome, outcome};
use crate::board::place::Spot;
use crate::solver::{
    Answer, Ask, Bounds, Budget, Conflict, Objective, Pin, PinFile, Pins, RunClass, Solved, Solver, SolverId,
    State,
};

/// What a result says of itself.
mod from {
    /// `yes` when the whole sheet was arranged at once.
    pub const ANEW: &str = "anew";
    /// Where the port tab stands.
    pub const TAB: &str = "tab";
}

/// Everything the arrangement reads.
#[derive(Clone, Copy, Debug)]
pub struct ArrangeInput<'a> {
    pub nets: &'a DesignNets<'a>,
    pub sheet: &'a Path,
    pub options: &'a Options,
    /// Where layouts are kept; they change no result.
    pub layouts: &'a Layouts,
}

/// `options` with each part of two pins at a stated position lying as the library has it while one of its pins is open: it is
/// turned to fit what it connects once nobody has a pin of it left to click.
fn while_open(collected: &Collected<'_>, mut options: Options) -> Options {
    let sheet = &collected.sheet;
    let is_open = |pin: &Path| {
        let net = sheet.net_at(pin).and_then(|i| sheet.nets.get(i));
        net.is_none_or(|net| net.terms.len() < 2)
    };
    for raw in sheet.raws.iter().filter(|raw| !raw.port && raw.passive()) {
        if raw.pins.len() == 2
            && raw.pins.iter().any(|pin| is_open(pin))
            && let Some(stated) = options.placements.get_mut(&raw.sym_path)
        {
            stated.quarter_turns.get_or_insert(0);
        }
    }
    options
}

/// Where `result` has the port tab.
fn tab_of(result: &Pins<Seat>) -> Option<Point2> {
    let text = result.from.get(from::TAB)?;
    Spot::try_from(text.clone()).ok().map(|spot| spot.0)
}

/// Which way a drawing of two pins was turned to fit what it connects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Upright,
    Lying,
}

/// Where a symbol lies, and what else the arrangement chose of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seat {
    pub at: Spot,
    /// Quarter turns counterclockwise.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turns: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<Axis>,
    /// The pins of a two-pin drawing from its first end, those of a block along its edge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<String>,
    /// The pins of a box by its edges. A file from before they were kept has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<Sides>,
}

/// The pins on each edge of a box as they were chosen: from the top down, or from left to right.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sides {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub right: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bottom: Vec<String>,
}

impl Sides {
    /// Those of `sym`, the drawing of `raw`, where the arrangement chose them: neither the part nor the kind of drawing says
    /// where the pins of a plain box stand, so what they connect to decides, and each new wire could turn them.
    fn of(raw: &Raw<'_>, sym: &Sym) -> Option<Sides> {
        let is_box = matches!(raw.drawn, Drawn::Box { .. }) && matches!(raw.plan, PinPlan::Auto);
        if !is_box || raw.port || sym.kind == SymbolKind::Block || sym.pins.is_empty() {
            return None;
        }
        let on = |side: Side| {
            let mut pins: Vec<&symbol::SymPin> = sym.pins.iter().filter(|p| p.side == side).collect();
            pins.sort_by_key(|p| match side {
                Side::Left | Side::Right => (-p.at.1, p.at.0),
                Side::Top | Side::Bottom => (p.at.0, p.at.1),
            });
            pins.iter()
                .map(|p| relative(&p.path, raw.path).to_string())
                .collect()
        };
        Some(Sides {
            left: on(Side::Left),
            right: on(Side::Right),
            top: on(Side::Top),
            bottom: on(Side::Bottom),
        })
    }

    fn all(&self) -> [(Side, &Vec<String>); 4] {
        [
            (Side::Left, &self.left),
            (Side::Right, &self.right),
            (Side::Top, &self.top),
            (Side::Bottom, &self.bottom),
        ]
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde calls it with a reference
fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// A sheet that is arranged from its pins, for drawing.
#[derive(Clone, Debug)]
pub struct Arrangement {
    options: Options,
    /// The options with every pinned symbol held.
    around: Options,
    seats: BTreeMap<Path, Seat>,
    anew: bool,
    answer: Answer<Seat>,
    user: String,
    pub outcome: Outcome,
    layouts: Arc<Layouts>,
}

/// Arranges `sheet` from the pins in `file`. `layouts` has those of the same sheet in earlier designs.
pub fn arrange(
    nets: &DesignNets<'_>,
    sheet: &Path,
    options: Options,
    file: Option<&PinFile>,
    ask: &Ask,
    asker: Asker<'_>,
    layouts: Arc<Layouts>,
) -> Arrangement {
    let as_stated = ArrangeInput {
        nets,
        sheet,
        options: &options,
        layouts: &layouts,
    };
    let collected = Collected::new(&as_stated);
    let options = while_open(&collected, options.clone());
    let input = ArrangeInput {
        options: &options,
        ..as_stated
    };
    let (answer, outcome) = outcome(&ArrangeSolver, &input, file, ask, asker);
    let seats = seats(&answer.result);
    let anew = answer.result.from.contains_key(from::ANEW) && outcome.state != State::Stale;
    let sided = sided(&Collected::new(&input), &options, &seats);
    let collected = Collected::new(&ArrangeInput {
        options: &sided,
        ..input
    });
    let mut around = around(&collected, &sided, &seats);
    around.tab_at = tab_of(&answer.result);
    Arrangement {
        options,
        around,
        seats,
        anew,
        answer,
        user: asker.user.to_owned(),
        outcome,
        layouts,
    }
}

impl Arrangement {
    /// `file` with this arrangement; `None` where nothing is to be written.
    pub fn pinned(&self, file: Option<&PinFile>) -> Option<PinFile> {
        if self.answer.result.items.is_empty() {
            return None;
        }
        self.answer.pinned(file, ArrangeSolver::ID, &self.user)
    }
    /// The same arrangement with other designators beside the symbols, which moves none of them.
    #[must_use]
    pub fn with_designators(&self, designators: &Designators) -> Arrangement {
        let mut out = self.clone();
        out.around.designators.clone_from(designators);
        out.options.designators.clone_from(designators);
        out
    }
    /// The same arrangement for a block whose ports are on the edge `side`.
    #[must_use]
    pub fn facing(&self, side: Side) -> Arrangement {
        let mut out = self.clone();
        (out.around.tab_side, out.options.tab_side) = (side, side);
        out.around.tab_at = self.around.tab_at.filter(|_| side == self.around.tab_side);
        out
    }
    /// The options the sheet is drawn with.
    pub fn options(&self) -> &Options {
        &self.options
    }

    /// The layouts made for this sheet, for arranging it in the next design.
    pub fn layouts(&self) -> &Arc<Layouts> {
        &self.layouts
    }

    /// The sheet laid out.
    pub fn lay_out<'a>(&'a self, nets: &'a DesignNets<'_>, sheet: &'a Path) -> Laid<'a> {
        if self.anew {
            let laid = lay_out_kept(nets, sheet, &self.options, Some(&self.layouts));
            // A text that got longer moves columns, and texts are no input: then the symbols count, not the columns.
            let now = read(&laid);
            let is_same = |(path, seat): (&Path, &Seat)| {
                let Some(now) = now.get(path) else { return false };
                let sides = seat.sides.is_none() || seat.sides == now.sides;
                // A stated position is drawn as it is stated.
                let stated = self.options.placements.contains_key(path);
                let bare = |of: &Seat| Seat {
                    sides: None,
                    ..of.clone()
                };
                sides && (stated || bare(seat) == bare(now))
            };
            if self.seats.iter().all(is_same) {
                return laid;
            }
        }
        lay_out_kept(nets, sheet, &self.around, Some(&self.layouts))
    }
}

/// The sheet of an input before anything is placed.
struct Collected<'a> {
    sheet: Sheet<'a>,
    /// Its symbols whose place is chosen here, by their place in the sheet.
    wanted: BTreeMap<usize, Path>,
    /// Those at a stated position whose pins are: they have an item for the pins alone.
    stated: BTreeMap<usize, Path>,
    m: Metrics,
}

impl<'a> Collected<'a> {
    fn new(input: &ArrangeInput<'a>) -> Collected<'a> {
        let ArrangeInput {
            nets, sheet, options, ..
        } = *input;
        let m = Metrics::of(options);
        let sheet = collect::collect(nets, sheet, options, &BTreeSet::new(), m);
        let of = |(s, raw): (usize, &Raw<'_>)| {
            // A stated position is source, and a symbol stated near another one follows it.
            let path = &raw.sym_path;
            let stated = options.placements.contains_key(path) || options.near.contains_key(path);
            (!raw.port && !stated).then(|| (s, path.clone()))
        };
        let wanted = sheet.raws.iter().enumerate().filter_map(of).collect();
        let stated = sheet.raws.iter().zip(&sheet.local).enumerate();
        let stated = stated
            .filter(|(_, (raw, sym))| {
                options.placements.contains_key(&raw.sym_path) && Sides::of(raw, sym).is_some()
            })
            .map(|(s, (raw, _))| (s, raw.sym_path.clone()))
            .collect();
        Collected {
            sheet,
            wanted,
            stated,
            m,
        }
    }

    /// The symbols with an item.
    fn seated(&self) -> impl Iterator<Item = (&usize, &Path)> {
        self.wanted.iter().chain(&self.stated)
    }

    /// The edges of the box `s` as it is collected.
    fn sides(&self, s: usize) -> Option<Sides> {
        Sides::of(self.sheet.raws.get(s)?, self.sheet.local.get(s)?)
    }

    /// A hash of what the symbol `s` is, apart from its texts.
    fn asked(&self, s: usize) -> String {
        let mut read = Fingerprint::new();
        if let Some(raw) = self.sheet.raws.get(s) {
            read.debug(&raw.drawn);
            for pin in &raw.pins {
                read.part(relative(pin, raw.path).to_string().as_bytes());
            }
        }
        if let Some(own) = self.sheet.raws.get(s).and_then(|r| r.own) {
            read.debug(own);
        }
        format!("{:016x}", read.finish() >> 64)
    }

    /// What the symbol `s` covers with `seat`, its texts apart.
    fn covered(&self, s: usize, seat: Xf, axis: Option<symbol::Orient>) -> Option<(Xy, Xy)> {
        let local = self.sheet.local.get(s)?;
        let turned;
        let recipe = self.sheet.rebuild.get(s).and_then(Option::as_ref);
        let sym: &Sym = match (axis, recipe.and_then(|r| Some((r, r.passive?)))) {
            (Some(axis), Some((of, kind))) => {
                turned = symbol::two_terminal(
                    local.instance.clone(),
                    of.name.clone(),
                    of.fields.clone(),
                    kind,
                    of.pins.clone(),
                    Some(axis),
                    self.m,
                );
                &turned
            }
            _ => local,
        };
        let (a, b) = symbol::keep_out(sym, self.m);
        let (a, b) = (seat.apply(a), seat.apply(b));
        Some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))))
    }

    /// The symbols of `seats` that lie on another one or on a stated one, each with what it lies on: of two with an item
    /// the one that `fresh` says is new here, else the later one.
    fn crowded(
        &self,
        options: &Options,
        seats: &BTreeMap<Path, Seat>,
        fresh: &BTreeSet<Path>,
    ) -> BTreeMap<Path, Path> {
        let raws = self.sheet.raws.iter().enumerate().filter(|(_, raw)| !raw.port);
        let boxes: Vec<(&Path, bool, (Xy, Xy))> = raws
            .filter_map(|(s, raw)| {
                let path = &raw.sym_path;
                let (pose, axis, stated) = match options.placements.get(path) {
                    Some(fixed) => (*fixed, None, true),
                    None => {
                        let held = held(raw, seats.get(path)?);
                        (held.pose, held.axis, false)
                    }
                };
                let axis = axis.map(|(vertical, first)| symbol::Orient { vertical, first });
                Some((path, stated, self.covered(s, frame(&pose), axis)?))
            })
            .collect();
        let mut out = BTreeMap::new();
        for (i, (a, a_stated, a_box)) in boxes.iter().enumerate() {
            for (b, b_stated, b_box) in boxes.iter().skip(i + 1) {
                if !overlap(*a_box, *b_box) || out.contains_key(*a) || out.contains_key(*b) {
                    continue;
                }
                let first = match (a_stated, b_stated) {
                    (true, true) => continue,
                    (true, false) => false,
                    (false, true) => true,
                    (false, false) => fresh.contains(*a) && !fresh.contains(*b),
                };
                let (moves, stays) = if first { (a, b) } else { (b, a) };
                out.insert((*moves).clone(), (*stays).clone());
            }
        }
        out
    }
}

fn overlap(a: (Xy, Xy), b: (Xy, Xy)) -> bool {
    a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1
}

fn frame(pose: &Fixed) -> Xf {
    Xf {
        quarter: pose.quarter_turns.unwrap_or(0) % 4,
        mirror: pose.mirror,
        off: (pose.at.x.0, pose.at.y.0),
    }
}

/// `seat` for the symbol `raw`, as the arranger takes it.
pub(super) fn held(raw: &Raw<'_>, seat: &Seat) -> Held {
    let first = seat.pins.first();
    let first = raw
        .pins
        .iter()
        .position(|pin| Some(&relative(pin, raw.path).to_string()) == first);
    Held {
        pose: Fixed {
            at: seat.at.0,
            quarter_turns: Some(seat.turns % 4),
            mirror: seat.mirror,
        },
        axis: seat.axis.map(|axis| (axis == Axis::Upright, first.unwrap_or(0))),
    }
}

/// `options` with the pins of the boxes on the edges where `seats` has them. What the source says of a pin goes first.
fn sided(collected: &Collected<'_>, options: &Options, seats: &BTreeMap<Path, Seat>) -> Options {
    let mut out = options.clone();
    for (s, path) in collected.seated() {
        let raw = &collected.sheet.raws[*s];
        let Some(sides) = seats.get(path).and_then(|seat| seat.sides.as_ref()) else {
            continue;
        };
        // Of a box whose pins the source moves it says all there is to say.
        if raw.pins.iter().any(|pin| options.pins.contains_key(*pin)) || collected.sides(*s).is_none() {
            continue;
        }
        for (side, names) in sides.all() {
            for (order, name) in (1u32..).zip(names) {
                let pin = raw
                    .pins
                    .iter()
                    .find(|p| relative(p, raw.path).to_string() == *name);
                if let Some(pin) = pin {
                    let order = Some(order);
                    out.pins.insert((*pin).clone(), PinSlot { side, order });
                }
            }
        }
    }
    out
}

/// `options` with the symbols of `seats` held where they are and every other one by a held pin it connects to, unless it
/// belongs to a circuit that is new as a whole.
fn around(collected: &Collected<'_>, options: &Options, seats: &BTreeMap<Path, Seat>) -> Options {
    let mut out = options.clone();
    let sheet = &collected.sheet;
    let is_held = |s: usize| {
        let raw = &sheet.raws[s];
        options.placements.contains_key(&raw.sym_path)
            || collected.wanted.contains_key(&s) && seats.contains_key(&raw.sym_path)
    };
    if !collected.wanted.keys().any(|s| is_held(*s)) {
        return out;
    }
    for (s, path) in &collected.wanted {
        let raw = &sheet.raws[*s];
        if let Some(seat) = seats.get(path) {
            out.held.insert(path.clone(), held(raw, seat));
            if sheet.local[*s].kind == SymbolKind::Block {
                let side = sheet.local[*s].pins.first().map(|p| p.side);
                for (order, name) in (1u32..).zip(&seat.pins) {
                    let pin = raw
                        .pins
                        .iter()
                        .find(|p| relative(p, raw.path).to_string() == *name);
                    if let (Some(pin), Some(side)) = (pin, side) {
                        let slot = PinSlot {
                            side,
                            order: Some(order),
                        };
                        out.pins.entry((*pin).clone()).or_insert(slot);
                    }
                }
            }
            continue;
        }
        if options.hosts.contains_key(path) {
            continue;
        }
        let nets = sheet.nets.iter().filter(|n| n.rail.is_none());
        let mut nets: Vec<_> = nets.filter(|n| n.terms.iter().any(|t| t.sym == *s)).collect();
        nets.sort_by_key(|n| n.terms.len());
        let terms = || nets.iter().flat_map(|n| &n.terms).filter(|t| t.sym != *s);
        let is_symbol = |t: usize| !sheet.raws[t].port;
        if terms().any(|t| is_symbol(t.sym) && !is_held(t.sym)) {
            continue;
        }
        if let Some(by) = terms().find(|t| is_symbol(t.sym)) {
            let near = Near {
                anchor: sheet.raws[by.sym].pins[by.pin].clone(),
                quarter_turns: None,
                mirror: false,
            };
            out.near.insert(path.clone(), near);
        }
    }
    out
}

/// Where `laid` has the symbols of its sheet that are no ports.
pub(super) fn read(laid: &Laid<'_>) -> BTreeMap<Path, Seat> {
    let mut out = BTreeMap::new();
    for (s, raw) in laid.sheet.raws.iter().enumerate().filter(|(_, r)| !r.port) {
        let (Some(sym), Some(frame)) = (laid.sheet.local.get(s), laid.arranged.frames.get(s)) else {
            continue;
        };
        let mut pins: Vec<&symbol::SymPin> = sym.pins.iter().collect();
        let passive = laid.sheet.rebuild.get(s).and_then(Option::as_ref);
        let passive = passive.is_some_and(|r| r.passive.is_some()) && pins.len() == 2;
        // The first end of a drawing of two pins is its origin; the edge of a block runs down.
        pins.sort_by_key(|p| match passive {
            true => (p.at.0.abs() + p.at.1.abs(), 0),
            false => (-p.at.1, p.at.0),
        });
        let axis = passive.then(|| match pins.iter().all(|p| p.at.0 == 0) {
            true => Axis::Upright,
            false => Axis::Lying,
        });
        let named = passive || sym.kind == SymbolKind::Block;
        let names = pins.iter().filter(|_| named);
        let seat = Seat {
            at: Spot(Point2::new(Nm(frame.off.0), Nm(frame.off.1))),
            turns: frame.quarter % 4,
            mirror: frame.mirror,
            axis,
            pins: names.map(|p| relative(&p.path, raw.path).to_string()).collect(),
            sides: Sides::of(raw, sym),
        };
        out.insert(raw.sym_path.clone(), seat);
    }
    out
}

fn seats(pins: &Pins<Seat>) -> BTreeMap<Path, Seat> {
    let of = pins.results();
    of.filter_map(|(name, seat)| Some((Path::parse(name)?, seat.clone())))
        .collect()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ArrangeSolver;

impl Solver for ArrangeSolver {
    // Still 1 though the arrangement is better today: a pinned sheet stays as it is until somebody asks for a fresh one, in a frozen
    // context too, and what a pin holds and how its inputs are hashed did not change.
    const ID: SolverId = SolverId {
        name: "arrange",
        version: 1,
    };
    const CLASS: RunClass = RunClass::Background;
    type Input<'a> = ArrangeInput<'a>;
    type Item = Seat;

    /// The symbols with their pins, the nets between them and what is stated about either. The texts beside the symbols
    /// are left out: they move nothing that is there already.
    fn inputs(&self, input: &ArrangeInput<'_>) -> Fingerprint {
        let ArrangeInput { sheet, options, .. } = *input;
        let collected = Collected::new(input);
        let mut read = Fingerprint::new();
        read.part(sheet.to_string().as_bytes());
        for (s, raw) in collected.sheet.raws.iter().enumerate() {
            read.part(raw.sym_path.to_string().as_bytes())
                .part(collected.asked(s).as_bytes());
        }
        for (i, net) in collected.sheet.nets.iter().enumerate() {
            // What a meaning adds is no reason to ask for an arrangement again: it moves no symbol that has its place.
            let rail = net
                .rail
                .filter(|_| !collected.sheet.rails_by_meaning.contains(&i));
            read.debug(&(&net.name, rail));
            for term in &net.terms {
                // As wide on every target: the pins are committed.
                read.write(&(term.sym as u64).to_le_bytes())
                    .write(&(term.pin as u64).to_le_bytes());
            }
        }
        read.debug(&collected.sheet.pin_style)
            .debug(&collected.sheet.net_style)
            .debug(&(options.grid, options.tab_side));
        let here = |path: &Path| path.starts_with(sheet);
        read.debug(
            &options
                .placements
                .iter()
                .filter(|(p, _)| here(p))
                .collect::<Vec<_>>(),
        )
        .debug(&options.near.iter().filter(|(p, _)| here(p)).collect::<Vec<_>>())
        .debug(&options.hosts.iter().filter(|(p, _)| here(p)).collect::<Vec<_>>())
        .debug(&options.pins.iter().filter(|(p, _)| here(p)).collect::<Vec<_>>())
        .debug(&options.wires.iter().filter(|w| here(&w.from)).collect::<Vec<_>>());
        for rule in &options.relations {
            if rule.parts().into_iter().any(here) {
                read.debug(rule);
            }
        }
        read
    }

    fn solve(
        &self,
        input: &ArrangeInput<'_>,
        previous: Option<&Pins<Seat>>,
        _: &Objective,
        bounds: &Bounds,
        budget: Budget,
    ) -> Solved<Seat> {
        let ArrangeInput {
            nets,
            sheet,
            options,
            layouts,
        } = *input;
        let plain = Collected::new(input);
        let mut kept = previous.map(seats).unwrap_or_default();
        let sided = sided(&plain, options, &kept);
        let options = &sided;
        // With the pins where they were, so that a box is as large as it is drawn.
        let collected = Collected::new(&ArrangeInput { options, ..*input });
        kept.retain(|path, _| collected.wanted.values().any(|w| w == path));
        let asked: BTreeMap<&Path, String> =
            plain.seated().map(|(s, path)| (path, plain.asked(*s))).collect();
        let changed: BTreeSet<Path> = asked
            .iter()
            .filter(|(path, asked)| {
                let old = previous.and_then(|p| p.items.get(&path.to_string()));
                old.is_some_and(|old| old.asked != **asked)
            })
            .map(|(path, _)| (*path).clone())
            .collect();
        let mut derivation = Vec::new();
        if !options.relations.is_empty() && !kept.is_empty() {
            let around = around(&collected, options, &kept);
            let related = read(&lay_out_kept(nets, sheet, &around, Some(layouts)));
            for path in options.relations.iter().flat_map(|r| r.parts()) {
                if let (Some(old), Some(new)) = (kept.get_mut(path), related.get(path))
                    && old.at != new.at
                    && bounds.allows(&path.to_string())
                {
                    old.at = new.at;
                    derivation.push(format!("{path}: moved, a relation asks for it"));
                }
            }
        }
        for _ in 0..budget.rounds {
            let mut moves = collected.crowded(options, &kept, &changed);
            moves.retain(|path, _| bounds.allows(&path.to_string()));
            if moves.is_empty() {
                break;
            }
            for (path, on) in moves {
                kept.remove(&path);
                derivation.push(format!("{path}: moved, {on} is there now"));
            }
        }
        let anew = kept.is_empty();
        let found = OnceCell::new();
        let mut around = around(&collected, options, &kept);
        around.tab_at = previous.and_then(tab_of);
        let find = || lay_out_kept(nets, sheet, &around, Some(layouts));
        let mut all = BTreeMap::new();
        for path in collected.wanted.values() {
            let seat = kept
                .get(path)
                .cloned()
                .or_else(|| read(found.get_or_init(find)).get(path).cloned());
            if let Some(seat) = seat {
                all.insert(path.clone(), seat);
            }
        }
        let crowded = collected.crowded(options, &all, &BTreeSet::new());
        let mut result = Pins::default();
        let any = !all.is_empty();
        for (s, path) in &collected.wanted {
            if let Some(seat) = all.get_mut(path).filter(|_| kept.contains_key(path)) {
                seat.sides = collected.sides(*s);
            }
        }
        for (s, path) in &collected.stated {
            if let Some(fixed) = options.placements.get(path) {
                let seat = Seat {
                    at: Spot(fixed.at),
                    turns: fixed.quarter_turns.unwrap_or(0) % 4,
                    mirror: fixed.mirror,
                    axis: None,
                    pins: Vec::new(),
                    sides: collected.sides(*s),
                };
                all.insert(path.clone(), seat);
            }
        }
        if anew && any {
            result.from.insert(from::ANEW.to_owned(), "yes".to_owned());
        }
        if let Some(tab) = collected.sheet.raws.iter().position(|raw| raw.port)
            && let Some(frame) = found.get_or_init(find).arranged.frames.get(tab)
        {
            let at = Spot(Point2::new(Nm(frame.off.0), Nm(frame.off.1)));
            result.from.insert(from::TAB.to_owned(), at.into());
        }
        for (path, seat) in all {
            let mut pin = Pin::solved(asked.get(&path).cloned().unwrap_or_default(), seat);
            pin.unsolved = crowded.get(&path).map(|on| format!("it lies on {on}"));
            result.items.insert(path.to_string(), pin);
        }
        Solved { result, derivation }
    }

    fn verify(&self, input: &ArrangeInput<'_>, result: &Pins<Seat>) -> Vec<Conflict> {
        let seats = seats(result);
        let sided = sided(&Collected::new(input), input.options, &seats);
        let collected = Collected::new(&ArrangeInput {
            options: &sided,
            ..*input
        });
        let mut out = Vec::new();
        for path in collected.wanted.values() {
            let item = path.to_string();
            if !result.items.contains_key(&item) {
                let why = "it has no place".to_owned();
                out.push(Conflict { item, why });
            }
        }
        for (path, on) in collected.crowded(input.options, &seats, &BTreeSet::new()) {
            let item = path.to_string();
            if result.items.get(&item).is_some_and(|p| p.unsolved.is_none()) {
                let why = format!("it lies on {on}");
                out.push(Conflict { item, why });
            }
        }
        out
    }

    fn follow(&self, input: &ArrangeInput<'_>, previous: &Pins<Seat>) -> Pins<Seat> {
        let collected = Collected::new(input);
        let names: BTreeSet<String> = collected.seated().map(|(_, path)| path.to_string()).collect();
        let mut out = previous.clone();
        out.items.retain(|name, _| names.contains(name));
        out
    }
}
