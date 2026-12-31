//! What a board is laid out with besides the design: the stackup, the routing defaults and the footprint
//! options, all from the project's fab target ([`BoardSetup::of`]).

use std::collections::BTreeMap;
use std::hash::Hash;

use zap_base::num::Nm;
use zap_geom::board::zones::ZONE_MIN_WIDTH;
use zap_geom::layers::{FabProfile, Stackup};
use zap_model::{Design, Designators};

use crate::board::{LayoutSolution, RouteRules};
use zap_geom::board::content::{Content, ContentHasher};
use zap_geom::board::{Board, BoardLayers, Footprints, LegendStyle, SilkCache, place_legends, trim_silk};
use zap_geom::stack::BoardStack;

#[cfg(test)]
mod tests;

/// The stackup, routing defaults and footprint options of a board.
#[derive(Clone, Debug)]
pub struct BoardSetup {
    /// That of the first region, where there are any.
    pub stackup: Stackup,
    /// The stackups of parts of the board and its bends ([`BoardSetup::with_regions`]).
    pub regions: BoardStack,
    pub rules: RouteRules,
    /// The narrowest copper of a pour.
    pub pour_width: Nm,
    pub footprints: Footprints,
    /// Sizes and clearances of the reference designators on the silkscreen.
    pub legend: LegendStyle,
    /// The designators the project recorded (its lock file); `None` numbers the parts afresh
    /// ([`zap_model::refdes::assign`] with nothing pinned).
    pub designators: Option<Designators>,
}

impl Default for BoardSetup {
    /// No fab target: two-layer FR4, `zap_geom::board`'s routing defaults, no footprints.
    fn default() -> BoardSetup {
        BoardSetup::of(None)
    }
}

impl BoardSetup {
    /// The setup of a fab target: its stackup, its default track width, clearance and via size where the
    /// layout states none, the mask expansion it expects and silkscreen at least as wide as it prints and
    /// as far from the mask openings as it keeps. Without a target the defaults of [`BoardSetup::default`].
    pub fn of(target: Option<&FabProfile>) -> BoardSetup {
        let mut footprints = Footprints::default();
        if let Some(p) = target {
            let o = &mut footprints.options;
            o.mask = p.mask_expansion;
            o.silk_width = o.silk_width.max(p.min_silk_width);
            o.silk_clearance = o.silk_clearance.max(p.silk_clearance());
        }
        BoardSetup {
            stackup: target.map_or_else(Stackup::two_layer_fr4, FabProfile::stackup),
            regions: BoardStack::default(),
            rules: target.map_or_else(RouteRules::default, RouteRules::of),
            pour_width: target.map_or(ZONE_MIN_WIDTH, |p| p.min_track),
            footprints,
            legend: target.map_or_else(LegendStyle::default, |p| {
                LegendStyle::at_least(p.min_silk_width, p.silk_clearance(), p.min_edge_clearance)
            }),
            designators: None,
        }
    }

    /// The setup of a board whose layout states its stackups; without any region it is this one.
    #[must_use]
    pub fn with_regions(self, regions: BoardStack) -> BoardSetup {
        let layers = BoardLayers::of(regions, self.stackup);
        BoardSetup {
            stackup: layers.stackup,
            regions: layers.regions,
            ..self
        }
    }

    pub fn layers(&self) -> BoardLayers {
        BoardLayers {
            stackup: self.stackup.clone(),
            regions: self.regions.clone(),
        }
    }
    /// Adds the stackup, routing defaults and footprints to `into`: the options, the design's own land patterns and the
    /// project's footprints.
    pub fn content(&self, into: &mut ContentHasher) {
        self.stackup.hash(into);
        self.regions.content(into);
        into.debug(&self.rules);
        into.debug(&self.pour_width);
        self.footprints.options.hash(into);
        into.debug(&self.footprints.named);
        self.footprints.parts.content(into);
        into.debug(&self.legend);
        for (path, designator) in self.designators.iter().flat_map(|d| d.iter()) {
            (path, designator).hash(into);
        }
    }
}

/// Makes the silkscreen: the lines of the parts give way to the pads of others ([`trim_silk`]), and the reference
/// designators find their places ([`place_legends`]). What is left out joins the solution's diagnostics.
pub(crate) fn finish(
    design: &Design,
    board: &mut Board,
    solution: &mut LayoutSolution,
    setup: &BoardSetup,
    cache: &mut SilkCache,
) {
    let fresh;
    let designators = match &setup.designators {
        Some(d) => d,
        None => {
            fresh = zap_model::refdes::assign(design, &BTreeMap::new());
            &fresh
        }
    };
    let lost = trim_silk(
        design,
        board,
        &setup.footprints,
        setup.legend.pad_clearance,
        cache,
    );
    solution.diagnostics.extend(lost);
    let (legends, diagnostics) = place_legends(
        design,
        board,
        &setup.footprints,
        designators,
        &setup.legend,
        cache,
    );
    board.legends = legends;
    solution.diagnostics.extend(diagnostics);
}

/// What [`crate::board::layout_design`] keeps between builds: results of the slow stages by the exact content of
/// their inputs, so a build gives the same board whatever the cache holds.
#[derive(Debug, Default)]
pub struct LayoutCache {
    /// The router's search results ([`crate::route::Memo`]).
    pub(crate) route: crate::route::Memo,
    /// The copper of the zones ([`zap_geom::board::zones::PourCache`]).
    pub(crate) pour: zap_geom::board::zones::PourCache,
    /// What the silkscreen keeps clear of.
    pub(crate) silk: SilkCache,
}

impl LayoutCache {
    /// The pours alone, for the layout of a board that is much like this one: its zones are poured again only where their
    /// surroundings differ.
    #[must_use]
    pub fn pours(&self) -> LayoutCache {
        LayoutCache {
            pour: self.pour.clone(),
            ..LayoutCache::default()
        }
    }

    /// What pouring the zones had to do so far.
    pub fn pour_work(&self) -> zap_geom::board::PourWork {
        self.pour.work()
    }

    /// What telling the copper of the nets apart had to do so far.
    pub fn join_work(&self) -> zap_geom::board::joins::JoinWork {
        self.pour.joins.work()
    }
    /// Router searches answered from the cache and searches run, since it was made.
    pub fn route_searches(&self) -> (u64, u64) {
        (self.route.hits, self.route.misses)
    }
}
