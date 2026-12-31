//! The distances that voltages ask for (spec section 12.10), measured: through air, along the surface around slots and over
//! the edge, to the edge and to holes, and where only laminate is between two nets.

use std::collections::BTreeMap;

use zap_base::num::Nm;
use zap_geom::board::Board;
use zap_geom::board::apart::{Prepared, length_between};
use zap_geom::board::distances::{Distances, Group, Place, around, over_edge};
use zap_geom::board::measure::{NearKind, Owner, Spot};
use zap_geom::poly::{Rect, Shape};
use zap_model::Tent;

use super::elements::{Copper, Elements};
use super::index::{Grid, grow, touch};
use super::measure::{CELL, close, item, same_net, shares_layer, spot};

/// The board under the copper.
pub(super) struct Ground<'a> {
    /// Without its cutouts and its holes without copper.
    pub body: &'a Prepared,
    /// Whole, without cutouts.
    pub outline: &'a Shape,
}

/// The copper with what the needs know it by.
struct Asked<'a> {
    e: &'a Elements,
    board: &'a Board,
    distances: &'a Distances,
    groups: Vec<Group>,
    /// Copper that an opening in the solder mask lays bare, by position.
    open: Vec<bool>,
}

/// What a piece of copper goes by: its net, a pin without one by its path.
fn name_of(c: &Copper) -> Option<String> {
    c.net.clone().or_else(|| c.pin.as_ref().map(ToString::to_string))
}

impl Asked<'_> {
    fn place(&self, i: usize, layer: usize) -> Place {
        if self.distances.is_inside(layer) {
            return Place::Inside;
        }
        match self.e.copper[i].owner {
            Owner::Pad { .. } => Place::Pad,
            Owner::Copper { .. } | Owner::Via { .. } if !self.open[i] => Place::Covered,
            _ => Place::Bare,
        }
    }

    fn found(
        &self,
        items: &[usize],
        at: Option<Rect>,
        layer: usize,
        (size, limit): (Nm, Nm),
        which: (usize, NearKind),
    ) -> Spot {
        let items = items.iter().map(|i| &self.e.copper[*i]);
        let items = items
            .map(|c| item(self.board, &c.owner, c.net.as_ref()))
            .collect();
        Spot {
            measured: true,
            apart: Some(which),
            ..spot(items, at, Some(layer), size, limit)
        }
    }

    /// The needs between two pieces of copper; none within one net.
    fn needs(&self, i: usize, j: usize) -> &[usize] {
        let (a, b) = (&self.e.copper[i], &self.e.copper[j]);
        if same_net(a.net.as_ref(), b.net.as_ref()) {
            return &[];
        }
        self.distances.between(self.groups[i], self.groups[j])
    }

    /// What two pieces on one layer do not keep.
    fn pair(&self, i: usize, j: usize, out: &mut Vec<Spot>) {
        let (a, b) = (&self.e.copper[i], &self.e.copper[j]);
        let shared = || a.layers.iter().copied().filter(|l| b.layers.contains(l));
        let (inside, outside) = (
            shared().find(|l| self.distances.is_inside(*l)),
            shared().find(|l| !self.distances.is_inside(*l)),
        );
        let needs = self.needs(i, j);
        // The worst of each kind says it all.
        let mut straight: Option<(Nm, usize, usize)> = None;
        let mut surface: Option<(Nm, Nm, usize, usize)> = None;
        for &need in needs {
            for layer in [outside, inside].into_iter().flatten() {
                let asked = self
                    .distances
                    .asked(need, self.place(i, layer), self.place(j, layer));
                if straight.is_none_or(|s| asked.straight > s.0) {
                    straight = Some((asked.straight, need, layer));
                }
                if asked.surface > surface.map_or(Nm::ZERO, |s| s.0) {
                    surface = Some((asked.surface, asked.groove, need, layer));
                }
            }
        }
        if let Some((limit, need, layer)) = straight
            && let Some((p, q)) = a.edges().closest(b.edges(), limit.0)
        {
            let size = Nm(length_between(p, q));
            out.push(self.found(
                &[i, j],
                around(&[p, q]),
                layer,
                (size, limit),
                (need, NearKind::Clearance),
            ));
            return;
        }
        if let Some((limit, groove, need, layer)) = surface
            && let Some(way) = self
                .distances
                .surface(groove)
                .and_then(|s| s.way(a.edges(), b.edges(), limit.0))
        {
            let at = around(&way.points);
            out.push(self.found(
                &[i, j],
                at,
                layer,
                (way.length, limit),
                (need, NearKind::Creepage),
            ));
        }
    }

    /// Copper on the two sides of the board: over its edge or through a slot, and through the laminate.
    fn sides(&self, ground: &Ground<'_>, out: &mut Vec<Spot>) {
        let needs = self.distances.needs();
        let creeping = needs.iter().map(|n| n.creepage).max().unwrap_or(Nm::ZERO);
        let thickness = self.board.stackup.thickness();
        let over = creeping > thickness;
        let solid = needs.iter().any(|n| n.solid);
        if !over && !solid {
            return;
        }
        let margin = if over {
            Nm(creeping.0 - thickness.0)
        } else {
            Nm::ZERO
        };
        let boxes: Vec<Rect> = self.e.copper.iter().map(|c| c.bbox).collect();
        // Through the laminate the thinnest place of two nets says it for the others.
        let mut thin: BTreeMap<(usize, Option<String>, Option<String>), Spot> = BTreeMap::new();
        for (i, j) in Grid::new(&boxes, margin, CELL).pairs(&boxes, margin) {
            let (a, b) = (&self.e.copper[i], &self.e.copper[j]);
            if shares_layer(&a.layers, &b.layers).is_some() {
                continue;
            }
            for &need in self.needs(i, j) {
                let asked = &needs[need];
                let is_outside = |c: &Copper| c.layers.iter().any(|l| !self.distances.is_inside(*l));
                if asked.creepage > thickness
                    && is_outside(a)
                    && is_outside(b)
                    && let Some(way) =
                        over_edge(ground.body, thickness, a.edges(), b.edges(), asked.creepage.0)
                {
                    let layer = a.layers.first().copied().unwrap_or(0);
                    let said = (way.length, asked.creepage);
                    let at = around(&way.points);
                    out.push(self.found(&[i, j], at, layer, said, (need, NearKind::Creepage)));
                }
                if !asked.solid || !touch(&a.bbox, &b.bbox) || a.edges().touching(b.edges()) == Some(false) {
                    continue;
                }
                let Some((layer, between)) = self.laminate(a, b) else {
                    continue;
                };
                let (x, y) = (name_of(a), name_of(b));
                let key = if x <= y { (need, x, y) } else { (need, y, x) };
                if thin.get(&key).is_some_and(|s| s.size <= between) {
                    continue;
                }
                let Some(at) = a.shape.intersection(&b.shape).bbox() else {
                    continue;
                };
                let found = self.found(
                    &[i, j],
                    Some(at),
                    layer,
                    (between, Nm::ZERO),
                    (need, NearKind::Solid),
                );
                thin.insert(key, found);
            }
        }
        out.extend(thin.into_values());
    }

    /// The least height of what is between the copper of two pieces, with the layer of the first.
    fn laminate(&self, a: &Copper, b: &Copper) -> Option<(usize, Nm)> {
        let stackup = &self.board.stackup;
        let half = |l: usize| stackup.layer(l).map_or(0, |l| l.thickness.0 / 2);
        let pairs = a
            .layers
            .iter()
            .flat_map(|x| b.layers.iter().map(move |y| (*x, *y)));
        let heights = pairs.filter_map(|(x, y)| {
            let apart = (stackup.elevation(x)?.0 - stackup.elevation(y)?.0).abs();
            Some((x, Nm((apart - half(x) - half(y)).max(0))))
        });
        heights.min_by_key(|(layer, height)| (*height, *layer))
    }

    /// Copper too close to the outer edge of the board or to a hole without copper.
    fn borders(&self, ground: &Ground<'_>, out: &mut Vec<Spot>) {
        for (index, need) in self.distances.needs().iter().enumerate() {
            if !need.edge && !need.holes {
                continue;
            }
            let of = |c: &Copper| name_of(c).is_some_and(|n| need.a.contains(&n));
            let limit = |c: &Copper| {
                let outside = c.layers.iter().find(|l| !self.distances.is_inside(**l));
                let layer = outside.or(c.layers.first()).copied();
                (
                    if outside.is_some() {
                        need.creepage.max(need.bare)
                    } else {
                        need.inner
                    },
                    layer,
                )
            };
            let holes: Vec<(Prepared, Rect)> = self
                .e
                .holes
                .iter()
                .filter(|h| need.holes && !h.plated)
                .map(|h| (Prepared::new(&h.shape), h.bbox))
                .collect();
            for (i, c) in self.e.copper.iter().enumerate().filter(|(_, c)| of(c)) {
                let (limit, Some(layer)) = limit(c) else { continue };
                let mut near = |points: &[zap_base::num::Point2; 2]| {
                    let size = Nm(length_between(points[0], points[1]));
                    out.push(self.found(
                        &[i],
                        around(points),
                        layer,
                        (size, limit),
                        (index, NearKind::Border),
                    ));
                };
                if need.edge {
                    let rings = ground.outline.polygons().iter().map(|p| p.outer().points());
                    let mut best: Option<(i64, [zap_base::num::Point2; 2])> = None;
                    for ring in rings {
                        for (k, from) in ring.iter().enumerate() {
                            let to = ring[(k + 1) % ring.len()];
                            let within = best.map_or(limit.0, |b| b.0);
                            let side = Prepared::line(*from, to);
                            if let Some((p, q)) = c.edges().closest(&side, within) {
                                best = Some((length_between(p, q), [p, q]));
                            }
                        }
                    }
                    if let Some((_, points)) = best {
                        near(&points);
                    }
                }
                for (hole, bbox) in &holes {
                    if touch(&grow(&c.bbox, limit), bbox)
                        && let Some((p, q)) = c.edges().closest(hole, limit.0)
                    {
                        near(&[p, q]);
                    }
                }
            }
        }
    }
}

/// The places that do not keep a need, by pairs of copper, then those on two sides of the board, then the borders.
pub(super) fn too_close(
    e: &Elements,
    board: &Board,
    distances: &Distances,
    ground: &Ground<'_>,
) -> Vec<Spot> {
    let bare: Vec<_> = e
        .openings
        .iter()
        .filter(|o| matches!(o.owner, Owner::Marking { .. }))
        .collect();
    let bottom = board.stackup.copper().last().copied();
    let is_open = |c: &Copper| {
        let via = match c.owner {
            Owner::Via { index } => board.vias.get(index),
            _ => None,
        };
        if via.is_some_and(|v| v.make.tent == Tent::Open) {
            return true;
        }
        bare.iter().any(|o| {
            c.layers
                .iter()
                .any(|l| !distances.is_inside(*l) && o.bottom == (Some(*l) == bottom))
                && touch(&o.bbox, &c.bbox)
                && !c.shape.intersection(&o.shape).is_empty()
        })
    };
    let asked = Asked {
        e,
        board,
        distances,
        groups: e
            .copper
            .iter()
            .map(|c| distances.group(name_of(c).as_deref()))
            .collect(),
        open: e.copper.iter().map(is_open).collect(),
    };
    let mut out = Vec::new();
    for (i, j) in close(e, distances.widest(), |i, j| !asked.needs(i, j).is_empty()) {
        asked.pair(i, j, &mut out);
    }
    asked.sides(ground, &mut out);
    asked.borders(ground, &mut out);
    out
}
