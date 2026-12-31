//! Drawing a sheet that is laid out ([`zap_geom::schematic::Laid`]) into a [`Scene`]: [`draw_sheet`].
//!
//! [`NetColors`] colors the nets and `paint` paints the layout with the shapes of `symbol` and `draw`. Painting
//! reads the layout and places only text in the room left, so a new look (a theme, a hovered net, an
//! animation frame) paints again without laying out again.
//!
//! The returned [`Schematic`] carries the scene, a map from pick ids to instances, pins and nets, and the
//! placed structure (symbols, wires, junctions, labels) the scene was drawn from.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
pub use zap_geom::schematic::Cut;
use zap_geom::schematic::symbol::{Interior, Orient};
use zap_geom::schematic::{Arranged, DesignNets, Laid, Metrics, Xy, add, point};
use zap_model::Path;
pub use zap_model::schematic::{Mode, Theme};
use zap_model::schematic::{Options, SymbolKind};

use crate::schematic::draw::Painter;
use crate::{Grid, Layer, LayerRole, NetColors, PickId, Scene, Shape, Source, SourceId, Style};

mod bus;
mod draw;
mod fields;
mod measures;
mod paint;
mod pair;
mod sheet;
mod style;
mod symbol;

#[cfg(test)]
mod tests;
pub use measures::Measures;
pub use sheet::{
    Bus, BusEntry, Junction, NetLabel, NetPiece, OpenSheet, PickTarget, PlacedPin, PlacedSymbol, Schematic,
    Wire,
};

/// The layers of a realized sheet; ids are fixed, so consumers may cache per layer.
pub mod layers {
    use crate::LayerId;

    /// Symbol bodies, block frames, instance names and values.
    pub const SYMBOLS: LayerId = LayerId(1);
    /// Pin leads and pin names.
    pub const PINS: LayerId = LayerId(2);
    pub const WIRES: LayerId = LayerId(3);
    pub const JUNCTIONS: LayerId = LayerId(4);
    /// Net labels and rail symbols.
    pub const LABELS: LayerId = LayerId(5);
    /// Names, values and stated fields outside box symbols, and the names of traces.
    pub const FIELDS: LayerId = LayerId(6);
    /// Turns laid over the lines they cross, and the strand in front where a twisted pair crosses itself.
    pub const HOPS: LayerId = LayerId(7);
    /// Outlines of box symbols and block frames: above the pin leads that end on them.
    pub const OUTLINES: LayerId = LayerId(8);
    /// Twisted differential pairs, over the traces they pass.
    pub const TWISTS: LayerId = LayerId(9);
    /// The bumps of hops, over everything they cross (turns and twists included).
    pub const BUMPS: LayerId = LayerId(10);
    /// The glows of symbols, pins and outlines: below all of them, so a body's glow fades what runs
    /// behind it but never its own leads.
    pub const GLOWS: LayerId = LayerId(11);
    /// Blocks drawn open: under everything their own sheets draw. Only there when one is.
    pub const FRAMES: LayerId = LayerId(12);
}

/// The name of the layer with the boxes of the blocks drawn open: each has a sheet on it.
pub const FRAMES: &str = "frames";

/// Draws `laid`, the sheet of the instance at `sheet` laid out with `options`.
///
/// Pure and deterministic: the same input gives equal output, item for item.
pub fn draw_sheet(nets: &DesignNets<'_>, sheet: &Path, options: &Options, laid: &Laid<'_>) -> Schematic {
    draw_sheet_in(nets, sheet, options, laid, &NetColors::of(nets, options))
}

/// [`draw_sheet`] with the colors of the design's nets computed already: they are the same on every sheet.
pub fn draw_sheet_in(
    nets: &DesignNets<'_>,
    sheet: &Path,
    options: &Options,
    laid: &Laid<'_>,
    colors: &NetColors,
) -> Schematic {
    let m = Metrics::of(options);
    let (picks, ids) = assign_picks(pick_targets(laid, sheet));
    let mut painted = paint::paint(nets, sheet, options, laid, colors, &ids, m);
    let mut sources = std::mem::take(&mut painted.painter.sources);
    sources.extend(
        picks
            .iter()
            .map(|(id, target)| (SourceId::from(*id), Source::from(target))),
    );
    Schematic {
        scene: scene(painted.painter, options, m),
        picks,
        sources,
        symbols: placed_symbols(laid),
        wires: painted.wires,
        junctions: painted.junctions,
        labels: painted.labels,
        buses: bus::buses(laid),
        cuts: Vec::new(),
        open: Vec::new(),
        moved: Vec::new(),
        diagnostics: laid.sheet.diagnostics.clone(),
    }
}

/// What the sheet drawn as `drawn` puts into its block when that is drawn open.
pub fn interior(laid: &Laid<'_>, drawn: &Schematic) -> Interior {
    let arranged = &laid.arranged;
    let xy = |p: Point2| (p.x.0, p.y.0);
    let contents = drawn.scene.bounds_2d();
    Interior {
        tab: arranged
            .tab
            .map(|t| (laid.sheet.local[t].clone(), arranged.frames[t])),
        contents: contents.map_or(((0, 0), (0, 0)), |(lo, hi)| (xy(lo), xy(hi))),
    }
}

/// Says how far the view of a sheet has moved its symbols ([`Schematic::cuts`], [`PlacedSymbol::aside`]), and which of
/// them have a stated position ([`Schematic::moved`]).
pub fn move_aside(drawn: &mut Schematic, cuts: Vec<Cut>, aside: &BTreeMap<Path, Xy>, moved: Vec<Path>) {
    drawn.cuts = cuts;
    drawn.moved = moved;
    for symbol in drawn.symbols.iter_mut().filter(|s| s.kind != SymbolKind::Port) {
        symbol.aside = aside.get(&symbol.instance).copied().map_or(symbol.aside, point);
    }
}

/// Draws the sheet `inner` of the block at `block` into the open block on `outer`, the origin of `inner` at `at`.
pub fn inline(outer: &mut Schematic, block: &Path, inner: Schematic, at: Xy) {
    let by = point(at);
    let moved = |p: &mut Point2| {
        p.x.0 += by.x.0;
        p.y.0 += by.y.0;
    };
    let Schematic {
        scene,
        picks,
        sources,
        symbols,
        mut wires,
        mut junctions,
        labels,
        buses,
        cuts,
        open,
        moved: mut aside,
        diagnostics,
    } = inner;
    outer.moved.append(&mut aside);
    for (id, layer) in scene.layers {
        let into = outer.scene.layers.entry(id).or_insert_with(|| Layer {
            items: crate::Items::default(),
            ..layer.clone()
        });
        into.items.extend(layer.items.into_iter().map(|mut item| {
            item.shape.translate(by.x, by.y);
            item
        }));
    }
    for (id, target) in picks {
        outer.picks.entry(id).or_insert(target);
    }
    for (id, source) in sources {
        outer.sources.entry(id).or_insert(source);
    }
    if let Some(symbol) = outer.symbols.iter_mut().find(|s| s.instance == *block) {
        symbol.open = true;
        outer.open.push(OpenSheet {
            sheet: block.clone(),
            at: by,
            min: symbol.min,
            max: symbol.max,
            cuts,
        });
    }
    outer.open.extend(open.into_iter().map(|mut sheet| {
        [&mut sheet.at, &mut sheet.min, &mut sheet.max]
            .into_iter()
            .for_each(moved);
        sheet
    }));
    outer.symbols.extend(symbols.into_iter().map(|mut symbol| {
        [
            &mut symbol.origin,
            &mut symbol.min,
            &mut symbol.max,
            &mut symbol.aside,
        ]
        .into_iter()
        .chain(symbol.pins.iter_mut().map(|pin| &mut pin.at))
        .for_each(moved);
        symbol
    }));
    outer.symbols.sort_by(|a, b| a.instance.cmp(&b.instance));
    wires
        .iter_mut()
        .flat_map(|w| [&mut w.from, &mut w.to])
        .for_each(moved);
    junctions.iter_mut().for_each(|j| moved(&mut j.at));
    outer.wires.append(&mut wires);
    outer.junctions.append(&mut junctions);
    sort_wires(&mut outer.wires, &mut outer.junctions);
    outer.labels.extend(labels.into_iter().map(|mut label| {
        [&mut label.on, &mut label.at].into_iter().for_each(moved);
        label
    }));
    outer.buses.extend(buses.into_iter().map(|mut bus| {
        let lines = bus.wires.iter_mut().flat_map(|(a, b)| [a, b]);
        let entries = bus.entries.iter_mut().flat_map(|e| [&mut e.at, &mut e.on]);
        lines.chain(entries).for_each(moved);
        bus
    }));
    outer.diagnostics.extend(diagnostics);
}

/// Shows a sheet drawn in the light palette in `theme`: every item, layer, the grid and the background.
pub fn recolor(scene: &mut Scene, theme: Theme) {
    scene.background = theme.color(scene.background);
    if let Some(grid) = scene.grid.as_mut() {
        grid.color = theme.color(grid.color);
    }
    for layer in scene.layers.values_mut() {
        layer.color = theme.color(layer.color);
        let recolored = |(): &(), _: &mut Shape, style: &mut Style| {
            style.color = style.color.map(|c| theme.color(c));
            style.fade_to = style.fade_to.map(|c| theme.color(c));
            style.hatch = style.hatch.map(|(c, w)| (theme.color(c), w));
        };
        layer.items.change(|_| Some(()), recolored);
    }
}

/// Everything on the sheet that can be picked: instances and their pins, ports, nets.
fn pick_targets(laid: &Laid<'_>, sheet: &Path) -> BTreeSet<PickTarget> {
    let mut targets: BTreeSet<PickTarget> = BTreeSet::new();
    for (sym, raw) in laid.arranged.syms.iter().zip(&laid.sheet.raws) {
        if raw.port {
            targets.extend(sym.pins.iter().map(|p| PickTarget::Port(p.path.clone())));
        } else {
            targets.insert(PickTarget::Instance(sym.instance.clone()));
            targets.extend(sym.pins.iter().map(|p| PickTarget::Pin(p.path.clone())));
        }
    }
    // The members a comb shows are pins or ports of their symbol, and what it gathers or takes apart is a bus.
    for (sym, raw) in laid.sheet.local.iter().zip(&laid.sheet.raws) {
        for comb in &sym.combs {
            let paths = comb.entries.iter().map(|e| &e.path).chain([&comb.port]);
            targets.extend(paths.map(|path| match raw.port {
                true => PickTarget::Port(path.clone()),
                false => PickTarget::Pin(path.clone()),
            }));
        }
    }
    targets.extend(laid.sheet.nets.iter().enumerate().map(|(i, net)| match &net.bus {
        Some(cable) => PickTarget::Bus(cable.port.clone()),
        None => PickTarget::Net(laid.sheet.pick_name(sheet, i)),
    }));
    targets
}

/// The symbols as placed on the sheet.
fn placed_symbols(laid: &Laid<'_>) -> Vec<PlacedSymbol> {
    let Arranged {
        tab,
        frames,
        fixed,
        syms,
        offset,
        auto_of,
        column,
        ..
    } = &laid.arranged;
    syms.iter()
        .enumerate()
        .map(|(s, sym)| {
            let off = offset[s];

            let (origin, quarter_turns, automatic) = stated_pose(laid, s);
            PlacedSymbol {
                instance: sym.instance.clone(),
                kind: sym.kind,
                column: auto_of
                    .get(&s)
                    .map_or(0, |&a| u32::try_from(column[a]).unwrap_or(u32::MAX)),
                fixed: fixed[s].is_some() && Some(s) != *tab,
                origin: point(origin),
                quarter_turns,
                automatic,
                mirror: frames[s].mirror,
                aside: Point2::ORIGIN,
                open: false,
                min: point(add(off, sym.min)),
                max: point(add(off, sym.max)),
                pins: placed_pins(laid, s),
            }
        })
        .collect()
}

/// The origin and the turn that keep the symbol `s` where it is, and whether it needs no turn for that. A drawing of two
/// pins that the arrangement turned counts from the drawing itself, as a stated turn does.
fn stated_pose(laid: &Laid<'_>, s: usize) -> (Xy, u8, bool) {
    let (frame, sym) = (laid.arranged.frames[s], &laid.sheet.local[s]);
    let as_is = (frame.off, frame.quarter % 4, frame.quarter % 4 == 0);
    let recipe = laid.sheet.rebuild.get(s).and_then(Option::as_ref);
    let (Some(recipe), [a, b]) = (recipe.filter(|r| r.passive.is_some()), &sym.pins[..]) else {
        return as_is;
    };
    let drawn = Orient::drawn(&recipe.pins);
    let (start, end) = if drawn.first == 0 {
        (a.at, b.at)
    } else {
        (b.at, a.at)
    };
    let quarter = match ((end.0 - start.0).signum(), (end.1 - start.1).signum()) {
        (1, _) => 0,
        (-1, _) => 2,
        (_, 1) => 1,
        _ => 3,
    };
    // Mirrored before it is turned, a turn of the drawing goes the other way round.
    let turned = if frame.mirror { 4 - quarter } else { quarter };
    let usual = Orient::usual(&recipe.pins);
    let stands = Orient {
        vertical: start.0 == end.0,
        first: if start == (0, 0) {
            drawn.first
        } else {
            1 - drawn.first
        },
    };
    let automatic = as_is.2 && stands == usual && start == (0, 0);
    (frame.apply(start), (frame.quarter + turned) % 4, automatic)
}
/// The pins of the symbol `s` by path, those gathered into a bus included.
fn placed_pins(laid: &Laid<'_>, s: usize) -> Vec<PlacedPin> {
    let (sym, off, xf) = (
        &laid.arranged.syms[s],
        laid.arranged.offset[s],
        laid.arranged.frames[s],
    );
    let nets = &laid.sheet.nets;
    let mut pins: Vec<PlacedPin> = Vec::new();
    for pin in &sym.pins {
        // A bus is on no net of its own.
        let net = laid.sheet.net_at(&pin.path).filter(|i| nets[*i].bus.is_none());
        pins.push(PlacedPin {
            path: pin.path.clone(),
            side: pin.side,
            at: point(add(off, pin.at)),
            net: net.map(|i| nets[i].name.clone()),
            bus: pin.bus,
        });
        let gathered = laid.sheet.local[s]
            .combs
            .iter()
            .filter(|c| !c.split && c.port == pin.path);
        pins.extend(gathered.flat_map(|c| &c.entries).map(|e| PlacedPin {
            path: e.path.clone(),
            side: pin.side,
            at: point(xf.apply(e.tip)),
            net: laid.sheet.bundled_net.get(&e.path).cloned(),
            bus: false,
        }));
    }
    pins.sort_by(|a, b| a.path.cmp(&b.path));
    pins
}
/// Wires and junctions by net name, then position; the routing order is an implementation detail.
fn sort_wires(wires: &mut [Wire], junctions: &mut [Junction]) {
    wires.sort_by(|a, b| (&a.net, a.from, a.to).cmp(&(&b.net, b.from, b.to)));
    junctions.sort_by(|a, b| (&a.net, a.at).cmp(&(&b.net, b.at)));
}

fn scene(mut painter: Painter, options: &Options, m: Metrics) -> Scene {
    let mut scene = Scene::new(style::BACKGROUND);
    scene.fonts = vec![options.font.clone()];
    scene.font_weight = Some(700);
    // A dot in the middle of every square: on the integer grid, where connection points and traces lie.
    // Box symbols sit on the square edges between the dots.
    scene.grid = Some(Grid {
        pitch: Nm(m.g),
        origin: Point2::ORIGIN,
        color: style::GRID,
        width: Nm((m.g / 18).max(1)),
        dots: true,
    });
    for (id, name, z) in [
        (layers::FRAMES, FRAMES, 1),
        (layers::SYMBOLS, "symbols", 10),
        (layers::PINS, "pins", 20),
        (layers::OUTLINES, "outlines", 25),
        // Traces lie below symbols, so a body that something runs behind covers it on its backdrop.
        (layers::WIRES, "wires", 5),
        (layers::TWISTS, "twists", 6),
        (layers::HOPS, "hops", 7),
        (layers::BUMPS, "bumps", 8),
        (layers::GLOWS, "glows", 9),
        (layers::JUNCTIONS, "junctions", 40),
        (layers::LABELS, "labels", 50),
        (layers::FIELDS, "fields", 60),
    ] {
        let mut layer = Layer::new(name, LayerRole::Drawing, style::INK, z);
        layer.items = painter.layers.remove(&id).unwrap_or_default().into();
        if id == layers::FRAMES && layer.items.is_empty() {
            continue;
        }
        scene.layers.insert(id, layer);
    }
    recolor(&mut scene, options.theme);
    scene
}

/// The pick id of a target: a hash of what it names (`instance:<path>`, `pin:<path>`, `port:<path>`,
/// `net:<name>`, `bus:<path>`), so an id depends on nothing else and survives rebuilds and edits elsewhere in the design.
///
/// Collisions are not resolved by moving ids, which would make an id depend on the other targets: two
/// targets with one id (a chance of about `n² / 2⁶⁵` for `n` targets) share it, and the id picks the
/// first of them in target order.
fn pick_id(target: &PickTarget) -> PickId {
    PickId(Source::from(target).id().0)
}

fn assign_picks(
    targets: BTreeSet<PickTarget>,
) -> (BTreeMap<PickId, PickTarget>, BTreeMap<PickTarget, PickId>) {
    let mut picks = BTreeMap::new();
    let mut ids = BTreeMap::new();
    for target in targets {
        let id = pick_id(&target);
        picks.entry(id).or_insert_with(|| target.clone());
        ids.insert(target, id);
    }
    (picks, ids)
}
