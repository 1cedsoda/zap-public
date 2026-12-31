//! What changes first in the scene of a board when parts move: the parts, the copper that leads to them and the lines of
//! their nets. The whole scene of a large routed board takes many times as long, most of it to find that the rest is
//! as it was.

use std::collections::BTreeSet;

use zap_base::num::Point2;
use zap_geom::board::copper::CopperGeometry;
use zap_geom::board::footprint::{Footprints, parts_of, pins_of};
use zap_geom::board::{Board, Placements};
use zap_model::{Design, Net, Path};

use crate::board::SceneCache;
use crate::{Item, NetColors, PickId, Shape};

use super::{BoardView, Builder, EXACT_TREE_LIMIT, Pick};

/// See the module docs. What the scene before shows picked as one of `parts` is replaced by what `view` has. Of the copper
/// of `nets` and `large` stays what [`Moved::stays`] says. The ratsnest of `nets` is that of `view`, and of `large` stays
/// what [`Moved::is_line_elsewhere`] says.
#[derive(Debug, Default)]
pub struct Moved {
    pub view: BoardView,
    /// The parts that moved and their pads.
    pub parts: BTreeSet<PickId>,
    /// The nets at these.
    pub nets: BTreeSet<PickId>,
    /// Those of them with so many pads (ground, a supply) that their lines take longer than all else here: `view` has none.
    pub large: BTreeSet<PickId>,
    /// Where the pads of the parts were.
    left: BTreeSet<Point2>,
}

impl Moved {
    /// Whether `item`, copper of one of the nets, stays where a part of the net moved: a poured or drawn area does until
    /// it is laid anew, a track would lead to where the part was.
    pub fn stays(item: &Item) -> bool {
        item.style.color.is_some()
    }

    /// Whether `item`, a line of the ratsnest, ends at none of the places that the parts left.
    pub fn is_line_elsewhere(&self, item: &Item) -> bool {
        match &item.shape {
            Shape::Polyline(line) => line.points.iter().all(|at| !self.left.contains(at)),
            _ => true,
        }
    }
}

/// The parts `moved` of `design` at `placements`, on the board `before` that is shown.
pub fn build_moved(
    design: &Design,
    before: &Board,
    placements: Placements,
    (footprints, colors): (&Footprints, &NetColors),
    moved: &BTreeSet<&Path>,
    cache: &mut SceneCache,
) -> Moved {
    let netlist = design.netlist();
    let pins: Vec<Path> = moved.iter().flat_map(|path| pins_of(design, path)).collect();
    let on: BTreeSet<usize> = pins.iter().filter_map(|pin| netlist.index_of(pin)).collect();
    let on = on.iter().filter_map(|index| netlist.nets().get(*index));
    let (small, large): (Vec<&Net>, Vec<&Net>) = on.partition(|net| net.pins.len() <= EXACT_TREE_LIMIT);
    let names: BTreeSet<&str> = small.iter().map(|net| net.name.as_str()).collect();
    let is_on = |net: &Option<String>| net.as_deref().is_some_and(|net| names.contains(net));
    let areas = before.copper.iter();
    let areas = areas.filter(|item| matches!(item.geometry, CopperGeometry::Area(_)) && is_on(&item.net));
    let board = Board {
        regions: before.regions.clone(),
        placements,
        copper: areas.cloned().collect(),
        ..Board::new(before.outline.clone(), before.stackup.clone())
    };
    // The lines of a net end at all of its pads.
    let ends = small.iter().flat_map(|net| &net.pins);
    let ends = ends.filter_map(|pin| Some(&design.nodes().get(pin)?.scope));
    let paths: BTreeSet<&Path> = ends.chain(moved.iter().copied()).collect();
    let parts = parts_of(design, paths, &board.placements, footprints);

    let were = parts_of(design, moved.iter().copied(), &before.placements, footprints);
    let left = were.iter().filter_map(|part| Some((part, part.world?.frame)));
    let left = left.flat_map(|(part, frame)| {
        let pads = part.part.footprint.pads.iter();
        pads.filter_map(move |pad| frame.apply_point(pad.center))
    });
    let left = left.collect();

    let instances = moved.iter().map(|path| Pick::Instance((*path).clone()));
    let ids: BTreeSet<PickId> = instances
        .chain(pins.into_iter().map(Pick::Pad))
        .map(|pick| pick.id())
        .collect();
    let mut builder = Builder::new(design, &board, footprints, colors, None, cache);
    builder.copper();
    builder.parts(&parts);
    // The other pads and the areas have their meshes, and the slab its holes until the whole scene is made.
    builder.solids.laid.retain(|(key, _)| ids.contains(&key.ids.0));
    let is_moved = |made: &Option<(Pick, _)>| made.as_ref().is_some_and(|(pick, _)| ids.contains(&pick.id()));
    builder.solids.drills.retain(|(_, made)| is_moved(made));
    builder.slab_ok = true;
    builder.solid_bodies();
    // A large net would have lines between the pads of the parts that are looked at here.
    for net in &large {
        if let Some(on) = netlist.index_named(&net.name) {
            builder.ends.retain(|(net, ..)| *net != on);
        }
    }
    builder.ratsnest(&parts);

    let mut view = builder.view;
    let is_of_part = |pick: Option<PickId>| pick.is_some_and(|pick| ids.contains(&pick));
    view.scene.bodies.retain(|body| is_of_part(body.pick));
    let shown: BTreeSet<_> = view.scene.bodies.iter().map(|body| body.mesh).collect();
    view.scene.meshes.retain(|id, _| shown.contains(id));
    let ids_of = |nets: &[&Net]| nets.iter().map(|net| Pick::Net(net.name.clone()).id()).collect();
    Moved {
        view,
        nets: ids_of(&small),
        large: ids_of(&large),
        parts: ids,
        left,
    }
}
