//! The vias a board can have: what its stackup and its fab allow, with their sizes.

use std::sync::Arc;
use zap_base::num::{Nm, Point2};
use zap_geom::board::Board;
use zap_geom::board::copper::{Via, ViaMake};
use zap_geom::layers::FabProfile;
use zap_geom::poly::Shape;
use zap_geom::stack::{Backdrill, LegalSpan, Region, StackFab, ViaKind};
use zap_model::{TrackLayer, ViaSpec};

use super::RouteRules;
use super::tracks::simple_pieces;
use crate::route::{ViaArea, ViaChoice};

/// Which vias a fab makes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ViaProcess {
    /// Nobody said which fab: what the lamination allows.
    #[default]
    Unknown,
    /// Through the board only, as standard processes.
    Through,
    Of(Box<StackFab>),
}

/// The drill and pad of a microvia where no fab says it.
const MICRO: (Nm, Nm) = (Nm(100_000), Nm(300_000));

impl ViaProcess {
    pub fn of(profile: &FabProfile) -> ViaProcess {
        let process = profile.process.as_deref();
        process.map_or(ViaProcess::Through, |fab| ViaProcess::Of(Box::new(fab.clone())))
    }

    /// The limits of the process beyond through vias, where it states them.
    pub fn fab(&self) -> Option<&StackFab> {
        match self {
            ViaProcess::Of(fab) => Some(fab),
            ViaProcess::Unknown | ViaProcess::Through => None,
        }
    }

    /// What the process makes in one stackup, by the smallest span.
    fn offered(&self, region: &Region) -> Vec<LegalSpan> {
        let mut out = match self {
            ViaProcess::Of(fab) => fab.offered_spans(&region.stack),
            _ => region.stack.legal_spans(),
        };
        if *self == ViaProcess::Through {
            out.retain(|l| l.kind == ViaKind::Through);
        }
        out.sort_by_key(|l| (l.span.bottom - l.span.top, l.kind, l.span));
        out
    }

    fn size(&self, region: &Region, of: &LegalSpan, rules: &RouteRules) -> (Nm, Nm) {
        match self {
            ViaProcess::Of(fab) => fab.via_size(
                &region.stack,
                of.kind,
                of.span,
                rules.via_drill,
                rules.via_diameter,
            ),
            _ if of.kind == ViaKind::Micro => MICRO,
            _ => (rules.via_drill, rules.via_diameter),
        }
    }
}

/// The vias of one kind of region, on layers of the board.
type Offer = Vec<(ViaKind, ViaChoice)>;

fn of(offer: &Offer, kinds: &[ViaKind]) -> Vec<ViaChoice> {
    let fitting = offer.iter().filter(|(kind, _)| kinds.contains(kind));
    fitting.map(|(_, via)| *via).collect()
}
/// What a board offers where.
#[derive(Clone, Debug, Default)]
pub struct ViaMenu {
    regions: Vec<(Shape, Offer)>,
    /// Those with other vias than the first, by their index there, and the polygons that cover them.
    others: Vec<(usize, Arc<[Vec<Point2>]>)>,
}

impl ViaMenu {
    pub fn of(board: &Board, rules: &RouteRules) -> ViaMenu {
        let process = &rules.process;
        let stack = board.stack();
        let copper = board.stackup.copper();
        let regions: Vec<(Shape, Offer)> = stack
            .regions
            .iter()
            .enumerate()
            .map(|(i, region)| {
                let layer = |position| copper.get(stack.board_layer(i, position)?).copied();
                let offer = process.offered(region).into_iter().filter_map(|l| {
                    let (drill, diameter) = process.size(region, &l, rules);
                    let via = ViaChoice {
                        from: layer(l.span.top)?,
                        to: layer(l.span.bottom)?,
                        drill,
                        diameter,
                        micro: l.kind == ViaKind::Micro,
                    };
                    Some((l.kind, via))
                });
                (region.area.clone(), offer.collect())
            })
            .collect();
        let first = regions.first().map(|(_, offer)| offer);
        let others = regions
            .iter()
            .enumerate()
            .filter(|(_, (_, offer))| Some(offer) != first);
        let others = others
            .map(|(i, (area, _))| (i, simple_pieces(area).into()))
            .collect();
        ViaMenu { regions, others }
    }

    /// The drills of all vias, wherever they can be made.
    pub fn drills(&self) -> impl Iterator<Item = Nm> {
        let offers = self.regions.iter().flat_map(|(_, offer)| offer);
        offers.map(|(_, via)| via.drill)
    }
    /// What the copper of any via has beyond its hole at least.
    pub fn least_ring(&self) -> Nm {
        let offers = self.regions.iter().flat_map(|(_, offer)| offer);
        let rings = offers.map(|(_, via)| Nm((via.diameter.0 - via.drill.0) / 2));
        rings.min().unwrap_or(Nm::ZERO)
    }
    /// The vias of `kinds` in the first region, the smallest span first.
    pub fn choices(&self, kinds: &[ViaKind]) -> Vec<ViaChoice> {
        self.regions
            .first()
            .map_or_else(Vec::new, |(_, offer)| of(offer, kinds))
    }

    /// The vias of `kinds` in the regions that have others than the first.
    pub fn elsewhere(&self, kinds: &[ViaKind]) -> Vec<ViaArea> {
        let usual = self.choices(kinds);
        let areas = self.others.iter().filter_map(|(i, pieces)| {
            Some(ViaArea {
                pieces: Arc::clone(pieces),
                choices: of(&self.regions.get(*i)?.1, kinds),
            })
        });
        areas.filter(|area| area.choices != usual).collect()
    }

    /// The sides of the regions that have other vias than the first: no via lies across them.
    pub fn borders(&self) -> impl Iterator<Item = (Point2, Point2)> {
        let areas = self.others.iter().filter_map(|(i, _)| self.regions.get(*i));
        areas.flat_map(|(area, _)| area.rings()).flat_map(|ring| {
            let points = ring.points();
            points.iter().copied().zip(points.iter().copied().cycle().skip(1))
        })
    }

    /// The via at `at` that joins two layers with the least copper beyond them; what the region offers there.
    pub fn smallest(
        &self,
        at: Point2,
        a: usize,
        b: usize,
        kinds: &[ViaKind],
    ) -> Option<(ViaKind, ViaChoice)> {
        let (low, high) = (a.min(b), a.max(b));
        let mut fitting = self.at(at).filter(|(kind, _)| kinds.contains(kind));
        fitting.find(|(_, v)| v.from <= low && high <= v.to).copied()
    }

    /// The vias that can be made at a point, the smallest span first.
    pub fn at(&self, at: Point2) -> impl Iterator<Item = &(ViaKind, ViaChoice)> {
        let region = self.regions.iter().find(|(area, _)| area.contains(at));
        region
            .or(self.regions.first())
            .into_iter()
            .flat_map(|(_, offer)| offer)
    }
    /// The size of a via of `kind` at `at`, where its statement gives none.
    fn size(&self, at: Point2, kind: ViaKind, (from, to): (usize, usize)) -> Option<(Nm, Nm)> {
        let exact = self
            .at(at)
            .find(|(k, v)| *k == kind && (v.from, v.to) == (from, to));
        let via = exact.or_else(|| self.at(at).find(|(k, _)| *k == kind));
        via.map(|(_, v)| (v.drill, v.diameter))
    }
}

/// The via a track states where it goes from layer `a` to `b`. One through the board is drilled through all the copper
/// there is at its place, whatever it joins.
pub(super) fn stated(
    board: &Board,
    menu: &ViaMenu,
    rules: &RouteRules,
    at: Point2,
    (a, b): (usize, usize),
    style: Option<&ViaSpec>,
    size: Option<(Nm, Nm)>,
) -> Via {
    let kind = style.map_or(ViaKind::Through, |s| s.kind);
    let layer = |role: &TrackLayer| board.layer_of(role, |region| region.contains(at));
    let stated = style.and_then(|s| Some((layer(&s.span.0)?, layer(&s.span.1)?)));
    let (a, b) = stated.unwrap_or((a, b));
    let (from, to) = if a == b {
        // It joins nothing; the design rules say so (`drc.via`).
        (a, a)
    } else if kind == ViaKind::Through {
        let copper = board.copper_at(at);
        (
            copper.first().copied().unwrap_or(a.min(b)),
            copper.last().copied().unwrap_or(a.max(b)),
        )
    } else {
        (a.min(b), a.max(b))
    };
    let (drill, diameter) = match size {
        Some((diameter, drill)) => (drill, diameter),
        None => menu
            .size(at, kind, (from, to))
            .unwrap_or((rules.via_drill, rules.via_diameter)),
    };
    let backdrill = style.into_iter().flat_map(|s| &s.backdrill).filter_map(|b| {
        Some(Backdrill {
            from: if b.from_bottom {
                zap_geom::layers::Side::Bottom
            } else {
                zap_geom::layers::Side::Top
            },
            to: board.stackup.copper_position(layer(&b.to)?)?,
            stub: b.stub,
        })
    });
    Via {
        at,
        drill,
        diameter,
        from,
        to,
        net: None,
        by: zap_geom::board::copper::LaidBy::Hand,
        make: ViaMake {
            micro: kind == ViaKind::Micro,
            stated: matches!(kind, ViaKind::Blind | ViaKind::Buried).then_some(kind),
            fill: style.map(|s| s.fill).unwrap_or_default(),
            tent: style.map(|s| s.tent).unwrap_or_default(),
            backdrill: backdrill.collect(),
        },
    }
}

#[cfg(test)]
mod tests;
