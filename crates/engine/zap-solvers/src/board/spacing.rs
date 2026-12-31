//! The distances of a board for the router that works by hand ([`crate::route::interactive`]): what tracks, routes and
//! bundles state, else the target's.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_geom::board::Board;
use zap_geom::board::apart::Prepared;
use zap_geom::board::distances::{Distances, Group};
use zap_geom::layers::FabProfile;
use zap_geom::poly::Shape;
use zap_model::{BoardLayout, Design};

use crate::board::RouteRules;
use crate::route::interactive::{BoardNets, Copper, Kind, Rules};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spacing {
    /// By the number of the net.
    nets: Vec<Nm>,
    /// The gap inside a bundle, by the numbers of the two nets, the smaller first.
    bundled: BTreeMap<(u32, u32), Nm>,
    other: Nm,
    least: Nm,
    /// Of copper from the outline and the cutouts.
    edge: Nm,
    /// Of copper from the wall of a hole without copper.
    bare_hole: Nm,
    holes: Nm,
    via_holes: Nm,
    max: Nm,
    /// What voltages ask for, and which of its groups each net is in.
    distances: Option<Arc<Distances>>,
    groups: Vec<Group>,
}

impl Spacing {
    /// `target` is what the board is made for; without one the defaults of `rules` hold everywhere.
    pub fn of(
        design: &Design,
        layout: &BoardLayout,
        nets: &BoardNets,
        rules: &RouteRules,
        target: Option<&FabProfile>,
        board: &Board,
    ) -> Spacing {
        let netlist = design.netlist();
        let number = |pin: &zap_model::Path| {
            let net = netlist.net_of(pin)?;
            nets.number(&net.name)
        };
        let all = layout.autoroutes.iter().rev().find(|r| r.net.is_none());
        let other = all.and_then(|r| r.clearance).unwrap_or(rules.clearance);
        let mut own = vec![other; nets.names.len()];
        let mut set = |net: Option<u32>, clearance: Nm| {
            if let Some(slot) = net.and_then(|n| own.get_mut(n as usize)) {
                *slot = clearance;
            }
        };
        for route in &layout.autoroutes {
            if let (Some(net), Some(clearance)) = (&route.net, route.clearance) {
                set(number(net), clearance);
            }
        }
        for track in &layout.tracks {
            if let Some(clearance) = track.clearance {
                set(track.on_net().find_map(number), clearance);
            }
        }
        let mut bundled = BTreeMap::new();
        for bundle in &layout.bundles {
            let of = |path: &zap_model::Path| layout.tracks.iter().find(|t| t.path == *path);
            let members: Vec<u32> = bundle
                .members
                .iter()
                .filter_map(|m| of(m)?.pins().find_map(number))
                .collect();
            for (i, a) in members.iter().enumerate() {
                for b in &members[i + 1..] {
                    bundled.insert((*a.min(b), *a.max(b)), bundle.spacing);
                }
            }
        }
        let least = target.map_or(Nm::ZERO, |t| t.min_clearance);
        let edge = rules.edge;
        let bare_hole = rules.bare_hole;
        let holes = target.map_or(Nm::ZERO, |t| t.min_hole_to_hole);
        let via_holes = target.map_or(Nm::ZERO, |t| t.min_via_hole_to_hole);
        let distances = board.distances.clone();
        let groups = distances.as_ref().map_or_else(Vec::new, |d| {
            nets.names.iter().map(|n| d.group(Some(n))).collect()
        });
        let apart = distances.as_ref().map_or(Nm::ZERO, |d| d.widest());
        let max = own
            .iter()
            .chain(bundled.values())
            .chain([&other, &least, &edge, &bare_hole, &holes, &via_holes, &apart])
            .copied()
            .max()
            .unwrap_or(other);
        Spacing {
            nets: own,
            bundled,
            other,
            least,
            edge,
            bare_hole,
            holes,
            via_holes,
            distances,
            groups,
            max,
        }
    }

    /// What voltages ask between two pieces of copper on `layer`.
    fn apart(&self, a: &Copper, b: &Copper, layer: usize) -> Nm {
        let group = |c: &Copper| self.groups.get(c.net? as usize).copied();
        let (Some(distances), Some(own), Some(other)) = (&self.distances, group(a), group(b)) else {
            return Nm::ZERO;
        };
        if a.net == b.net {
            return Nm::ZERO;
        }
        let is_pad = a.kind == Kind::Pad || b.kind == Kind::Pad;
        let asked = distances.from_track(own, other, distances.is_inner(layer), is_pad);
        if asked.surface <= asked.straight {
            return asked.straight;
        }
        // Behind a slot the way around it counts. The boxes are larger than the copper, so no way is longer than it is.
        let (low, high) = (
            Point2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
            Point2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
        );
        let behind = distances
            .surface(asked.groove)
            .filter(|s| !s.is_whole(low, high))
            .is_some_and(|s| {
                let area = |c: &Copper| Shape::rect(c.min, c.max).ok().filter(|s| !s.is_empty());
                let (Some(x), Some(y)) = (area(a), area(b)) else {
                    return false;
                };
                let (x, y) = (Prepared::new(&x), Prepared::new(&y));
                x.closest(&y, asked.surface.0).is_some() && s.way(&x, &y, asked.surface.0).is_none()
            });
        if behind { asked.straight } else { asked.surface }
    }
    /// What a net keeps from everything that asks for less.
    pub fn of_net(&self, net: Option<u32>) -> Nm {
        let own = net.and_then(|n| self.nets.get(n as usize)).copied();
        own.unwrap_or(self.other).max(self.least)
    }
}

impl Rules for Spacing {
    fn clearance(&self, a: &Copper, b: &Copper, layer: usize) -> Nm {
        for edge in [a, b] {
            if edge.kind == Kind::Edge {
                return self.edge;
            }
        }
        if let (Some(x), Some(y)) = (a.net, b.net)
            && let Some(gap) = self.bundled.get(&(x.min(y), x.max(y)))
            && matches!(b.kind, Kind::Track | Kind::Via)
        {
            return (*gap).max(self.least);
        }
        let own = match b.kind {
            Kind::Track | Kind::Via => self.of_net(a.net).max(self.of_net(b.net)),
            Kind::Hole => self.of_net(a.net).max(self.bare_hole),
            _ => self.of_net(a.net),
        };
        own.max(self.apart(a, b, layer))
    }

    fn max_clearance(&self) -> Nm {
        self.max
    }

    fn hole_to_hole(&self, a: &Copper, b: &Copper) -> Nm {
        let vias = a.kind == Kind::Via && b.kind == Kind::Via && a.net.is_some() && a.net == b.net;
        if vias { self.via_holes } else { self.holes }
    }
}
