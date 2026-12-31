//! Which symbol a part on rails alone stands by: a capacitor of a regulator by the regulator, a decoupling capacitor by its
//! chip, a clamp by the plug. No wire says it, as rails are drawn as symbols; the design does, and the first that speaks
//! wins:
//!
//! 1. the part's purpose, or a `near` or `loop` of the board;
//! 2. its name, where it has that of a box in it (`c_mcu` by `mcu`);
//! 3. a part that provides a rail needs a capacitor where it takes and where it gives: the one stated nearest to it;
//! 4. the box on the rail that was stated last before it;
//! 5. the box with the most pins on the rail, plugs last; then whatever else is there.
//!
//! The order of the statements says nothing where it is that of the paths: an import writes the parts sorted.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::schematic::rules;
use crate::schematic::rules::LOOK;
use zap_geom::schematic::symbol::Sym;
use zap_geom::schematic::{Evidence, NetInfo, Term};
use zap_model::schematic::{PassiveKind, RailKind, SymbolKind};

/// The words of a name, lowercase, split at everything that is not a letter or a digit.
fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn is_box(sym: &Sym) -> bool {
    matches!(
        sym.kind,
        SymbolKind::Part | SymbolKind::Block | SymbolKind::Glyph(_)
    )
}

fn is_capacitor(sym: &Sym) -> bool {
    matches!(
        sym.kind,
        SymbolKind::Passive(PassiveKind::Capacitor | PassiveKind::PolarizedCapacitor)
    )
}

/// The symbols that no signal joins to another one and that may stand by a host. A signal to the port tab `tab` does not
/// count, as the tab is no part of the arrangement.
pub(super) fn on_rails(syms: &[Sym], nets: &[NetInfo], tab: Option<usize>) -> Vec<bool> {
    let mut out: Vec<bool> = syms.iter().map(|sym| rules::turning(sym.kind).hosted).collect();
    if let Some(tab) = tab {
        out[tab] = false;
    }
    for net in nets.iter().filter(|net| net.rail.is_none()) {
        let mut others = net.terms.iter().filter(|t| Some(t.sym) != tab);
        let first = others.next().map(|t| t.sym);
        let joins = others.any(|t| Some(t.sym) != first);
        // A net with one pin has a label there if it has a name.
        if joins || (net.named && net.terms.len() == 1) {
            for t in &net.terms {
                out[t.sym] = false;
            }
        }
    }
    out
}

/// The host of each symbol that `loose` ([`on_rails`]) has. `hint` is what its purpose and the relations of the board say.
pub(super) fn find(
    syms: &[Sym],
    nets: &[NetInfo],
    evidence: &[Evidence],
    (loose, hint): (&[bool], &[Option<usize>]),
    tab: Option<usize>,
) -> Vec<Option<usize>> {
    let n = syms.len();
    let order = |s: usize| evidence.get(s).map_or(0, |e| e.order);
    let plug = |s: usize| evidence.get(s).is_some_and(|e| e.plug);
    let speaks = (1..n).any(|s| order(s) < order(s - 1));

    // The supplies before the grounds, the rarest first.
    let mut rails_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut boxes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, net) in nets.iter().enumerate().filter(|(_, net)| net.rail.is_some()) {
        let on = boxes.entry(i).or_default();
        for t in net.terms.iter().filter(|t| Some(t.sym) != tab) {
            // Terms come in symbol order, so the pins of a symbol are adjacent.
            if rails_of[t.sym].last() != Some(&i) {
                rails_of[t.sym].push(i);
                if is_box(&syms[t.sym]) {
                    on.push(t.sym);
                }
            }
        }
    }
    // What a switching regulator gives through its inductor is a rail of the regulator.
    let mut gives: Vec<bool> = (0..n)
        .map(|s| evidence.get(s).is_some_and(|e| !e.gives.is_empty()))
        .collect();
    for net in nets.iter().filter(|net| net.rail.is_none()) {
        let terms = || net.terms.iter().take(LOOK).map(|t| t.sym);
        let Some(source) = terms().find(|&s| is_box(&syms[s]) && !plug(s)) else {
            continue;
        };
        for s in terms().filter(|&s| !is_box(&syms[s])) {
            for &pin in evidence.get(s).map_or(&[][..], |e| &e.gives) {
                let on = |i: &usize| nets[*i].terms.contains(&Term { sym: s, pin });
                let Some(i) = rails_of[s].iter().copied().find(on) else {
                    continue;
                };
                if !rails_of[source].contains(&i) {
                    rails_of[source].push(i);
                    boxes.entry(i).or_default().push(source);
                }
                gives[source] = true;
            }
        }
    }
    for on in boxes.values_mut() {
        on.sort_by_key(|&s| (order(s), s));
    }
    let is_ground = |i: usize| nets[i].rail == Some(RailKind::Ground);
    for rails in &mut rails_of {
        rails.sort_by_key(|&i| (is_ground(i), nets[i].terms.len(), i));
    }
    // A part between a supply and ground belongs to who is on the supply.
    let rails = |s: usize| {
        let all = &rails_of[s];
        let supplies = all.iter().take_while(|&&i| !is_ground(i)).count();
        if supplies > 0 { &all[..supplies] } else { &all[..] }
    };
    let boxes_on = |i: usize| boxes.get(&i).map_or(&[][..], Vec::as_slice);

    let mut out: Vec<Option<usize>> = vec![None; n];
    for s in (0..n).filter(|&s| loose[s]) {
        let own = words(&syms[s].label);
        out[s] = hint[s].filter(|&h| h != s).or_else(|| {
            rails(s).iter().find_map(|&i| {
                boxes_on(i).iter().copied().take(LOOK).find(|&b| {
                    let theirs = words(&syms[b].label);
                    !theirs.is_empty() && theirs.iter().all(|w| own.contains(w))
                })
            })
        });
    }
    // What is free on each rail, once for all the parts that provide one.
    let mut free: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut has: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for s in (0..n).filter(|&s| loose[s] && is_capacitor(&syms[s])) {
        for &i in rails(s) {
            match out[s] {
                Some(h) => *has.entry((h, i)).or_default() += 1,
                None => free.entry(i).or_default().push(s),
            }
        }
    }
    let mut providers: Vec<usize> = (0..n)
        .filter(|&s| is_box(&syms[s]) && !plug(s) && gives[s])
        .collect();
    providers.sort_by_key(|&s| (order(s), s));
    for u in providers {
        for &i in rails_of[u].iter().filter(|&&i| !is_ground(i)) {
            if has.contains_key(&(u, i)) {
                continue;
            }
            let Some(list) = free.get_mut(&i) else { continue };
            let nearest = list
                .iter()
                .enumerate()
                .filter(|(_, c)| out[**c].is_none())
                .min_by_key(|&(_, &c)| match speaks {
                    // Stated after it rather than before it, all else being equal.
                    true => (order(c).abs_diff(order(u)), order(c) < order(u), c),
                    // `C2` before `C10`: who numbers a sheet by hand starts at the supply.
                    false => (syms[c].label.len(), false, c),
                });
            if let Some((k, &c)) = nearest {
                out[c] = Some(u);
                list.remove(k);
            }
        }
    }
    // The first symbol on each rail that has a place of its own, and the first two that have none.
    let other = |s: usize, own: bool| {
        rails(s).iter().find_map(|&i| {
            let on = nets[i].terms.iter().take(LOOK).map(|t| t.sym);
            let mut on = on.filter(|&o| o != s && Some(o) != tab);
            on.find(|&o| loose[o] != own)
        })
    };
    for s in (0..n).filter(|&s| loose[s]) {
        if out[s].is_some() {
            continue;
        }
        let before = rails(s).iter().filter(|_| speaks).find_map(|&i| {
            let on = boxes_on(i);
            let k = on.partition_point(|&b| order(b) < order(s));
            on[..k].last().copied()
        });
        let biggest = || {
            rails(s).iter().find_map(|&i| {
                let on = boxes_on(i).iter().copied();
                on.max_by_key(|&b| (!plug(b), syms[b].pins.len(), Reverse(b)))
            })
        };
        out[s] = before
            .or_else(biggest)
            .or_else(|| other(s, true))
            .or_else(|| other(s, false));
    }
    out
}

/// The pin of `host` on a rail that `s` is on as well, a supply rather than a ground.
pub(super) fn shared_pin(nets: &[NetInfo], s: usize, host: usize) -> Option<Term> {
    let on = |i: usize, s: usize| nets[i].terms.iter().find(|t| t.sym == s).copied();
    let rails = |kind: RailKind| {
        (0..nets.len())
            .filter(move |&i| nets[i].rail == Some(kind))
            .find_map(|i| on(i, s).and_then(|_| on(i, host)))
    };
    rails(RailKind::Supply).or_else(|| rails(RailKind::Ground))
}
