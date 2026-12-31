//! Buses: a thick line in the color of the interface, and the 45° entries of its members, each with the member's
//! name; first beside the symbols (their combs), then on the sheet.

use std::collections::BTreeMap;

use zap_base::color::Rgba;
use zap_geom::schematic::symbol::{Comb, Entry};
use zap_geom::schematic::{Laid, Metrics, Xf, Xy, add, point, scale, text_width, unit};
use zap_model::Path;

use crate::net_colors::trace_color;
use crate::schematic::draw::{self, Painter, line, polyline};
use crate::schematic::{Bus, BusEntry, layers};
use crate::{HAlign, PickId, SourceId, VAlign};

/// Three times a wire.
pub(crate) fn width(m: Metrics) -> i64 {
    3 * m.line()
}

/// The color of a bus, by the name of its port alone: the same on the sheet of a block and outside.
pub(crate) fn color(port: &Path) -> Rgba {
    let name = port.to_string();
    trace_color(name.rsplit('.').next().unwrap_or(&name))
}

/// How the comb of a symbol is painted: the pick and the color of a pin or port by its path.
pub(crate) type Of<'a, T> = &'a dyn Fn(&Path) -> Option<T>;

/// Draws a comb beside its symbol, moved by `off`.
pub(crate) fn comb(
    painter: &mut Painter,
    comb: &Comb,
    off: Xy,
    m: Metrics,
    (pick, net_color): (Of<'_, PickId>, Of<'_, Rgba>),
) {
    let lw = m.line();
    let spine = comb.spine.map(|p| add(off, p));
    let ink = net_color(&comb.port).unwrap_or_else(|| color(&comb.port));
    let bus = polyline(&spine, width(m), ink);
    painter.push(layers::PINS, bus, pick(&comb.port));
    let half = scale(comb.out, m.g / 2);
    for entry in &comb.entries {
        let ink = net_color(&entry.path).unwrap_or(crate::schematic::style::BLOCK);
        let id = pick(&entry.path);
        // The half square to the connection point of a split belongs to what connects there.
        let start = match entry.attach {
            Some(attach) => attach,
            None => add(entry.tip, (-half.0, -half.1)),
        };
        let way = [start, entry.bend, entry.on].map(|p| add(off, p));
        painter.push(layers::PINS, polyline(&way, lw, ink), id);
        let Entry { tip, bend, .. } = entry;
        let middle = add(off, ((tip.0 + bend.0) / 2, (tip.1 + bend.1) / 2));
        member(painter, middle, comb.out.0 == 0, &entry.name, (ink, m), id);
    }
}

/// The name of a member on its wire, reading along it.
pub(crate) fn member(
    painter: &mut Painter,
    at: Xy,
    vertical: bool,
    name: &str,
    (color, m): (Rgba, Metrics),
    pick: Option<PickId>,
) {
    let text = draw::rotated_text(
        at,
        name,
        m.text(),
        vertical,
        HAlign::Center,
        VAlign::Middle,
        color,
    );
    // On its own wire, which fades behind it as behind the name of a net.
    let glow = painter.glow.take();
    let made_by = painter.made_by;
    painter.made_by = made_by.or(pick.map(SourceId::from));
    let (tw, th) = (text_width(name, m.text()) / 2 + m.tenths(1), m.text() * 55 / 100);
    let (hx, hy) = if vertical { (th, tw) } else { (tw, th) };
    let (lo, hi) = (add(at, (-hx, -hy)), add(at, (hx, hy)));
    draw::backdrop(painter, layers::FIELDS, lo, hi, th, m);
    painter.push(layers::FIELDS, text, pick);
    painter.made_by = made_by;
    painter.glow = glow;
}

/// Draws the entry from `on`, on a bus, to `at`, where the member's wire begins.
pub(crate) fn entry(
    painter: &mut Painter,
    (on, at): (Xy, Xy),
    color: Rgba,
    m: Metrics,
    pick: Option<PickId>,
) {
    painter.push(layers::WIRES, line(&[on, at], m.line(), color), pick);
}

/// The buses of a laid out sheet: those between symbols, then those that symbols take apart, each by port.
pub(crate) fn buses(laid: &Laid<'_>) -> Vec<Bus> {
    let sheet = &laid.sheet;
    let combs = || {
        let all = sheet.local.iter().zip(&laid.arranged.frames);
        all.flat_map(|(sym, xf)| sym.combs.iter().map(move |comb| (comb, *xf)))
    };
    let net_of: BTreeMap<&str, usize> = sheet.net_index.iter().map(|(n, i)| (n.as_str(), *i)).collect();
    let from_comb = |comb: &Comb, xf: Xf, of: &dyn Fn(&Entry) -> Option<String>| -> Vec<BusEntry> {
        let entry = |e: &Entry| BusEntry {
            member: e.name.clone(),
            net: of(e),
            pin: Some(e.path.clone()),
            at: point(xf.apply(e.tip)),
            on: point(xf.apply(e.on)),
        };
        comb.entries.iter().map(entry).collect()
    };
    let spine = |comb: &Comb, xf: Xf| -> Vec<_> {
        let points = comb.spine.map(|p| point(xf.apply(p)));
        points.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let mut out: Vec<Bus> = Vec::new();
    for (i, net) in sheet.nets.iter().enumerate() {
        let Some(cable) = &net.bus else { continue };
        let member = |name: &str| {
            cable
                .members
                .iter()
                .find(|(net, _)| net == name)
                .map(|x| x.1.clone())
        };
        let segs = laid.wired.segs.get(&i).map_or(&[][..], Vec::as_slice);
        let mut wires: Vec<_> = segs.iter().map(|(a, b)| (point(*a), point(*b))).collect();
        let mut entries: Vec<BusEntry> = Vec::new();
        for (comb, xf) in combs().filter(|(comb, _)| sheet.net_at(&comb.port) == Some(i)) {
            wires.extend(spine(comb, xf));
            let by_pin = |e: &Entry| laid.sheet.bundled_net.get(&e.path).cloned();
            entries.extend(from_comb(comb, xf, &by_pin));
        }
        entries.extend(laid.wired.taps.iter().filter(|t| t.bus == i).map(|t| {
            let net = &sheet.nets[t.net].name;
            BusEntry {
                member: member(net).unwrap_or_default(),
                net: Some(net.clone()),
                pin: None,
                at: point(t.at),
                on: point(t.on),
            }
        }));
        out.push(Bus {
            port: cable.port.clone(),
            members: cable
                .members
                .iter()
                .map(|(net, name)| (name.clone(), net.clone()))
                .collect(),
            wires,
            entries,
        });
    }
    let split = combs().filter(|(comb, _)| comb.split).map(|(comb, xf)| {
        let by_pin = |e: &Entry| {
            let name = sheet.net_of_pin.get(&e.path)?;
            net_of.contains_key(name.as_str()).then(|| name.clone())
        };
        let entries = from_comb(comb, xf, &by_pin);
        let members = entries
            .iter()
            .filter_map(|e| Some((e.member.clone(), e.net.clone()?)));
        Bus {
            port: comb.port.clone(),
            members: members.collect(),
            wires: spine(comb, xf),
            entries,
        }
    });
    out.extend(split);
    out.sort_by(|a, b| a.port.cmp(&b.port));
    out
}

/// Where the name of the member goes that leaves a bus at `at`: on its wire's first straight run, if it is long
/// enough for a name `half` wide to either side of its middle.
pub(crate) fn name_spot(wires: &[(Xy, Xy)], at: Xy, half: i64) -> Option<(Xy, bool)> {
    let &(a, b) = wires.iter().find(|(a, b)| *a == at || *b == at)?;
    let far = if a == at { b } else { a };
    let d = unit(at, far);
    let len = (far.0 - at.0).abs() + (far.1 - at.1).abs();
    (len >= 2 * half).then(|| (add(at, scale(d, half)), d.0 == 0))
}
