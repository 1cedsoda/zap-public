//! The order a board is pressed in, and the vias that order allows.
//!
//! A board starts as cores (copper on both faces of a cured sheet) and foils. Each press joins cores, foils
//! and what earlier presses made into a new solid piece. A piece can be drilled through and plated, so its
//! span is a mechanical via, buried under what later presses add. A laser drills from a face of a piece
//! through its first dielectric, which makes the microvias.

use zap_base::num::Nm;

use super::{LayerStack, ViaKind};

/// The deepest hole that counts as a microvia: 0.25 mm (IPC's definition since 2013, at most 1:1; as cited by
/// <https://en.wikipedia.org/wiki/Microvia>, read 2026-12-24, the standard itself was not read). A fab's
/// own limit is smaller ([`super::MicroLimits::depth`]).
pub const MICRO_MAX_DEPTH: Nm = Nm(250_000);

/// Two copper positions, `top < bottom`, 0-based from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub top: usize,
    pub bottom: usize,
}

impl Span {
    /// The span between two positions in any order.
    pub fn new(a: usize, b: usize) -> Span {
        Span {
            top: a.min(b),
            bottom: a.max(b),
        }
    }

    /// Whether `other` lies within this span, ends included.
    pub fn covers(self, other: Span) -> bool {
        self.top <= other.top && other.bottom <= self.bottom
    }

    pub fn contains(self, position: usize) -> bool {
        self.top <= position && position <= self.bottom
    }

    /// Whether the two run through a common dielectric; spans that only meet on a copper layer do not.
    pub fn crosses(self, other: Span) -> bool {
        self.top.max(other.top) < self.bottom.min(other.bottom)
    }

    /// The kind this span makes a mechanically drilled via on a board of `copper` layers. Micro is never implied; it is
    /// a choice.
    pub fn via_kind(self, copper: usize) -> ViaKind {
        match (self.top == 0, self.bottom + 1 == copper) {
            (true, true) => ViaKind::Through,
            (false, false) => ViaKind::Buried,
            _ => ViaKind::Blind,
        }
    }
}

/// The presses of a board in order, each as the copper it joins into one piece. The cores are not presses:
/// they come cured. A two-layer board is one core and has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Lamination {
    pub presses: Vec<Span>,
}

impl Lamination {
    /// Everything in one press: only through vias and vias through single cores.
    pub fn single(copper: usize) -> Lamination {
        Lamination::sequential(copper, 0)
    }

    /// `build_up` layers added on each side one after the other around the rest (`n + N + n`).
    pub fn sequential(copper: usize, build_up: usize) -> Lamination {
        let presses = (0..=build_up)
            .rev()
            .filter_map(|k| {
                let bottom = copper.checked_sub(1 + k)?;
                (k < bottom).then_some(Span { top: k, bottom })
            })
            .collect();
        Lamination { presses }
    }
}

/// A via the lamination can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LegalSpan {
    pub span: Span,
    pub kind: ViaKind,
    /// When it is drilled: 0 in a core before the first press, `n` after the `n`-th press.
    pub step: usize,
}

/// Microvias through consecutive dielectrics, which together join more than two layers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MicroChain {
    pub span: Span,
    /// Top to bottom.
    pub links: Vec<LegalSpan>,
    /// Each link is made on top of a finished one, so they can stand on each other; otherwise they can only
    /// be staggered.
    pub stackable: bool,
}

impl LayerStack {
    /// The solid pieces in the order they come to be: the cores (step 0), then the presses.
    fn pieces(&self) -> Vec<(Span, usize)> {
        let mut out: Vec<(Span, usize)> = self
            .cores()
            .into_iter()
            .map(|top| (Span::new(top, top + 1), 0))
            .collect();
        out.extend(
            self.lamination
                .presses
                .iter()
                .enumerate()
                .map(|(i, s)| (*s, i + 1)),
        );
        out
    }

    /// What is wrong with the lamination, one sentence each; empty for a board that can be pressed.
    pub fn lamination_faults(&self) -> Vec<String> {
        let copper = self.copper_count();
        let mut out = Vec::new();
        if copper == 0 {
            out.push("there is no copper layer".to_owned());
            return out;
        }
        let name = |s: Span| self.span_name(s);
        for gap in 0..copper - 1 {
            if self.gap(gap).is_empty() {
                out.push(format!(
                    "there is no dielectric between {}",
                    name(Span::new(gap, gap + 1))
                ));
            }
        }
        let mut pieces: Vec<Span> = Vec::new();
        for top in self.cores() {
            let core = Span::new(top, top + 1);
            if pieces.last().is_some_and(|p| p.bottom == top) {
                out.push(format!(
                    "the cores {} and {} share a copper layer; one of them has to be a prepreg",
                    name(Span::new(top - 1, top)),
                    name(core)
                ));
            }
            pieces.push(core);
        }
        for (i, &press) in self.lamination.presses.iter().enumerate() {
            let n = i + 1;
            if press.top >= press.bottom || press.bottom >= copper {
                out.push(format!("press {n} joins layers the stackup does not have"));
                continue;
            }
            if let Some(cut) = pieces
                .iter()
                .find(|p| !press.covers(**p) && press.top <= p.bottom && p.top <= press.bottom)
            {
                out.push(format!(
                    "press {n} ({}) takes only a part of the piece {}, which is already solid",
                    name(press),
                    name(*cut)
                ));
            }
            if pieces.contains(&press) {
                out.push(format!("press {n} ({}) joins nothing new", name(press)));
            }
            pieces.push(press);
        }
        let whole = Span::new(0, copper - 1);
        if copper > 1 && !pieces.contains(&whole) {
            out.push(format!("no press joins the whole board {}", name(whole)));
        }
        out
    }

    /// Every via this lamination can make, by step, then span, then kind. Which of them a fab offers is
    /// [`super::StackFab::offered_spans`]. Spans of a faulty lamination ([`LayerStack::lamination_faults`])
    /// are left out where they name layers that do not exist.
    pub fn legal_spans(&self) -> Vec<LegalSpan> {
        let copper = self.copper_count();
        let mut out: Vec<LegalSpan> = Vec::new();
        let mut add = |span: Span, kind: ViaKind, step: usize| {
            if !out.iter().any(|l| l.span == span && l.kind == kind) {
                out.push(LegalSpan { span, kind, step });
            }
        };
        for (piece, step) in self.pieces() {
            if piece.top >= piece.bottom || piece.bottom >= copper {
                continue;
            }
            add(piece, piece.via_kind(copper), step);
            for micro in [
                Span::new(piece.top, piece.top + 1),
                Span::new(piece.bottom - 1, piece.bottom),
            ] {
                if self.dielectric(micro) <= MICRO_MAX_DEPTH {
                    add(micro, ViaKind::Micro, step);
                }
            }
        }
        out.sort_by_key(|l| (l.step, l.span, l.kind));
        out
    }

    /// The runs of at least two consecutive microvias, by span.
    pub fn micro_chains(&self) -> Vec<MicroChain> {
        let mut micro: Vec<LegalSpan> = self
            .legal_spans()
            .into_iter()
            .filter(|l| l.kind == ViaKind::Micro)
            .collect();
        micro.sort_by_key(|l| l.span);
        let mut out = Vec::new();
        for start in 0..micro.len() {
            for end in start + 1..micro.len() {
                let links = &micro[start..=end];
                if links.windows(2).any(|w| w[0].span.bottom != w[1].span.top) {
                    break;
                }
                let steps = |up: bool| {
                    links
                        .windows(2)
                        .all(|w| (w[0].step < w[1].step) == up && w[0].step != w[1].step)
                };
                out.push(MicroChain {
                    span: Span::new(links[0].span.top, links[links.len() - 1].span.bottom),
                    links: links.to_vec(),
                    stackable: steps(true) || steps(false),
                });
            }
        }
        out
    }

    /// The via of `kinds` that joins `a` and `b` with the least copper beyond them; of equal spans the first
    /// in the order of `kinds`.
    pub fn smallest_span(&self, a: usize, b: usize, kinds: &[ViaKind]) -> Option<LegalSpan> {
        smallest(&self.legal_spans(), a, b, kinds)
    }
}

pub(super) fn smallest(spans: &[LegalSpan], a: usize, b: usize, kinds: &[ViaKind]) -> Option<LegalSpan> {
    let want = Span::new(a, b);
    spans
        .iter()
        .filter(|l| l.span.covers(want))
        .filter_map(|l| {
            let rank = kinds.iter().position(|k| *k == l.kind)?;
            Some((l.span.bottom - l.span.top, rank, *l))
        })
        .min()
        .map(|(_, _, l)| l)
}
