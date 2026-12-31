//! Which interface connections of a sheet are drawn as buses, before anything is placed. Every interface port of a
//! block and of the sheet itself but a power port is one bus pin. Where two interface ports of the sheet share two nets or more, one
//! bus joins them, and the pins of a part in it are gathered into one; the arrangement then treats the bus as one
//! net. A port whose members go to different things is taken apart beside its block instead.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::schematic::symbol::Drawn;
use zap_geom::schematic::{Cable, DesignNets, PinPlan, Raw};
use zap_model::schematic::classify::{self, last_name};
use zap_model::schematic::{BoxLayout, Options, PinRole};
use zap_model::{Net, Path, PortType};

use super::relative;

/// Most ends of one net compared with one another.
const ENDS: usize = 32;

/// The buses of a sheet.
#[derive(Default)]
pub(super) struct Buses<'a> {
    /// The bus each bus pin is on, by the pin: the name it has as a net.
    pub on: BTreeMap<&'a Path, String>,
    /// The members a bus pin of a part gathers, in the order they stand; empty for blocks.
    pub gathered: BTreeMap<&'a Path, Vec<&'a Path>>,
    /// The bus pin each pin gathered into one lies in.
    pub bundled: BTreeMap<&'a Path, &'a Path>,
    pub cables: BTreeMap<String, Cable>,
    /// The port of a block that each pin taken apart from it is a member of.
    pub split: BTreeMap<&'a Path, &'a Path>,
    /// The ports a bus can be drawn to.
    pub open: BTreeSet<&'a Path>,
}

/// An interface port of a symbol with two leaves or more on the sheet.
struct End<'a> {
    raw: usize,
    port: &'a Path,
    /// The interface.
    ty: &'a str,
    leaves: Vec<(&'a Path, Option<&'a Net>)>,
}

/// Finds the buses and puts their pins in place of the members in `raws`. The ports in `loose` are not joined: their
/// bus found no way.
pub(super) fn find<'a>(
    r: &'a DesignNets<'_>,
    sheet: &Path,
    raws: &mut [Raw<'a>],
    options: &Options,
    loose: &BTreeSet<Path>,
) -> Buses<'a> {
    let ends = ends(r, sheet, raws, options);
    let mut out = Buses::default();
    let mut parent: Vec<usize> = (0..ends.len()).collect();
    let mut stated: BTreeSet<usize> = BTreeSet::new();
    let by_port: BTreeMap<&Path, usize> = ends.iter().enumerate().map(|(i, e)| (e.port, i)).collect();
    let can: Vec<bool> = ends
        .iter()
        .map(|end| gathers(&raws[end.raw], end, options))
        .collect();
    for wire in &options.wires {
        if let (Some(&a), Some(&b)) = (by_port.get(&wire.from), by_port.get(&wire.to))
            && can[a]
            && can[b]
        {
            stated.extend([a, b]);
            join(&mut parent, a, b);
        }
    }
    out.open = ends
        .iter()
        .zip(&can)
        .filter(|(_, can)| **can)
        .map(|(end, _)| end.port)
        .collect();
    let part = |i: usize| raws[ends[i].raw].part;
    // The pins a person drew a wire or a label at stay pins.
    let named: BTreeSet<&Path> = options
        .wires
        .iter()
        .flat_map(|w| [&w.from, &w.to])
        .chain(options.labels.keys())
        .collect();
    let mut on_net: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, end) in ends.iter().enumerate() {
        let touched = part(i) && end.leaves.iter().any(|(p, _)| named.contains(*p));
        if !can[i] || touched || loose.contains(end.port) {
            continue;
        }
        let signals: BTreeSet<&str> = end
            .leaves
            .iter()
            .filter_map(|(p, net)| net.filter(|net| !is_rail(p, net, options)))
            .map(|net| net.name.as_str())
            .collect();
        for net in signals {
            on_net.entry(net).or_default().push(i);
        }
    }
    let mut shared: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for list in on_net.values() {
        let list = &list[..list.len().min(ENDS)];
        for (k, a) in list.iter().enumerate() {
            for b in &list[k + 1..] {
                *shared.entry((*a, *b)).or_default() += 1;
            }
        }
    }
    // Two lines of a differential pair between parts are drawn twisted, which says more than a bus of two.
    let twisted = |i: usize| part(i) && ends[i].ty == "DiffPair";
    for ((a, b), n) in shared {
        if n >= 2 && !(twisted(a) && twisted(b)) {
            join(&mut parent, a, b);
        }
    }
    let mut classes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..ends.len() {
        classes.entry(root(&parent, i)).or_default().push(i);
    }
    for class in classes.into_values().filter(|c| c.len() > 1) {
        bundle(&class, (&ends, raws, &stated), &mut out);
    }
    for end in &ends {
        if !raws[end.raw].part && !out.on.contains_key(end.port) {
            out.split
                .extend(end.leaves.iter().map(|(leaf, _)| (*leaf, end.port)));
        }
    }
    for raw in raws.iter_mut() {
        let pins: BTreeSet<&Path> = raw
            .pins
            .iter()
            .map(|pin| out.bundled.get(pin).copied().unwrap_or(pin))
            .collect();
        raw.pins = pins.into_iter().collect();
    }
    out
}

/// Makes one bus of the ends in `class`.
fn bundle<'a>(
    class: &[usize],
    (ends, raws, stated): (&[End<'a>], &[Raw<'a>], &BTreeSet<usize>),
    out: &mut Buses<'a>,
) {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for &i in class {
        let nets: BTreeSet<&str> = ends[i]
            .leaves
            .iter()
            .filter_map(|(_, net)| net.map(|n| n.name.as_str()))
            .collect();
        for net in nets {
            *count.entry(net).or_default() += 1;
        }
    }
    // Called as the port of the sheet itself where it is on the bus, which is its name in the module.
    let Some(called) = class
        .iter()
        .map(|&i| &ends[i])
        .min_by_key(|end| (!raws[end.raw].port, end.port))
    else {
        return;
    };
    let name = called.port.to_string();
    let mut members: BTreeMap<&str, String> = BTreeMap::new();
    let ordered = std::iter::once(called).chain(class.iter().map(|&i| &ends[i]));
    for end in ordered {
        let block = !raws[end.raw].part;
        let mut gathered: Vec<&'a Path> = Vec::new();
        for (leaf, net) in &end.leaves {
            let Some(net) = net else {
                if block {
                    out.bundled.insert(leaf, end.port);
                }
                continue;
            };
            // A block has nothing but its bus pin; of a part, only what goes somewhere in the bus joins it.
            if block || count.get(net.name.as_str()).is_some_and(|n| *n > 1) {
                out.bundled.insert(leaf, end.port);
                gathered.push(leaf);
                members
                    .entry(net.name.as_str())
                    .or_insert_with(|| relative(leaf, end.port).to_string());
            }
        }
        out.on.insert(end.port, name.clone());
        out.gathered
            .insert(end.port, if block { Vec::new() } else { gathered });
    }
    let cable = Cable {
        port: called.port.clone(),
        members: members
            .into_iter()
            .map(|(net, member)| (net.to_owned(), member))
            .collect(),
        stated: class.iter().any(|i| stated.contains(i)),
    };
    out.cables.insert(name, cable);
}

/// The interface ports of the sheet's symbols, by symbol and path.
fn ends<'a>(r: &'a DesignNets<'_>, sheet: &Path, raws: &[Raw<'a>], options: &Options) -> Vec<End<'a>> {
    let objects = r.design.objects();
    let mut out: Vec<End<'a>> = Vec::new();
    for (s, raw) in raws.iter().enumerate() {
        if !matches!(raw.drawn, Drawn::Box { .. }) {
            continue;
        }
        let owner = if raw.port { sheet } else { raw.path };
        let mut ports: BTreeMap<&'a Path, End<'a>> = BTreeMap::new();
        for &pin in &raw.pins {
            // The outermost interface the pin is a member of: an array has no bus of its own.
            let segments = pin.segments();
            let found = (owner.segments().len() + 1..segments.len()).find_map(|n| {
                let (path, object) = objects.get_key_value(&Path::from_segments(segments[..n].to_vec()))?;
                match &object.ty {
                    PortType::Interface(name) => Some((path, name.as_str())),
                    _ => None,
                }
            });
            if let Some((port, ty)) = found {
                let end = ports.entry(port).or_insert_with(|| End {
                    raw: s,
                    port,
                    ty,
                    leaves: Vec::new(),
                });
                end.leaves.push((pin, r.net_of(pin)));
            }
        }
        // A power port has a rail symbol at each pin, on the sheet of a block as outside of it: a bus would only be
        // taken apart again. A person may draw one all the same.
        let drawn = |end: &End<'_>| {
            let role = |(leaf, _): &(&Path, _)| role_of(leaf, options);
            !end.leaves
                .iter()
                .all(|leaf| matches!(role(leaf), Some(PinRole::Supply | PinRole::Return)))
                || options.wires.iter().any(|w| [&w.from, &w.to].contains(&end.port))
        };
        out.extend(
            ports
                .into_values()
                .filter(|end| end.leaves.len() > 1 && drawn(end)),
        );
    }
    out
}

/// Whether the pins of `end` can stand side by side as one bus: where a part states its pins, only when they do.
fn gathers(raw: &Raw<'_>, end: &End<'_>, options: &Options) -> bool {
    if !raw.part {
        return true;
    }
    if end
        .leaves
        .iter()
        .any(|(leaf, _)| options.pins.contains_key(*leaf))
    {
        return false;
    }
    match &raw.plan {
        PinPlan::Auto => true,
        PinPlan::Connector => false,
        PinPlan::Stated(layout) => {
            let names: BTreeSet<String> = end
                .leaves
                .iter()
                .map(|(leaf, _)| relative(leaf, raw.path).to_string())
                .collect();
            stand_together(layout, &names)
        }
    }
}

/// Whether `names` are one run of a group of `layout`.
fn stand_together(layout: &BoxLayout, names: &BTreeSet<String>) -> bool {
    [&layout.left, &layout.right, &layout.top, &layout.bottom]
        .into_iter()
        .flatten()
        .any(|group| {
            group
                .windows(names.len())
                .any(|run| run.iter().all(|n| names.contains(n)))
        })
}

fn role_of(pin: &Path, options: &Options) -> Option<PinRole> {
    let stated = options.roles.get(pin).copied();
    stated.or_else(|| last_name(pin).and_then(classify::role_from_name))
}

fn is_rail(pin: &Path, net: &Net, options: &Options) -> bool {
    let named = net.named_by.as_ref().and_then(|p| last_name(p));
    let is = |role: Option<PinRole>| matches!(role, Some(PinRole::Supply | PinRole::Return));
    let stated = || Path::parse(&net.name).and_then(|net| options.roles.get(&net).copied());
    is(role_of(pin, options))
        || named.and_then(classify::rail_from_name).is_some()
        || (named.is_some() && is(stated()))
}

fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i];
    }
    i
}

fn join(parent: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root(parent, a), root(parent, b));
    parent[a.max(b)] = a.min(b);
}
