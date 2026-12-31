//! Which copper a board has where, when parts of it have stackups of their own (spec section 12.2).
//!
//! Copper is always on a layer of the board's [`Board::stackup`], that of the first region; the layer maps of the
//! others say which of those layers they continue.

use zap_base::num::{Nm, Point2};
use zap_model::ZoneLayer;

use super::zones::zone_layer;
use super::{Board, WorldPlacement};
use crate::cad::Pose;
use crate::footprint::PadKind;
use crate::layers::{Side, Stackup};
use crate::poly::Shape;
use crate::stack::{BoardStack, Folded, LayerStack, Region, StackKind};

/// What a board is made of: its stackup, and where parts of it have their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardLayers {
    pub stackup: Stackup,
    /// Empty for one stackup everywhere of which only names and thicknesses are known.
    pub regions: BoardStack,
}

impl From<Stackup> for BoardLayers {
    fn from(stackup: Stackup) -> BoardLayers {
        BoardLayers {
            stackup,
            regions: BoardStack::default(),
        }
    }
}

impl BoardLayers {
    /// The layers of the regions, or `otherwise` everywhere if there are none.
    pub fn of(regions: BoardStack, otherwise: Stackup) -> BoardLayers {
        let root = regions.regions.first();
        BoardLayers {
            stackup: root.map_or(otherwise, |r| r.stack.stackup().clone()),
            regions,
        }
    }
}
impl Board {
    /// The board with the stackups of its regions; one without any is a region of its stackup over its outline.
    pub fn stack(&self) -> BoardStack {
        if !self.regions.regions.is_empty() {
            return self.regions.clone();
        }
        let mut rings = vec![self.outline.outer.clone()];
        rings.extend(self.outline.holes.iter().cloned());
        let area = Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty());
        BoardStack {
            regions: vec![Region::new("board", LayerStack::of(self.stackup.clone()), area)],
            ..BoardStack::default()
        }
    }

    /// Whether the layers differ from place to place.
    pub fn is_divided(&self) -> bool {
        self.regions.regions.len() > 1
    }

    /// The stackup index of the board's copper that a region's copper `position` continues.
    pub fn region_copper(&self, region: usize, position: usize) -> Option<usize> {
        let layer = self.regions.board_layer(region, position)?;
        self.stackup.copper().get(layer).copied()
    }

    /// The copper layers at a point, from the top, as indices of the stackup.
    pub fn copper_at(&self, at: Point2) -> Vec<usize> {
        let region = self
            .is_divided()
            .then(|| self.regions.region_at(at))
            .flatten()
            .and_then(|i| Some((i, self.regions.regions.get(i)?)));
        let Some((index, region)) = region else {
            return self.stackup.copper();
        };
        (0..region.stack.copper_count())
            .filter_map(|p| self.region_copper(index, p))
            .collect()
    }

    /// The outer copper on `side` at a point.
    pub fn outer_copper_at(&self, at: Point2, side: Side) -> Option<usize> {
        let copper = self.copper_at(at);
        match side {
            Side::Top => copper.first().copied(),
            Side::Bottom => copper.last().copied(),
        }
    }

    /// The copper layers a pad at `at` is on, of a part on `side`; for an unplated hole those it goes through.
    pub fn pad_layers(&self, kind: PadKind, side: Side, at: Point2) -> Vec<usize> {
        match kind {
            PadKind::Smd => self.outer_copper_at(at, side).into_iter().collect(),
            PadKind::SmdFar => self.outer_copper_at(at, side.flip()).into_iter().collect(),
            PadKind::Plated(_) | PadKind::Hole(_) => self.copper_at(at),
        }
    }

    /// The copper layer a statement names by its role. The role is one of the region where the statement `lies`; on
    /// several it is that of the first of them that has such a layer.
    pub fn layer_of(&self, role: &ZoneLayer, lies: impl Fn(&Shape) -> bool) -> Option<usize> {
        self.layers_of(role, lies).first().copied()
    }

    /// The copper layers a statement names by its role: one per region where it `lies`, each once.
    pub fn layers_of(&self, role: &ZoneLayer, lies: impl Fn(&Shape) -> bool) -> Vec<usize> {
        let of_root = || zone_layer(&self.stackup, role).into_iter().collect();
        if !self.is_divided() || matches!(role, ZoneLayer::Named(_)) {
            return of_root();
        }
        let mut touched = false;
        let mut out = Vec::new();
        for (i, region) in self.regions.regions.iter().enumerate() {
            if !lies(&region.area) {
                continue;
            }
            touched = true;
            let stackup = region.stack.stackup();
            let position = zone_layer(stackup, role).and_then(|l| stackup.copper_position(l));
            let layer = position.and_then(|p| self.region_copper(i, p));
            out.extend(layer.filter(|l| !out.contains(l)));
        }
        if touched { out } else { of_root() }
    }
    /// The regions that lack a copper layer.
    pub fn regions_without(&self, layer: usize) -> impl Iterator<Item = &Region> {
        let position = self.stackup.copper_position(layer);
        let divided = self.is_divided();
        let regions = self.regions.regions.iter().enumerate();
        regions
            .filter(move |(i, _)| {
                divided && position.is_none_or(|p| self.regions.region_layer(*i, p).is_none())
            })
            .map(|(_, r)| r)
    }

    /// Where a copper layer exists; `None` where that is the whole board.
    pub fn copper_area(&self, layer: usize) -> Option<Shape> {
        self.regions_without(layer).next()?;
        let position = self.stackup.copper_position(layer)?;
        let having = self.regions.regions.iter().enumerate();
        let having = having.filter(|(i, _)| self.regions.region_layer(*i, position).is_some());
        Some(Shape::union_all(having.map(|(_, r)| &r.area)))
    }

    /// The heights of the lower and the upper face of the board at a point, from the lower face of the first region.
    pub fn faces_at(&self, at: Point2) -> (Nm, Nm) {
        let region = self.regions.region_at(at);
        let of = region.and_then(|i| Some((i, self.regions.regions.get(i)?)));
        let Some((index, region)) = of else {
            return (Nm::ZERO, self.stackup.thickness());
        };
        let low = self.regions.offset(index);
        (
            low,
            Nm(low.0.saturating_add(region.stack.stackup().thickness().0)),
        )
    }

    /// Where a body placed at `world` stands: on the face of its region, and moved with it where the board is folded.
    pub fn body_pose(&self, folded: Option<&Folded>, world: &WorldPlacement) -> Pose {
        let at = Point2::new(world.frame.translation.x, world.frame.translation.y);
        let (low, high) = self.faces_at(at);
        let mut pose = world.pose(high);
        if world.side.is_bottom() {
            pose.at[2] = low;
        }
        match folded.and_then(|f| f.frame_at(at)) {
            Some(frame) => pose.then(&frame.pose()),
            None => pose,
        }
    }

    /// Whether the board has a flexible region.
    pub fn is_flexible(&self) -> bool {
        let mut regions = self.regions.regions.iter();
        regions.any(|r| r.stack.kind == StackKind::Flex)
    }
}

#[cfg(test)]
mod tests;
