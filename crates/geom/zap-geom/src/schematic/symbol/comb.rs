//! Where a bus meets the members it carries, beside a symbol: a short spine across the ends of the members, each
//! joining it by a 45° entry.
//!
//! A part shows its member pins; a comb gathers those of one interface into the bus that leaves it. A block shows one
//! bus pin; where the sheet joins its members to different things, a comb takes the bus apart into them.

use zap_model::Path;

use crate::schematic::{Metrics, Xy, add, round_up, scale, text_width};

/// A comb, in its symbol's own frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comb {
    /// The interface port (`mcu.i2c`).
    pub port: Path,
    /// It takes the bus of a block apart; otherwise it gathers the pins of a part.
    pub split: bool,
    /// The thick line: along the entries, then to the bus pin or the body.
    pub spine: [Xy; 3],
    pub entries: Vec<Entry>,
    /// Away from the body.
    pub out: Xy,
}

/// A member's way into a bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: Path,
    /// The member's name in the interface (`sda`).
    pub name: String,
    pub number: Option<u32>,
    /// Where the member connects: the end of the pin's lead at a part, the outer end of a split.
    pub tip: Xy,
    /// Where the lead of the member meets the body, at a part.
    pub attach: Option<Xy>,
    /// Where the wire bends into the entry, and where the entry meets the bus.
    pub bend: Xy,
    pub on: Xy,
}

/// A member as a comb needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub path: Path,
    /// Its name in the interface.
    pub name: String,
    /// Its name on the symbol of a part.
    pub shown: String,
    pub number: Option<u32>,
}

/// How far the wires of the members run between their ends and the entries: room for the longest name.
fn run(members: &[Member], m: Metrics) -> i64 {
    let widest = members.iter().map(|x| text_width(&x.name, m.text())).max();
    round_up(widest.unwrap_or(0) + m.tenths(6), m.g).max(m.g)
}

impl Comb {
    /// Gathers `members`, whose leads end a square apart at `tips` (`along` leads from one to the next) and leave
    /// the body along `out`. Returns the comb and the connection point of the bus.
    pub(super) fn gather(
        port: Path,
        members: &[Member],
        ends: &[(Xy, Xy)],
        (out, along): (Xy, Xy),
        m: Metrics,
    ) -> (Comb, Xy) {
        let (g, run) = (m.g, run(members, m));
        let back = scale(along, -g);
        let entries: Vec<Entry> = members
            .iter()
            .zip(ends)
            .map(|(x, &(tip, attach))| Entry {
                path: x.path.clone(),
                name: x.name.clone(),
                number: x.number,
                tip,
                attach: Some(attach),
                bend: add(tip, scale(out, run)),
                on: add(add(tip, scale(out, run + g)), back),
            })
            .collect();
        let last = ends.last().map_or((0, 0), |e| e.0);
        let corner = add(last, scale(out, run + g));
        let at = add(corner, scale(out, g));
        let first = entries.first().map_or(corner, |e| e.on);
        let comb = Comb {
            port,
            split: false,
            spine: [first, corner, at],
            entries,
            out,
        };
        (comb, at)
    }

    /// Takes the bus that leaves a body at `attach` along `out` and turns at `corner` apart into `members`, the last
    /// of them at the height of the bus, the others a square apart before it.
    pub(super) fn split(
        port: Path,
        members: &[Member],
        (attach, corner): (Xy, Xy),
        (out, along): (Xy, Xy),
        m: Metrics,
    ) -> Comb {
        let (g, run) = (m.g, run(members, m));
        let n = i64::try_from(members.len()).unwrap_or(0);
        let entries: Vec<Entry> = (1..)
            .zip(members)
            .map(|(k, x)| {
                let level = add(corner, scale(along, (k - n) * g));
                let bend = add(level, scale(out, g));
                Entry {
                    path: x.path.clone(),
                    name: x.name.clone(),
                    number: None,
                    tip: add(bend, scale(out, run)),
                    attach: None,
                    bend,
                    on: add(level, scale(along, -g)),
                }
            })
            .collect();
        Comb {
            port,
            split: true,
            spine: [entries.first().map_or(corner, |e| e.on), corner, attach],
            entries,
            out,
        }
    }

    /// The area it covers, half a square more to the sides, up to its connection points.
    pub fn area(&self, m: Metrics) -> (Xy, Xy) {
        let half = m.g / 2;
        let across = (self.out.1.abs() * half, self.out.0.abs() * half);
        let ends = self
            .entries
            .iter()
            .flat_map(|e| [e.tip, e.bend, e.attach.unwrap_or(e.tip)]);
        let points = self.spine.into_iter().chain(ends);
        let (mut lo, mut hi) = (self.spine[0], self.spine[0]);
        for p in points {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
        }
        (
            (lo.0 - across.0, lo.1 - across.1),
            (hi.0 + across.0, hi.1 + across.1),
        )
    }
}
