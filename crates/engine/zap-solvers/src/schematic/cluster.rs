//! Symbols that keep together are arranged as one: a host with the parts on rails that stand by it ([`super::hosts`]) in
//! rows below it, and two upright parts whose ends meet (a resistor and its LED between supply and ground), one right
//! above the other with a straight wire. The arrangement sees the first symbol with the room of all.

use zap_geom::schematic::symbol::{Shape, Sym};
use zap_geom::schematic::{Layout, NetInfo, Term, Xy, add, round_down, round_up};
use zap_model::schematic::{RailKind, Side};

/// The wire between two parts one above the other, in squares.
const LINK: i64 = 2;
/// The shape of the rows of helpers below a host, width to height: flat, as they add to its height.
const ROWS: (i64, i64) = (2, 1);

pub(super) struct Clusters {
    /// The first symbol of each cluster, with the room of all of it. Its pins are those of the symbol.
    pub syms: Vec<Sym>,
    /// The cluster of each symbol and where the symbol lies in it.
    pub of: Vec<(usize, Xy)>,
    /// The first symbol of each cluster.
    pub first: Vec<usize>,
    /// The wires inside clusters: a net and its two pins.
    links: Vec<(usize, Term, Term)>,
}

/// The symbol each one stands by in the end, by the hosts `host`; itself where it stands alone. Hosts that lead in a circle
/// (capacitors on a rail without a box) are a group behind its first.
fn roots(host: &[Option<usize>]) -> Vec<usize> {
    let mut root: Vec<Option<usize>> = vec![None; host.len()];
    let mut on_way = vec![false; host.len()];
    for s in 0..host.len() {
        let mut way = Vec::new();
        let mut at = s;
        let end = loop {
            if let Some(r) = root[at] {
                break r;
            }
            if on_way[at] {
                let circle = way.iter().copied().skip_while(|w| *w != at);
                break circle.min().unwrap_or(at);
            }
            on_way[at] = true;
            way.push(at);
            match host[at] {
                Some(h) => at = h,
                None => break at,
            }
        };
        for w in way {
            root[w] = Some(end);
        }
    }
    root.into_iter()
        .enumerate()
        .map(|(s, r)| r.unwrap_or(s))
        .collect()
}
fn upright(sym: &Sym) -> bool {
    matches!(sym.shape, Shape::Two { vertical: true, .. })
}

impl Clusters {
    /// `host`: whom each symbol stands by; `order`: the order of the statements; `links`: whether a net of two pins may
    /// be a wire inside a cluster.
    pub fn new(
        syms: &[Sym],
        nets: &[NetInfo],
        (host, order): (&[Option<usize>], &[usize]),
        links: &dyn Fn(usize) -> bool,
        g: i64,
    ) -> Clusters {
        let n = syms.len();
        let mut root = roots(host);
        let mut signals = vec![false; n];
        let mut linked = vec![false; n];
        let mut wires: Vec<(usize, Term, Term)> = Vec::new();
        let mut below: Vec<Option<(usize, Xy)>> = vec![None; n];
        for (i, net) in nets.iter().enumerate().filter(|(_, net)| net.rail.is_none()) {
            for t in &net.terms {
                signals[t.sym] = true;
            }
            let [a, b] = net.terms[..] else { continue };
            let pin = |t: Term| &syms[t.sym].pins[t.pin];
            let (up, low) = match (pin(a).side, pin(b).side) {
                (Side::Bottom, Side::Top) => (a, b),
                (Side::Top, Side::Bottom) => (b, a),
                _ => continue,
            };
            let apart = up.sym != low.sym && root[up.sym] == up.sym && root[low.sym] == low.sym;
            let free = !linked[up.sym] && !linked[low.sym];
            if apart && free && upright(&syms[up.sym]) && upright(&syms[low.sym]) && links(i) {
                (linked[up.sym], linked[low.sym]) = (true, true);
                let (from, to) = (pin(up).at, pin(low).at);
                below[up.sym] = Some((low.sym, (from.0 - to.0, from.1 - to.1 - LINK * g)));
                wires.push((i, up, low));
            }
        }
        for (r, low) in below.iter().enumerate() {
            if let Some((low, _)) = *low {
                root[low] = r;
            }
        }
        for s in 0..n {
            // What stood by the lower of two stands by the pair.
            root[s] = root[root[s]];
        }
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); n];
        for s in 0..n {
            if root[s] != s && below[root[s]].is_none_or(|(low, _)| low != s) {
                members[root[s]].push(s);
            }
        }
        // Where the rail of a follower enters its host, so that what is at the input stands left of what is at the output.
        let mut enters = vec![i64::MAX; n];
        for net in nets.iter().filter(|net| net.rail == Some(RailKind::Supply)) {
            let mut at: Vec<(usize, i64)> = net
                .terms
                .iter()
                .filter(|t| root[t.sym] == t.sym)
                .map(|t| (t.sym, syms[t.sym].pins[t.pin].at.0))
                .collect();
            at.sort_unstable();
            for t in net.terms.iter().filter(|t| root[t.sym] != t.sym) {
                let k = at.partition_point(|p| p.0 < root[t.sym]);
                if let Some((_, x)) = at.get(k).filter(|p| p.0 == root[t.sym]) {
                    enters[t.sym] = enters[t.sym].min(*x);
                }
            }
        }
        let mut out = Clusters {
            syms: Vec::new(),
            of: vec![(0, (0, 0)); n],
            first: Vec::new(),
            links: wires,
        };
        for s in (0..n).filter(|&s| root[s] == s) {
            let c = out.syms.len();
            let mut sym = syms[s].clone();
            out.of[s] = (c, (0, 0));
            if let Some((low, at)) = below[s] {
                out.of[low] = (c, at);
                let (a, b) = (add(syms[low].min, at), add(syms[low].max, at));
                sym.min = (sym.min.0.min(a.0), sym.min.1.min(a.1));
                sym.max = (sym.max.0.max(b.0), sym.max.1.max(b.1));
            }
            let mut list = std::mem::take(&mut members[s]);
            list.sort_by_key(|&f| (enters[f], order.get(f), f));
            // Nothing leaves the side of a part that is on rails alone.
            let beside = upright(&sym) && !signals[s];
            for (f, at) in list.iter().zip(rows(&mut sym, syms, &list, beside, g)) {
                out.of[*f] = (c, at);
            }
            out.syms.push(sym);
            out.first.push(s);
        }
        out
    }

    /// `nets` between the clusters. The rails of the other symbols of a cluster are no matter of the arrangement.
    pub fn nets(&self, nets: &[NetInfo]) -> Vec<NetInfo> {
        let between = |t: &Term| {
            let (c, _) = self.of[t.sym];
            (self.first[c] == t.sym).then_some(Term { sym: c, pin: t.pin })
        };
        let mut out: Vec<NetInfo> = nets
            .iter()
            .map(|net| NetInfo {
                terms: net.terms.iter().filter_map(between).collect(),
                ..net.clone()
            })
            .collect();
        for (i, ..) in &self.links {
            out[*i].terms.clear();
        }
        out
    }

    /// The layout of the single symbols from that of the clusters; `nets` are those of the symbols.
    pub fn apart(&self, layout: Layout, syms: &[Sym], nets: &[NetInfo]) -> Layout {
        let single = |t: Term| Term {
            sym: self.first[t.sym],
            pin: t.pin,
        };
        let offset: Vec<Xy> = self.of.iter().map(|&(c, at)| add(layout.offset[c], at)).collect();
        let mut out = Layout {
            labels: layout.labels.iter().map(|&(i, t)| (i, single(t))).collect(),
            rails: layout.rails.iter().map(|&(i, t)| (i, single(t))).collect(),
            ..layout
        };
        for (i, net) in nets.iter().enumerate().filter(|(_, net)| net.rail.is_some()) {
            let inner = net.terms.iter().filter(|t| self.first[self.of[t.sym].0] != t.sym);
            out.rails.extend(inner.map(|t| (i, *t)));
        }
        let at = |t: Term| add(offset[t.sym], syms[t.sym].pins[t.pin].at);
        out.wires
            .extend(self.links.iter().map(|&(i, up, low)| (i, at(up), at(low))));
        out.offset = offset;
        out
    }
}

/// Places the symbols `list` in rows below `host`, or beside it, and gives the host the room of all. The rows are as wide
/// as the host, or as makes them [`ROWS`], and at least two side by side.
fn rows(host: &mut Sym, syms: &[Sym], list: &[usize], beside: bool, g: i64) -> Vec<Xy> {
    let size = |s: usize| {
        let sym = &syms[s];
        (
            round_up(sym.max.0 - sym.min.0, g),
            round_up(sym.max.1 - sym.min.1, g),
        )
    };
    let area: i64 = list
        .iter()
        .map(|&s| size(s))
        .map(|(w, h)| ((w + g) / g) * ((h + g) / g))
        .sum();
    let wide = g * (area * ROWS.0 / ROWS.1).max(0).isqrt();
    let (lo, hi) = (host.min, host.max);
    // The capacitors at the input and the output of a regulator stand side by side.
    let two = list.iter().take(2).map(|&s| size(s).0 + g).sum::<i64>();
    let widest = wide.max(hi.0 - lo.0).max(two);
    let mut out = Vec::with_capacity(list.len());
    let mut rest = list;
    let mut top = hi.1;
    if !beside {
        top = lo.1 - g;
    }
    let mut start = if beside { hi.0 + g } else { lo.0 };
    while !rest.is_empty() {
        let (mut width, mut count) = (0, 0);
        for &s in rest {
            let next = width + size(s).0 + if count > 0 { g } else { 0 };
            if count > 0 && start - lo.0 + next > widest {
                break;
            }
            (width, count) = (next, count + 1);
        }
        let (row, after) = rest.split_at(count);
        if !beside {
            start = lo.0 + (hi.0 - lo.0 - width) / 2;
        }
        let mut x = round_down(start, g);
        let mut bottom = top;
        for &s in row {
            let sym = &syms[s];
            let at = (round_up(x - sym.min.0, g), round_down(top - sym.max.1, g));
            x = at.0 + sym.max.0 + g;
            bottom = bottom.min(at.1 + sym.min.1);
            let (a, b) = (add(sym.min, at), add(sym.max, at));
            host.min = (host.min.0.min(a.0), host.min.1.min(a.1));
            host.max = (host.max.0.max(b.0), host.max.1.max(b.1));
            out.push(at);
        }
        if beside {
            // The next rows run below the host as well.
            bottom = bottom.min(lo.1);
            start = lo.0;
        }
        top = bottom - g;
        rest = after;
    }
    out
}
