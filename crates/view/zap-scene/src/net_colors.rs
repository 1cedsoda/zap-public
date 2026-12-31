//! The color of every net of a design, the same in every view: the schematic draws a net's wires and
//! labels in it on each sheet, the board its ratsnest lines and, when asked, its copper.
//!
//! A color stated for a net wins. Ground is dark gray and supplies are reds; every other net gets a trace
//! color by a stable hash of its name (a bus one color for all its lines), moved on where nets that meet at
//! a part would get the same color or a similar hue.

use std::cell::Cell;
use std::collections::BTreeMap;

use zap_base::color::Rgba;
use zap_base::num::hash::fnv1a64;
use zap_geom::schematic::DesignNets;
use zap_model::schematic::{
    LabelKind, Mode, Options, PinRole, RailKind, Theme, rail_from_name, role_from_name,
};
use zap_model::{Net, Path, Segment};

thread_local! {
    static MADE: Cell<u64> = const { Cell::new(0) };
}
/// The colors of a design's nets, by net name. Written for a light sheet, like all colors of a schematic;
/// a [`Theme`] shows them on another background ([`NetColors::on_board`] on the board's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetColors {
    by_name: BTreeMap<String, Rgba>,
}

impl NetColors {
    /// How often the colors of a whole design were made on this thread. They are the same on every sheet, so a test can
    /// see that drawing one more sheet does not make them again.
    pub fn made() -> u64 {
        MADE.with(Cell::get)
    }

    /// Whether [`NetColors::of`] reads the same from both.
    pub fn same_rules(a: &Options, b: &Options) -> bool {
        a.labels == b.labels && a.net_colors == b.net_colors && a.roles == b.roles
    }
    /// The colors of the nets of `nets`: `options` states colors, label styles (a net labelled as ground
    /// or power is a rail) and pin roles, as it does for the sheets.
    pub fn of(nets: &DesignNets<'_>, options: &Options) -> NetColors {
        MADE.with(|n| n.set(n.get() + 1));
        let list = nets.nets();
        let index: BTreeMap<&str, usize> = list
            .iter()
            .enumerate()
            .map(|(i, n)| (n.name.as_str(), i))
            .collect();
        let on = |path: &Path| {
            nets.net_of(path)
                .and_then(|n| index.get(n.name.as_str()))
                .copied()
        };

        let mut styles: BTreeMap<usize, LabelKind> = BTreeMap::new();
        for (path, kind) in &options.labels {
            // A style stated for a pin is that pin's label only.
            let pin = list.iter().any(|n| n.pins.binary_search(path).is_ok());
            if let (Some(i), false) = (on(path), pin) {
                styles.insert(i, *kind);
            }
        }
        let mut colors: Vec<Option<Rgba>> = list
            .iter()
            .enumerate()
            .map(|(i, net)| rail(net, styles.get(&i).copied(), options).map(|r| rail_color(r, &net.name)))
            .collect();
        for (name, color) in &options.net_colors {
            let i = index
                .get(name.as_str())
                .copied()
                .or_else(|| Path::parse(name).and_then(|p| on(&p)));
            if let Some(slot) = i.and_then(|i| colors.get_mut(i)) {
                *slot = Some(*color);
            }
        }

        // The parts of each net, and how many nets of each part have which trace color so far.
        let parts_of = |net: &Net| -> Vec<Path> {
            let mut parts: Vec<Path> = net
                .pins
                .iter()
                .filter_map(|pin| nets.design.nodes().get(pin).map(|node| node.scope.clone()))
                .collect();
            parts.sort();
            parts.dedup();
            parts
        };
        let mut used: BTreeMap<Path, [u32; TRACES.len()]> = BTreeMap::new();
        let mut groups: BTreeMap<String, usize> = BTreeMap::new();
        // Spare pins come last: whether one is marked as open moves no other color.
        let is_spare = |net: &Net| matches!(net.pins.as_slice(), [pin] if pin.to_string() == net.name);
        let (spare, others): (Vec<_>, Vec<_>) =
            list.iter().zip(&mut colors).partition(|(net, _)| is_spare(net));
        for (net, slot) in others.into_iter().chain(spare) {
            if slot.is_some() {
                continue;
            }
            let parts = parts_of(net);
            let k = *groups.entry(trace_group(&net.name)).or_insert_with(|| {
                let near = |k: usize| -> u32 { parts.iter().filter_map(|p| used.get(p)).map(|u| u[k]).sum() };
                let base = trace_index(&net.name);
                (0..TRACES.len())
                    .map(|step| (base + step) % TRACES.len())
                    .enumerate()
                    .min_by_key(|&(step, k)| {
                        let similar: u32 = (0..TRACES.len()).filter(|&o| HUES[o] == HUES[k]).map(near).sum();
                        (near(k), similar, step)
                    })
                    .map_or(base, |(_, k)| k)
            });
            for part in parts {
                used.entry(part).or_default()[k] += 1;
            }
            *slot = Some(TRACES[k]);
        }
        NetColors {
            by_name: list
                .iter()
                .zip(colors)
                .map(|(net, color)| (net.name.clone(), color.unwrap_or(GROUND)))
                .collect(),
        }
    }

    /// The color of the net `name`; a net the design does not know gets the trace color of its name.
    pub fn get(&self, name: &str) -> Rgba {
        self.by_name
            .get(name)
            .copied()
            .unwrap_or_else(|| trace_color(name))
    }

    /// `color` as the board shows it: the same hue, light enough for the board's dark background.
    pub fn on_board(color: Rgba) -> Rgba {
        Theme {
            mode: Mode::Dark,
            background: Some(crate::board::BACKGROUND),
        }
        .color(color)
    }
}

/// `color` faded into `background` by `amount` (0 not at all, 255 gone); its alpha stays.
pub fn faded(color: Rgba, background: Rgba, amount: u8) -> Rgba {
    let mix = |c: u8, b: u8| {
        let (c, b, t) = (u32::from(c), u32::from(b), u32::from(amount));
        u8::try_from((c * (255 - t) + b * t + 127) / 255).unwrap_or(u8::MAX)
    };
    Rgba::new(
        mix(color.r, background.r),
        mix(color.g, background.g),
        mix(color.b, background.b),
        color.a,
    )
}

/// The rail `net` is, by the rules the sheets use: the style stated for it, the name it was given, else
/// the first of its pins whose role says so.
fn rail(net: &Net, style: Option<LabelKind>, options: &Options) -> Option<RailKind> {
    match style {
        Some(LabelKind::Supply) => return Some(RailKind::Supply),
        Some(LabelKind::Ground) => return Some(RailKind::Ground),
        Some(_) => return None,
        None => {}
    }
    if let Some(name) = &net.named_by {
        let by_meaning = || match options.roles.get(&Path::parse(&net.name)?)? {
            PinRole::Supply => Some(RailKind::Supply),
            PinRole::Return => Some(RailKind::Ground),
            PinRole::Input | PinRole::Output => None,
        };
        return last_name(name).and_then(rail_from_name).or_else(by_meaning);
    }
    net.pins.iter().find_map(|pin| {
        let role = options
            .roles
            .get(pin)
            .copied()
            .or_else(|| last_name(pin).and_then(role_from_name))?;
        match role {
            PinRole::Supply => Some(RailKind::Supply),
            PinRole::Return => Some(RailKind::Ground),
            PinRole::Input | PinRole::Output => None,
        }
    })
}

fn last_name(path: &Path) -> Option<&str> {
    path.segments().iter().rev().find_map(|segment| match segment {
        Segment::Name(name) => Some(name.as_str()),
        Segment::Index(_) | Segment::Key(_) | Segment::Made(_) => None,
    })
}

const GROUND: Rgba = Rgba::opaque(73, 80, 87);

/// The reds of supplies, told apart by lightness.
const SUPPLIES: [Rgba; 4] = [
    Rgba::opaque(201, 42, 42),
    Rgba::opaque(134, 20, 32),
    Rgba::opaque(232, 82, 82),
    Rgba::opaque(168, 28, 56),
];

fn rail_color(rail: RailKind, name: &str) -> Rgba {
    match rail {
        RailKind::Ground => GROUND,
        RailKind::Supply => SUPPLIES[hashed(name, SUPPLIES.len())],
    }
}

/// Trace colors: hues far enough apart to tell at a glance, at similar weight; none of them a gray (ink,
/// hierarchy and ground are) nor a pure red (supplies and an open pin are).
const TRACES: [Rgba; 10] = [
    Rgba::opaque(12, 133, 99),  // green
    Rgba::opaque(112, 72, 232), // violet
    Rgba::opaque(232, 89, 12),  // orange
    Rgba::opaque(16, 152, 173), // cyan
    Rgba::opaque(194, 37, 92),  // raspberry
    Rgba::opaque(92, 124, 18),  // olive
    Rgba::opaque(37, 99, 235),  // blue
    Rgba::opaque(156, 54, 181), // grape
    Rgba::opaque(184, 134, 0),  // gold
    Rgba::opaque(140, 82, 45),  // brown
];

/// Trace colors with the same number are of similar hue.
const HUES: [u8; TRACES.len()] = [0, 1, 2, 3, 4, 0, 3, 1, 2, 2];

/// The trace color of a name by itself: without indices, so the lines of a bus share one.
pub(crate) fn trace_color(name: &str) -> Rgba {
    TRACES[trace_index(name)]
}

fn trace_index(name: &str) -> usize {
    hashed(&trace_group(name), TRACES.len())
}

/// A net's name without its indices: the lines of a bus share it, and so their color.
fn trace_group(name: &str) -> String {
    name.split('[')
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                part
            } else {
                part.split_once(']').map_or("", |(_, rest)| rest)
            }
        })
        .collect()
}

fn hashed(text: &str, len: usize) -> usize {
    let len = u64::try_from(len).unwrap_or(1).max(1);
    usize::try_from(fnv1a64(text.as_bytes()) % len).unwrap_or(0)
}

#[cfg(test)]
mod tests;
