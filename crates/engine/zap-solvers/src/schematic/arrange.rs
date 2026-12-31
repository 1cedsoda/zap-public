//! Where each symbol goes: stated positions kept, the rest turned, placed in columns, packed into rows
//! and put beside the stated part; the column router's wires and labels come with it.

use std::collections::{BTreeMap, BTreeSet};

use zap_model::Path;

use super::beside;
use crate::schematic::cluster::Clusters;
use crate::schematic::place;
use crate::schematic::rules::LOOK;
use crate::schematic::{hosts, orient, pack};
use zap_geom::schematic::Layout;
use zap_geom::schematic::symbol;
use zap_geom::schematic::symbol::Sym;
use zap_geom::schematic::{
    Arranged, Metrics, Recipe, Sheet, Wired, Xf, Xy, add, label_reach, length, rail_label, round_down,
    round_up, scale,
};
use zap_geom::schematic::{Evidence, NetInfo, Term};
use zap_model::schematic::Options;
use zap_model::schematic::{Fixed, FixedWire, PinRole, RailKind, Side, SymbolKind};

/// Arranges `sheet`, turning its passives in place to fit what they connect. The symbols in `held` stay where that says,
/// whatever is pinned: a relation is stated.
pub(super) fn arrange<'a>(
    sheet: &mut Sheet<'a>,
    options: &'a Options,
    held: &BTreeMap<Path, Xf>,
    m: Metrics,
) -> Arranged<'a> {
    let (g, h) = (m.g, m.raster());
    let tab = sheet.raws.iter().position(|raw| raw.port);
    let (local, nets, rebuild) = (&mut sheet.local, &sheet.nets, &sheet.rebuild);

    // Stated positions; the symbols as laid out (turned where stated). The port tab has the path of the
    // sheet's instance, whose stated position is one in the parent's sheet.
    let mut fixed: Vec<Option<Xf>> = local
        .iter()
        .enumerate()
        .map(|(s, sym)| {
            if Some(s) == tab {
                return None;
            }
            let at = |f: &Fixed| Xf {
                quarter: f.quarter_turns.unwrap_or(0) % 4,
                mirror: f.mirror,
                off: (round_down(f.at.x.0 + h / 2, h), round_down(f.at.y.0 + h / 2, h)),
            };
            let stated = options.placements.get(&sym.instance).map(at);
            let related = || held.get(&sym.instance).copied();
            let pinned = || options.held.get(&sym.instance).map(|held| at(&held.pose));
            stated.or_else(related).or_else(pinned)
        })
        .collect();
    // Passives the arrangement places turn to fit what they connect.
    let movable: Vec<bool> = fixed
        .iter()
        .zip(local.iter())
        .map(|(f, sym)| f.is_none() && !options.is_turned(&sym.instance))
        .collect();
    let mut nets_of: Vec<Vec<usize>> = vec![Vec::new(); local.len()];
    for (i, net) in nets.iter().enumerate() {
        for t in &net.terms {
            // The pins of a symbol on a net are adjacent.
            if nets_of[t.sym].last() != Some(&i) {
                nets_of[t.sym].push(i);
            }
        }
    }
    // A block has its ports on the right, a mirrored one on the left. One without a stated place is mirrored
    // when more of its signals come in than go out, so they come from the left; so is a plug that signals or
    // the supply leave the sheet by, which stands at the right then.
    let mirrored: Vec<bool> = local
        .iter()
        .enumerate()
        .map(|(s, sym)| {
            let free = movable[s]
                && !options.near.contains_key(&sym.instance)
                && !options.hosts.contains_key(&sym.instance);
            let recipe = rebuild.get(s).and_then(Option::as_ref);
            free && match sym.kind {
                SymbolKind::Block => recipe.is_some_and(incoming),
                SymbolKind::Part => {
                    sheet.evidence[s].plug && passes_on(s, local, (nets, &nets_of), &sheet.evidence)
                }
                _ => false,
            }
        })
        .collect();
    let facing: Vec<Sym> = local
        .iter()
        .zip(&mirrored)
        .map(|(sym, &mirror)| symbol::posed(sym, 0, mirror))
        .collect();
    for (s, o) in orient::orient(&facing, nets, &movable).into_iter().enumerate() {
        let o = o.or_else(|| {
            let sym = &local[s].instance;
            let held = options
                .held
                .get(sym)
                .filter(|_| !options.placements.contains_key(sym))?;
            held.axis
                .map(|(vertical, first)| symbol::Orient { vertical, first })
        });
        if let (
            Some(o),
            Some(Some(Recipe {
                passive: Some(kind),
                name,
                fields,
                pins,
            })),
        ) = (o, rebuild.get(s))
        {
            let art = local[s].art.take();
            local[s] = symbol::two_terminal(
                local[s].instance.clone(),
                name.clone(),
                fields.clone(),
                *kind,
                pins.clone(),
                Some(o),
                m,
            );
            local[s].art = art;
        }
    }
    let sheet: &Sheet<'a> = sheet;
    let Sheet {
        raws,
        nets,
        net_of_pin,
        net_index,
        local,
        ..
    } = sheet;
    let kind_of = |s: usize, k: usize| sheet.kind_of(s, k);
    let syms: Vec<Sym> = local
        .iter()
        .zip(fixed.iter().zip(&mirrored))
        .map(|(sym, (f, &mirror))| match f {
            Some(f) => symbol::posed(sym, f.quarter, f.mirror),
            None => symbol::posed(sym, 0, mirror),
        })
        .collect();

    // Nets the column router cannot take: with a pin on a stated symbol or with a stated wire.
    let pin_term = pin_terms(sheet);
    // Whom each part on rails alone stands by: first what its purpose and the relations of the board say.
    let on_rails = hosts::on_rails(&syms, nets, tab);
    let by_instance: BTreeMap<&Path, usize> = raws
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, raw)| !raw.port)
        .map(|(s, raw)| (raw.path, s))
        .collect();
    let hint: Vec<Option<usize>> = syms
        .iter()
        .enumerate()
        .map(|(s, sym)| {
            let symbol = |of: &Path| {
                let pin = pin_term.get(of).map(|t| t.sym);
                pin.or_else(|| by_instance.get(of).copied())
                    .filter(|&h| h != s && Some(h) != tab)
            };
            let purpose = options.hosts.get(&sym.instance).and_then(symbol);
            purpose.or_else(|| options.beside.get(&sym.instance).and_then(symbol))
        })
        .collect();
    let host = hosts::find(&syms, nets, &sheet.evidence, (&on_rails, &hint), tab);
    // Symbols stated `near` a pin (or an instance) of the sheet are placed by it once it is placed; so is
    // a part whose purpose serves a pin of a stated symbol (the automatic arrangement cannot host it).
    let near: Vec<Option<(Term, Option<u8>, bool)>> = syms
        .iter()
        .enumerate()
        .map(|(s, sym)| {
            if fixed[s].is_some() || Some(s) == tab {
                return None;
            }
            let stated_pin = |pin: &Path| {
                let t = pin_term.get(pin)?;
                fixed[t.sym].is_some().then(|| zap_model::schematic::Near {
                    anchor: pin.clone(),
                    quarter_turns: None,
                    mirror: false,
                })
            };
            let n = options
                .near
                .get(&sym.instance)
                .cloned()
                .or_else(|| stated_pin(options.hosts.get(&sym.instance)?))
                .or_else(|| {
                    let h = host[s].filter(|&h| fixed[h].is_some())?;
                    let t = hosts::shared_pin(nets, s, h)?;
                    stated_pin(raws[t.sym].pins[t.pin])
                })
                .or_else(|| {
                    // A tag goes by the first pin of a stated symbol on its net.
                    if sym.kind != SymbolKind::Port {
                        return None;
                    }
                    let net = net_of_pin.get(&sym.pins.first()?.path)?;
                    let i = *net_index.get(net.as_str())?;
                    nets[i]
                        .terms
                        .iter()
                        .find(|t| fixed[t.sym].is_some())
                        .and_then(|t| stated_pin(raws[t.sym].pins[t.pin]))
                })?;
            let anchor = pin_term.get(&n.anchor).copied().or_else(|| {
                syms.iter().position(|o| o.instance == n.anchor).map(|o| Term {
                    sym: o,
                    pin: usize::MAX,
                })
            })?;
            // The port tab is placed last: beside a port means beside another pin of its net.
            let anchor = if Some(anchor.sym) == tab {
                nets.iter()
                    .find(|net| net.terms.contains(&anchor))?
                    .terms
                    .iter()
                    .copied()
                    .find(|t| t.sym != s && Some(t.sym) != tab)?
            } else {
                anchor
            };
            (anchor.sym != s).then_some((anchor, n.quarter_turns, n.mirror))
        })
        .collect();
    let mut free: BTreeSet<usize> = nets
        .iter()
        .enumerate()
        .filter(|(_, net)| {
            net.rail.is_none()
                && net
                    .terms
                    .iter()
                    .any(|t| fixed[t.sym].is_some() || near[t.sym].is_some())
        })
        .map(|(i, _)| i)
        .collect();

    // Parts connected to nothing (mounting holes, fiducials, logos) are no part of the arrangement: they
    // go in a row in a corner once everything else is placed.
    let loose: Vec<bool> = syms
        .iter()
        .enumerate()
        .map(|(s, sym)| {
            fixed[s].is_none()
                && near[s].is_none()
                && sym.kind != SymbolKind::Port
                && sym.pins.iter().all(|pin| {
                    net_of_pin
                        .get(&pin.path)
                        .and_then(|n| net_index.get(n.as_str()))
                        .is_none_or(|&i| nets[i].rail.is_none() && nets[i].terms.iter().all(|t| t.sym == s))
                })
        })
        .collect();
    // The automatic arrangement of the other symbols, on their own.
    let auto: Vec<usize> = (0..syms.len())
        .filter(|&s| fixed[s].is_none() && near[s].is_none() && !loose[s] && Some(s) != tab)
        .collect();
    let auto_of: BTreeMap<usize, usize> = auto.iter().enumerate().map(|(a, &s)| (s, a)).collect();
    let auto_syms: Vec<Sym> = auto.iter().map(|&s| syms[s].clone()).collect();
    let remap = |terms: &[Term]| -> Vec<Term> {
        terms
            .iter()
            .filter_map(|t| auto_of.get(&t.sym).map(|&a| Term { sym: a, pin: t.pin }))
            .collect()
    };
    let place_nets: Vec<NetInfo> = nets
        .iter()
        .map(|net| NetInfo {
            terms: remap(&net.terms),
            ..net.clone()
        })
        .collect();
    // Stated wires: from pin to pin through the stated points.
    let pin_at = |t: Term, off: Xy| add(off, syms[t.sym].pins[t.pin].at);
    let wire_nets: Vec<(usize, &zap_model::schematic::FixedWire)> = options
        .wires
        .iter()
        .filter_map(|w| {
            let (a, b) = (pin_term.get(&w.from)?, pin_term.get(&w.to)?);
            let (na, nb) = (
                net_of_pin.get(raws[a.sym].pins[a.pin])?,
                net_of_pin.get(raws[b.sym].pins[b.pin])?,
            );
            (na == nb).then(|| net_index.get(na.as_str()).map(|&i| (i, w)))?
        })
        .collect();
    free.extend(
        wire_nets
            .iter()
            .map(|(i, _)| *i)
            .filter(|&i| nets[i].rail.is_none()),
    );
    // A net that joins one symbol to the port tab is wired once the tab is placed; it takes no room for a
    // label here.
    let to_tab = |i: usize| nets[i].rail.is_none() && nets[i].terms.iter().any(|t| Some(t.sym) == tab);
    let route_nets: Vec<NetInfo> = place_nets
        .iter()
        .enumerate()
        .map(|(i, net)| NetInfo {
            terms: if free.contains(&i) || (net.terms.len() < 2 && to_tab(i)) {
                Vec::new()
            } else {
                net.terms.clone()
            },
            ..net.clone()
        })
        .collect();
    // A symbol and those that stand by it are arranged as one.
    let auto_host: Vec<Option<usize>> = auto.iter().map(|&s| auto_of.get(&host[s]?).copied()).collect();
    let order: Vec<usize> = auto.iter().map(|&s| sheet.evidence[s].order).collect();
    let direct = |i: usize| {
        route_nets[i].terms.len() == 2 && !to_tab(i) && !sheet.net_style.contains_key(&nets[i].name)
    };
    let clusters = Clusters::new(&auto_syms, &place_nets, (&auto_host, &order), &direct, g);
    let evidence: Vec<&Evidence> = clusters.first.iter().map(|&a| &sheet.evidence[auto[a]]).collect();
    let arrangement = place::place(&clusters.syms, &clusters.nets(&place_nets), &evidence);
    let cluster_kind = |t: Term| kind_of(auto[clusters.first[t.sym]], t.pin);
    let mut ported = vec![false; clusters.syms.len()];
    for (&s, (c, _)) in auto.iter().zip(&clusters.of) {
        let net = |pin: &symbol::SymPin| sheet.net_at(&pin.path);
        ported[*c] |= syms[s].pins.iter().filter_map(net).any(to_tab);
    }
    let layout = pack::pack(
        &clusters.syms,
        &arrangement,
        &clusters.nets(&route_nets),
        &cluster_kind,
        (&ported, options.tab_side == Side::Left),
        m,
    );
    let layout = clusters.apart(layout, &auto_syms, &route_nets);
    let column = clusters.of.iter().map(|(c, _)| arrangement.column[*c]).collect();

    // The automatic part goes beside the stated symbols, with a free square per net between: on the side
    // where the nets between them are shortest, at the median offset of their pins across that side.
    let fixed_box = syms.iter().zip(&fixed).filter_map(|(sym, f)| {
        let f = (*f)?;
        Some((add(f.off, sym.min), add(f.off, sym.max)))
    });
    let fixed_box = fixed_box.reduce(|a, b| {
        (
            (a.0.0.min(b.0.0), a.0.1.min(b.0.1)),
            (a.1.0.max(b.1.0), a.1.1.max(b.1.1)),
        )
    });
    let shift: Xy = match fixed_box {
        Some(fixed_box) if !auto.is_empty() => {
            // Pins of the automatic part on each net between the parts, and the center of the net's
            // stated pins.
            let mut between: Vec<(Xy, Xy, Xy)> = Vec::new();
            for &i in &free {
                let (mut sum, mut n) = ((0i64, 0i64), 0i64);
                for t in nets[i].terms.iter().filter(|t| fixed[t.sym].is_some()).take(LOOK) {
                    let at = pin_at(*t, fixed[t.sym].map_or((0, 0), |f| f.off));
                    sum = add(sum, at);
                    n += 1;
                }
                if n == 0 {
                    continue;
                }
                let center = (sum.0.div_euclid(n), sum.1.div_euclid(n));
                for t in nets[i]
                    .terms
                    .iter()
                    .filter(|t| auto_of.contains_key(&t.sym))
                    .take(LOOK)
                {
                    let a = auto_of[&t.sym];
                    let pin = &syms[t.sym].pins[t.pin];
                    between.push((add(layout.offset[a], pin.at), pin.side.outward(), center));
                }
            }
            beside(fixed_box, (layout.min, layout.max), &between, free.len(), g)
        }
        _ => (0, 0),
    };
    let mut offset: Vec<Option<Xy>> = (0..syms.len())
        .map(|s| match fixed[s] {
            Some(f) => Some(f.off),
            None => auto_of.get(&s).map(|&a| add(layout.offset[a], shift)),
        })
        .collect();
    let mut syms = syms;
    place_near(
        &mut syms,
        &mut fixed,
        &mut offset,
        &near,
        (&layout, shift, &auto),
        sheet,
        m,
    );
    place_loose(&syms, &mut offset, &loose, g);
    if let Some(t) = tab {
        let left = options.tab_side == Side::Left;
        syms[t] = symbol::posed(&syms[t], 0, left);
        let kept = options.tab_at.map(|at| (at.x.0, at.y.0));
        let off = place_tab(t, &syms, &offset, (&layout, shift), &wire_nets, (sheet, kept), m);
        offset[t] = Some(off);
        fixed[t] = Some(Xf {
            quarter: 0,
            mirror: left,
            off,
        });
    }
    let offset: Vec<Xy> = offset.into_iter().map(|o| o.unwrap_or((0, 0))).collect();
    let frames: Vec<Xf> = (0..syms.len())
        .map(|s| {
            fixed[s].unwrap_or(Xf {
                quarter: 0,
                mirror: mirrored[s],
                off: offset[s],
            })
        })
        .collect();
    Arranged {
        tab,
        fixed,
        syms,
        offset,
        frames,
        pin_term,
        free,
        wire_nets,
        auto,
        auto_of,
        column,
        layout,
        shift,
    }
}

/// The symbol and pin each pin of the sheet is drawn at.
pub(super) fn pin_terms<'a>(sheet: &Sheet<'a>) -> BTreeMap<&'a Path, Term> {
    let mut out: BTreeMap<&Path, Term> = BTreeMap::new();
    for (s, raw) in sheet.raws.iter().enumerate() {
        out.extend(
            raw.pins
                .iter()
                .enumerate()
                .map(|(k, &p)| (p, Term { sym: s, pin: k })),
        );
    }
    // A pin gathered into a bus is where the bus is.
    let gathered: Vec<(&Path, Term)> = sheet
        .bundled
        .iter()
        .filter_map(|(pin, bus)| Some((*pin, *out.get(*bus)?)))
        .collect();
    out.extend(gathered);
    out
}

/// Whether more signals come into the block than leave it.
fn incoming(recipe: &Recipe) -> bool {
    let signals = recipe.pins.iter().filter(|p| p.rail.is_none());
    let count = |role: PinRole| signals.clone().filter(|p| p.role == Some(role)).count();
    count(PinRole::Input) > count(PinRole::Output)
}

/// Whether the signals of the plug `s`, all on its right, come from the right sides of parts rather than go to the left
/// ones, through a passive in between or not; without a signal, whether a part of the sheet provides its supply.
fn passes_on(
    s: usize,
    local: &[Sym],
    (nets, nets_of): (&[NetInfo], &[Vec<usize>]),
    evidence: &[Evidence],
) -> bool {
    if local[s].pins.iter().any(|pin| pin.side != Side::Right) {
        return false;
    }
    let is_box = |t: &&Term| matches!(local[t.sym].kind, SymbolKind::Part | SymbolKind::Glyph(_));
    let side = |t: &Term| match local[t.sym].pins[t.pin].side {
        _ if evidence[t.sym].plug => 0,
        Side::Right => 1,
        Side::Left => -1,
        Side::Top | Side::Bottom => 0,
    };
    let on = |s: usize| nets_of[s].iter().map(|&i| &nets[i]);
    let (mut votes, mut signals, mut provided) = (0, false, false);
    for net in on(s) {
        let others = || net.terms.iter().filter(|t| t.sym != s).take(LOOK);
        if net.rail.is_some() {
            provided |= others().any(|t| evidence[t.sym].gives.contains(&t.pin));
            continue;
        }
        signals |= others().next().is_some();
        votes += others().filter(is_box).map(side).sum::<i64>();
        for between in others().filter(|t| matches!(local[t.sym].kind, SymbolKind::Passive(_))) {
            let beyond = on(between.sym).filter(|n| n.rail.is_none() && n.name != net.name);
            let ends = beyond.flat_map(|n| n.terms.iter().take(LOOK));
            votes += ends.filter(is_box).filter(|t| t.sym != s).map(side).sum::<i64>();
        }
    }
    votes > 0 || (!signals && provided)
}
/// Most squares kept free between the circuit and the port tab for the wires that turn there.
const TAB_TRACKS: i64 = 24;

/// Where the port tab `t` goes: at the edge of the sheet its pins turn away from, beyond everything placed
/// (symbols, wires, labels), with room for a wire per port before it, at the height that lines its ports up
/// with what they connect to. It stays where it was `kept` while everything placed ends before it.
fn place_tab(
    t: usize,
    syms: &[Sym],
    offset: &[Option<Xy>],
    (layout, shift): (&Layout, Xy),
    wire_nets: &[(usize, &FixedWire)],
    (sheet, kept): (&Sheet<'_>, Option<Xy>),
    m: Metrics,
) -> Xy {
    let g = m.g;
    let tab = &syms[t];
    // The direction from the circuit to the tab.
    let out = if tab.pins.first().is_some_and(|p| p.side == Side::Right) {
        -1
    } else {
        1
    };
    // Labels of rails, of nets with one pin and of nets with a stated style stay labels.
    let reach = |s: usize, k: usize| -> i64 {
        let pin = &syms[s].pins[k];
        let Some(net) = sheet.net_at(&pin.path).map(|i| &sheet.nets[i]) else {
            return 0;
        };
        let stated = sheet.net_style.contains_key(&net.name) || sheet.pin_style.contains_key(&pin.path);
        if net.rail.is_some() || net.terms.len() < 2 || stated {
            label_reach(sheet.kind_of(s, k), &net.text, pin.across(), m)
        } else {
            0
        }
    };
    let mut far: Vec<i64> = Vec::new();
    let mut heights: Vec<i64> = Vec::new();
    for (s, sym) in syms.iter().enumerate() {
        let Some(off) = offset[s].filter(|_| s != t) else {
            continue;
        };
        far.extend([off.0 + sym.min.0, off.0 + sym.max.0]);
        heights.extend([off.1 + sym.min.1, off.1 + sym.max.1]);
        for (k, pin) in sym.pins.iter().enumerate() {
            if pin.side.outward().0 == out {
                far.push(off.0 + pin.at.0 + out * reach(s, k));
            }
        }
    }
    far.extend(
        layout
            .wires
            .iter()
            .flat_map(|(_, a, b)| [a.0 + shift.0, b.0 + shift.0]),
    );
    far.extend(wire_nets.iter().flat_map(|(_, w)| w.via.iter().map(|p| p.x.0)));
    let edge = far.into_iter().max_by_key(|x| x * out).unwrap_or(0);

    let (mut tracks, mut labels) = (0, 0);
    // Heights at which a port lines up with a pin, and with one that faces the tab: a straight wire.
    let (mut wants, mut straight): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
    for (k, pin) in tab.pins.iter().enumerate() {
        // A bus taken apart beside the tab reaches into the sheet, too.
        labels = labels.max(reach(t, k) + pin.at.0.abs());
        let Some(net) = sheet.net_at(&pin.path).map(|i| &sheet.nets[i]) else {
            continue;
        };
        if net.rail.is_some() {
            continue;
        }
        tracks += 1;
        let theirs = net.terms.iter().filter(|o| o.sym != t).take(LOOK);
        for o in theirs {
            let (Some(off), other) = (offset[o.sym], &syms[o.sym].pins[o.pin]) else {
                continue;
            };
            let height = off.1 + other.at.1 - pin.at.1;
            wants.push(height);
            if other.side.outward().0 == out {
                straight.push(height);
            }
        }
    }
    if !straight.is_empty() {
        wants = straight;
    }
    if let Some(kept) = kept.filter(|at| (at.0 - edge) * out >= labels + g) {
        return kept;
    }
    let gap = labels + g * (tracks.min(TAB_TRACKS) + 1);
    let x = if out > 0 {
        round_up(edge, g) + gap
    } else {
        round_down(edge, g) - gap
    };
    wants.sort_unstable();
    let y = wants.get(wants.len() / 2).copied().unwrap_or_else(|| {
        let (lo, hi) = (
            heights.iter().min().unwrap_or(&0),
            heights.iter().max().unwrap_or(&0),
        );
        (lo + hi) / 2 - (tab.min.1 + tab.max.1) / 2
    });
    (x, round_down(y, if wants.is_empty() { g } else { m.raster() }))
}
/// How far, in squares, a symbol placed `near` an anchor is searched for a free place, out and sideways.
const SEARCH: i64 = 40;

/// Places the `loose` symbols (connected to nothing) in a row under the bottom right corner of the
/// others, in order, two squares apart, ending at the others' right edge and far enough below them for
/// the labels and fields there.
fn place_loose(syms: &[Sym], offset: &mut [Option<Xy>], loose: &[bool], g: i64) {
    let placed = syms
        .iter()
        .zip(offset.iter())
        .filter_map(|(sym, o)| o.map(|o| (add(o, sym.min), add(o, sym.max))))
        .reduce(|a, b| {
            (
                (a.0.0.min(b.0.0), a.0.1.min(b.0.1)),
                (a.1.0.max(b.1.0), a.1.1.max(b.1.1)),
            )
        });
    let ((_, bottom), (right, _)) = placed.unwrap_or(((0, 0), (0, 0)));
    let top = bottom - 8 * g;
    let row: Vec<usize> = (0..syms.len()).filter(|&s| loose[s]).collect();
    let width: i64 = row
        .iter()
        .map(|&s| round_up(syms[s].max.0 - syms[s].min.0, g) + 2 * g)
        .sum();
    let mut cursor = round_down(right - width + 2 * g, g);
    for s in row {
        let sym = &syms[s];
        let x = round_down(cursor - sym.min.0, g);
        offset[s] = Some((x, round_down(top - sym.max.1, g)));
        cursor += round_up(sym.max.0 - sym.min.0, g) + 2 * g;
    }
}
/// Places the symbols stated `near` an anchor (a pin, or a whole symbol: `pin` is `usize::MAX`) once
/// their anchor is placed: the pin on the anchor's net three squares out from the anchor pin, the
/// symbol's box clear of every placed box, the column router's wires and the labels it keeps room for,
/// searched outward and sideways square by square. Each becomes fixed where it lands; one whose anchor is
/// never placed (a cycle) goes right of everything.
#[allow(clippy::too_many_arguments)]
fn place_near(
    syms: &mut [Sym],
    fixed: &mut [Option<Xf>],
    offset: &mut [Option<Xy>],
    near: &[Option<(Term, Option<u8>, bool)>],
    (layout, shift, auto): (&Layout, Xy, &[usize]),
    sheet: &Sheet<'_>,
    m: Metrics,
) {
    let g = m.g;
    let Sheet {
        net_of_pin,
        rail_of_pin,
        ..
    } = sheet;
    if near.iter().all(Option::is_none) {
        return;
    }
    type Rect = (Xy, Xy);
    let rect = |a: Xy, b: Xy| -> Rect { ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))) };
    let mut taken: Vec<Rect> = Vec::new();
    for (s, sym) in syms.iter().enumerate() {
        if let Some(off) = offset[s] {
            taken.push(rect(add(off, sym.min), add(off, sym.max)));
        }
    }
    for &(_, a, b) in &layout.wires {
        let (a, b) = (add(a, shift), add(b, shift));
        let r = rect(a, b);
        taken.push(((r.0.0 - g / 2, r.0.1 - g / 2), (r.1.0 + g / 2, r.1.1 + g / 2)));
    }
    for &(_, t) in layout.labels.iter().chain(&layout.rails) {
        let Some(&s) = auto.get(t.sym) else { continue };
        let (Some(off), Some(pin)) = (offset[s], syms[s].pins.get(t.pin)) else {
            continue;
        };
        let at = add(off, pin.at);
        let d = pin.side.outward();
        let across = (d.1.abs() * g, d.0.abs() * g);
        let end = add(at, scale(d, 4 * g));
        taken.push(rect(add(at, (-across.0, -across.1)), add(end, across)));
    }
    // Room for the rail symbol at every rail pin of a stated symbol, the anchor's included (a rail is
    // drawn as symbols, never wired); other pins may be wired, and keeping room at all of them would push
    // a helper away from the pin it serves.
    let mut pin_room: Vec<Rect> = Vec::new();
    for (s, sym) in syms.iter().enumerate() {
        let (Some(off), true) = (offset[s], fixed[s].is_some()) else {
            continue;
        };
        for pin in &sym.pins {
            let Some(net) = sheet.net_at(&pin.path).map(|i| &sheet.nets[i]) else {
                continue;
            };
            let Some(rail) = rail_of_pin.get(&pin.path) else {
                continue;
            };
            let at = add(off, pin.at);
            let d = pin.side.outward();
            let across = (d.1.abs() * g, d.0.abs() * g);
            let reach = label_reach(rail_label(*rail), &net.text, pin.across(), m).max(2 * g) + g;
            let end = add(at, scale(d, reach));
            pin_room.push(rect(add(at, (-across.0, -across.1)), add(end, across)));
        }
    }
    let overlaps =
        |r: Rect, t: &Rect| !(r.1.0 <= t.0.0 || t.1.0 <= r.0.0 || r.1.1 <= t.0.1 || t.1.1 <= r.0.1);
    let clear =
        |r: Rect, taken: &[Rect], pin_room: &[Rect]| !taken.iter().chain(pin_room).any(|t| overlaps(r, t));
    let pending: Vec<usize> = (0..syms.len()).filter(|&s| near[s].is_some()).collect();
    for _ in 0..=pending.len() {
        let mut progress = false;
        for &s in &pending {
            let Some((anchor, quarter, mirror)) = near[s] else {
                continue;
            };
            if offset[s].is_some() {
                continue;
            }
            let Some(aoff) = offset[anchor.sym] else { continue };
            if quarter.is_some() || mirror {
                syms[s] = symbol::posed(&syms[s], quarter.unwrap_or(0), mirror);
            }
            let asym = &syms[anchor.sym];
            let (p, d, net) = match asym.pins.get(anchor.pin) {
                Some(pin) => (
                    add(aoff, pin.at),
                    pin.side.outward(),
                    net_of_pin.get(&pin.path).cloned(),
                ),
                None => (
                    add(aoff, (asym.max.0, (asym.min.1 + asym.max.1) / 2)),
                    (1, 0),
                    None,
                ),
            };
            let sym = &syms[s];
            let own = net.as_ref().and_then(|n| {
                sym.pins
                    .iter()
                    .find(|q| net_of_pin.get(&q.path) == Some(n))
                    .map(|q| q.at)
            });
            let base = match own {
                Some(at) => add(add(p, scale(d, 3 * g)), (-at.0, -at.1)),
                None => {
                    let c = ((sym.min.0 + sym.max.0) / 2, (sym.min.1 + sym.max.1) / 2);
                    let half = ((sym.max.0 - sym.min.0) / 2, (sym.max.1 - sym.min.1) / 2);
                    let reach = 2 * g + d.0.abs() * half.0 + d.1.abs() * half.1;
                    add(add(p, scale(d, reach)), (-c.0, -c.1))
                }
            };
            // The whole symbol lies beyond the anchor, at least a square out from it.
            let dot = |v: Xy| v.0 * d.0 + v.1 * d.1;
            let near_edge = [sym.min, sym.max, (sym.min.0, sym.max.1), (sym.max.0, sym.min.1)]
                .into_iter()
                .map(|c| dot(add(base, c)))
                .min()
                .unwrap_or(0);
            let short = dot(p) + g - near_edge;
            let base = if short > 0 {
                add(base, scale(d, round_up(short, g)))
            } else {
                base
            };
            let perp = (d.1, d.0);
            // On the grid as shifted by the anchor, so a wire to an anchor between two rows runs straight.
            let phase = (p.0.rem_euclid(g), p.1.rem_euclid(g));
            let onto = |v: i64, phase: i64| round_down(v - phase + g / 2, g) + phase;
            let snap = |v: Xy| (onto(v.0, phase.0), onto(v.1, phase.1));
            let mut lateral: Vec<i64> = vec![0];
            for k in 1..=SEARCH {
                lateral.push(k);
                lateral.push(-k);
            }
            let found = (0..SEARCH).find_map(|step| {
                lateral.iter().find_map(|&k| {
                    let off = snap(add(add(base, scale(d, step * g)), scale(perp, k * g)));
                    let r = rect(add(off, sym.min), add(off, sym.max));
                    clear(r, &taken, &pin_room).then_some(off)
                })
            });
            // Nowhere near: right of everything.
            let off = found.unwrap_or_else(|| {
                let right = taken.iter().map(|r| r.1.0).max().unwrap_or(0);
                snap((right + 2 * g - sym.min.0, base.1))
            });
            taken.push(rect(add(off, sym.min), add(off, sym.max)));
            offset[s] = Some(off);
            fixed[s] = Some(Xf {
                quarter: quarter.unwrap_or(0),
                mirror,
                off,
            });
            progress = true;
        }
        if !progress {
            break;
        }
    }
    // Anchors never placed: right of everything.
    let right = taken.iter().map(|r| r.1.0).max().unwrap_or(0);
    let mut y = 0;
    for &s in &pending {
        if offset[s].is_none() {
            let off = (round_up(right + 2 * g - syms[s].min.0, g), y);
            y -= syms[s].max.1 - syms[s].min.1 + g;
            offset[s] = Some(off);
            fixed[s] = Some(Xf {
                quarter: 0,
                off,
                mirror: false,
            });
        }
    }
}
/// Draws passives compact where their full width would touch another symbol or a wire.
pub(super) fn compact_passives(
    local: &mut [Sym],
    frames: &[Xf],
    segs: &BTreeMap<usize, Vec<(Xy, Xy)>>,
    m: Metrics,
) {
    let sheet_rect = |s: usize, r: (Xy, Xy)| {
        let (a, b) = (frames[s].apply(r.0), frames[s].apply(r.1));
        ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
    };
    let overlaps =
        |a: (Xy, Xy), b: (Xy, Xy)| a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1;
    let bodies: Vec<(usize, (Xy, Xy))> = local
        .iter()
        .enumerate()
        .flat_map(|(s, sym)| symbol::keep_outs(sym, m).into_iter().map(move |r| (s, r)))
        .map(|(s, r)| (s, sheet_rect(s, r)))
        .collect();
    let mut crowded = BTreeSet::new();
    for (s, sym) in local.iter().enumerate() {
        let symbol::Shape::Two { vertical, kind, .. } = sym.shape else {
            continue;
        };
        let body = sheet_rect(s, symbol::passive_body(kind, vertical, m));
        let touches_symbol = bodies.iter().any(|(o, b)| *o != s && overlaps(*b, body));
        let touches_wire = segs.values().flatten().any(|(a, b)| {
            let w = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
            overlaps((w.0, (w.1.0 + 1, w.1.1 + 1)), body)
        });
        if touches_symbol || touches_wire {
            crowded.insert(s);
        }
    }
    for s in crowded {
        if let symbol::Shape::Two { compact, .. } = &mut local[s].shape {
            *compact = true;
        }
    }
}

/// Orders the pins of each block (a subcomponent: its pins have no order of their own) along its side by
/// how their wired lines leave it, so they leave without crossing one another; supplies stay first and
/// grounds last. The port tab keeps its order, by name. A block with a stated
/// pin place, or turned by a stated position, keeps its order. Returns whether any block changed.
pub(super) fn order_block_pins(
    sheet: &mut Sheet<'_>,
    arranged: &Arranged<'_>,
    wired: &Wired,
    m: Metrics,
) -> bool {
    let Arranged {
        fixed, syms, offset, ..
    } = arranged;
    let mut changed = false;
    for s in 0..sheet.local.len() {
        if sheet.local[s].kind != SymbolKind::Block || fixed[s].is_some_and(|f| f.quarter % 4 != 0) {
            continue;
        }
        let Some(Some(recipe)) = sheet.rebuild.get(s) else {
            continue;
        };
        if recipe.pins.iter().any(|p| p.slot.is_some()) || recipe.pins.len() != syms[s].pins.len() {
            continue;
        }
        // Along its side: down the left and right, across the top and bottom.
        let along = |side: Side, p: Xy| match side {
            Side::Left | Side::Right => -p.1,
            Side::Top | Side::Bottom => p.0,
        };
        // How each pin's line leaves: out from the pin, then turning towards the start of the side, on
        // straight, or towards its end. Lines turning towards the start take the first places, the one
        // turning nearest the block first; straight ones follow where they lie; lines turning towards
        // the end come last, the one turning nearest last. So no two cross beside the block.
        let leave = |pin: &symbol::SymPin| -> (i64, i64) {
            let at = add(offset[s], pin.at);
            let own = along(pin.side, at);
            match sheet.rail_of_pin.get(&pin.path) {
                Some(RailKind::Supply) => return (-1, own),
                Some(RailKind::Ground) => return (3, own),
                None => {}
            }
            let Some(list) = sheet.net_at(&pin.path).and_then(|i| wired.segs.get(&i)) else {
                return (1, own);
            };
            let Some(&(a, b)) = list.iter().find(|(a, b)| *a == at || *b == at) else {
                return (1, own);
            };
            let far = if a == at { b } else { a };
            let next = list.iter().filter(|&&seg| seg != (a, b)).find_map(|&(p, q)| {
                if p == far {
                    Some(q)
                } else if q == far {
                    Some(p)
                } else {
                    None
                }
            });
            let Some(next) = next else {
                return (1, own);
            };
            let dist = length(at, far);
            match (along(pin.side, next) - along(pin.side, far)).signum() {
                -1 => (0, dist),
                1 => (2, -dist),
                _ => (1, own),
            }
        };
        let pins = &syms[s].pins;
        let mut wanted: Vec<(Side, (i64, i64), i64, usize)> = pins
            .iter()
            .enumerate()
            .map(|(k, pin)| {
                let own = along(pin.side, add(offset[s], pin.at));
                (pin.side, leave(pin), own, k)
            })
            .collect();
        wanted.sort_unstable();
        let mut now: Vec<(Side, i64, usize)> = wanted.iter().map(|w| (w.0, w.2, w.3)).collect();
        now.sort_unstable();
        if wanted.iter().map(|w| w.3).eq(now.iter().map(|n| n.2)) {
            continue;
        }
        let mut new_pins = recipe.pins.clone();
        let mut place: BTreeMap<Side, u32> = BTreeMap::new();
        for &(side, _, _, k) in &wanted {
            let next = place.entry(side).or_insert(0);
            *next += 1;
            new_pins[k].slot = Some((side, Some(*next)));
        }
        let sym = &sheet.local[s];
        sheet.local[s] = symbol::make(
            sym.instance.clone(),
            recipe.name.clone(),
            recipe.fields.clone(),
            symbol::Drawn::Box { part: false },
            new_pins,
            m,
        );
        changed = true;
    }
    changed
}
