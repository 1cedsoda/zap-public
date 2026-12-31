//! Fan-out of zone nets: a via right next to a surface pad of a net that pours on another layer, joined to
//! the pad by a short stub, so the pour on the far layer reaches the pad through one via instead of a
//! routed link (which may take two vias and space other links need).

use crate::route::{Obstacle, Piece, Route, RouteVia, Shape, ViaChoice, point_in_polygon};
use zap_base::num::{Nm, Point2};
use zap_model::ViaKind;

use super::{Ctx, FAN, Mode, VIA_PAD_GAP_FANOUT};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::layers::Stackup;

use zap_geom::board::joins::Terminal;
use zap_geom::poly::Shape as Area;

/// How far from its pad's centre a fan-out via may go, in grid steps of [`STEP`].
const REACH: i64 = 24;
/// How far a stub may run from a pad to another pad of its net (from the edge of a fine-pitch row to the
/// exposed pad in its middle).
const JOIN_REACH: Nm = Nm(2_500_000);
/// The grid the candidate positions lie on.
const STEP: i64 = 50_000;

/// What one fan-out needs to know about its net.
pub(super) struct FanNet<'a> {
    pub net: std::borrow::Cow<'a, str>,
    /// The stackup indices of the layers the net pours on, with the clearance of the zone there.
    pub zones: Vec<(usize, Nm)>,
    pub width: Nm,
    pub clearance: Nm,
    /// The kinds of via that may reach them.
    pub vias: Vec<ViaKind>,
}

/// The point of the segment `a b` nearest to `p` (rounded to the nanometre).
fn nearest_on_segment(p: Point2, a: Point2, b: Point2) -> Point2 {
    let (abx, aby) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let len = abx * abx + aby * aby;
    if len == 0 {
        return a;
    }
    let t = (i128::from(p.x.0 - a.x.0) * abx + i128::from(p.y.0 - a.y.0) * aby).clamp(0, len);
    let at = |v: i64, d: i128| Nm(v + i64::try_from(d * t / len).unwrap_or(0));
    Point2::new(at(a.x.0, abx), at(a.y.0, aby))
}

impl FanNet<'_> {
    /// What is asked of the fan-out of the pad at `center`, as a hash.
    pub(super) fn asked(&self, center: Point2, stackup: &Stackup) -> String {
        let zones: Vec<(Option<&str>, Nm)> = self
            .zones
            .iter()
            .map(|(l, clearance)| (stackup.layer(*l).map(|l| l.name.as_str()), *clearance))
            .collect();
        let mut all = Fingerprint::new();
        // A choice between the common via and none reads as it did before there were others, so pinned fan-outs keep.
        let vias = match self.vias.as_slice() {
            [] => "false".to_owned(),
            [ViaKind::Through] => "true".to_owned(),
            kinds => format!("{kinds:?}"),
        };
        all.debug(&(center, zones, self.width, self.clearance, format_args!("{vias}")));
        format!("{:016x}", all.finish() >> 64)
    }
}
/// Between the centres of two vias in an exposed pad: what the makers of such parts recommend, enough for the heat and
/// little enough that the solder does not run off.
const THERMAL_PITCH: Nm = Nm(1_200_000);

/// The places of a grid around the middle of a pad, along its sides, where a via lies in it whole.
fn grid_in(pad: &super::PadEnd, diameter: Nm, drill: Nm) -> Vec<Point2> {
    let [a, b, ..] = pad.outline[..] else {
        return Vec::new();
    };
    // The longest side says how the pad is turned; a corner may be cut off or round.
    let ring = &pad.outline;
    let sides = (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()]));
    let length = |(p, q): &(Point2, Point2)| {
        let (dx, dy) = (i128::from(q.x.0 - p.x.0), i128::from(q.y.0 - p.y.0));
        dx * dx + dy * dy
    };
    let (p, q) = sides.max_by_key(length).unwrap_or((a, b));
    let (dx, dy) = ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
    let len = zap_base::num::math::hypot(dx, dy);
    if len <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let reach = |x: f64, y: f64| {
        let along =
            |r: &Point2| ((r.x.0 - pad.center.x.0) as f64 * x + (r.y.0 - pad.center.y.0) as f64 * y).abs();
        ring.iter().map(along).fold(0.0, f64::max)
    };
    let pitch = THERMAL_PITCH.0.max(drill.0.saturating_add(super::VIA_HOLE_GAP.0)) as f64;
    let steps = |half: f64| ((2.0 * half - diameter.0 as f64) / pitch).floor().max(0.0);
    let offsets = |half: f64| {
        let n = steps(half);
        std::iter::successors(Some(0.0), move |i| (i + 1.0 <= n).then_some(i + 1.0))
            .map(move |i| (i - n / 2.0) * pitch)
    };
    let whole = Shape::Polygon(ring.clone());
    let mut out = Vec::new();
    for v in offsets(reach(-uy, ux)) {
        for u in offsets(reach(ux, uy)) {
            let on = |c: Nm, d: f64| zap_base::num::round::round_f64_to_i64(d).map(|d| Nm(c.0 + d));
            let at = on(pad.center.x, u * ux - v * uy).zip(on(pad.center.y, u * uy + v * ux));
            let Some(at) = at.map(|(x, y)| Point2::new(x, y)) else {
                continue;
            };
            let inside = (0..ring.len()).all(|i| {
                let near = nearest_on_segment(at, ring[i], ring[(i + 1) % ring.len()]);
                length(&(at, near)) >= i128::from(diameter.0 / 2).pow(2)
            });
            if inside && whole.within(at, Nm::ZERO) {
                out.push(at);
            }
        }
    }
    out
}
impl Ctx<'_, '_> {
    /// What a fan-out needs to know about `net`.
    pub(super) fn fan_net(&self, layout: &zap_model::BoardLayout, net: &str) -> FanNet<'static> {
        let zones = layout
            .zones
            .iter()
            .filter(|z| self.netlist.net_of(&z.net).is_some_and(|n| n.name == *net))
            .filter_map(|z| {
                let layer = self.board.layer_of(&z.layer, |_| true)?;
                Some((layer, z.clearance))
            })
            .collect();
        let spec = self.autoroute_spec(layout, net).map(|(_, s)| s);
        FanNet {
            net: net.to_owned().into(),
            zones,
            width: spec.and_then(|s| s.width).unwrap_or(self.rules.width),
            clearance: spec.and_then(|s| s.clearance).unwrap_or(self.rules.clearance),
            vias: spec.map_or_else(|| vec![ViaKind::Through], |s| s.vias.clone()),
        }
    }

    /// Whether the pass may give `pin` a fan-out.
    pub(super) fn may_fan_out(&self, pin: &Terminal) -> bool {
        match self.keep.as_ref().map(|k| &k.mode) {
            None => true,
            Some(Mode::Solve { bounds, .. }) => bounds.allows(&format!("{FAN}{pin}")),
            Some(Mode::Lay | Mode::Check) => false,
        }
    }

    /// Pins the fan-out of `pin`, which was just laid: the last track, and the last via if it ends there.
    pub(super) fn keep_fan(&mut self, fan: &FanNet<'_>, pin: &Terminal) {
        let Some(CopperItem {
            layer,
            geometry: CopperGeometry::Track { points, width },
            ..
        }) = self.out.copper.last().cloned()
        else {
            return;
        };
        let Some(asked) = self
            .ends
            .get(pin)
            .map(|p| fan.asked(p.center, &self.board.stackup))
        else {
            return;
        };
        let via = self
            .out
            .vias
            .last()
            .filter(|v| points.last() == Some(&v.at))
            .cloned();
        let mut pieces = vec![Piece {
            layer,
            widths: vec![width; points.len().saturating_sub(1)],
            points,
        }];
        let mut vias = Vec::new();
        if let Some(via) = via {
            let far = if via.from == layer { via.to } else { via.from };
            vias.push(RouteVia {
                at: via.at,
                from: layer,
                to: far,
            });
            pieces.push(Piece {
                layer: far,
                points: vec![via.at],
                widths: Vec::new(),
            });
        }
        let route = Ok(Route { pieces, vias, width });
        let name = format!("{FAN}{pin}");
        self.keeping(|keep, place| keep.put(&name, asked, &route, place.stackup));
    }
    /// Joins the pad of `pin` straight to the nearest pad of its net on the same layer that is not one of
    /// `group`'s (a pin among fine-pitch pins tied to the exposed pad beside it), by a stub that keeps its
    /// clearance from other nets' copper; `false` when there is none within reach.
    pub(super) fn join_pin(&mut self, fan: &FanNet<'_>, pin: &Terminal, group: &[Point2]) -> bool {
        let Some(pad) = self.ends.get(pin).cloned() else {
            return false;
        };
        let [pad_layer] = pad.layers[..] else {
            return false;
        };
        let center = pad.center;
        let reach = i128::from(JOIN_REACH.0);
        let d2 = |p: Point2| {
            let (dx, dy) = (i128::from(p.x.0 - center.x.0), i128::from(p.y.0 - center.y.0));
            dx * dx + dy * dy
        };
        let mut candidates: Vec<(i128, Point2)> = Vec::new();
        for o in self
            .obstacles
            .iter()
            .filter(|o| o.pad && o.layer == pad_layer && o.net.as_deref() == Some(&*fan.net))
        {
            let Shape::Polygon(ring) = &o.shape else { continue };
            if ring.is_empty() || group.iter().any(|c| point_in_polygon(*c, ring)) {
                continue;
            }
            // The stub ends on the nearest point of the pad's boundary (its round end reaches into the pad).
            let nearest = (0..ring.len())
                .map(|i| nearest_on_segment(center, ring[i], ring[(i + 1) % ring.len()]))
                .min_by_key(|q| (d2(*q), q.x.0, q.y.0));
            if let Some(q) = nearest.filter(|q| d2(*q) <= reach * reach) {
                candidates.push((d2(q), q));
            }
        }
        candidates.sort_by_key(|(d, p)| (*d, p.x.0, p.y.0));
        for width in [fan.width, Nm(fan.width.0.min(super::NECK_WIDTH.0))] {
            let edge = self.edge();
            let to_edge = Nm(width.0 / 2 + edge.clearance.0);
            let found = candidates.iter().map(|c| c.1).find(|&to| {
                edge.allows(center, to, to_edge)
                    && self.obstacles.iter().filter(|o| o.stops_tracks()).all(|o| {
                        o.layer != pad_layer
                            || o.net.as_deref() == Some(&*fan.net)
                            || !o.shape.segment_within(
                                center,
                                to,
                                Nm(width.0 / 2 + self.gap(Some(&fan.net), fan.clearance, o).0),
                            )
                    })
            });
            if let Some(to) = found {
                let net = fan.net.to_string();
                self.lay(Some(&net), pad_layer, vec![center, to], width);
                return true;
            }
        }
        false
    }

    /// Puts a via next to the pad of `pin` (a pad on one layer) that lands on one of `pours`, pieces of the net on other
    /// layers, and the stub from the pad's centre to it; `false` when no place nearby is free. An area the zone covers may
    /// be cut off from the rest of it, so only the poured piece says what a via reaches.
    pub(super) fn fan_out_pin(&mut self, fan: &FanNet<'_>, pin: &Terminal, pours: &[(usize, Area)]) -> bool {
        let Some(pad) = self.ends.get(pin).cloned() else {
            return false;
        };
        let [pad_layer] = pad.layers[..] else {
            return false;
        };
        let far: Vec<(usize, Nm)> = fan
            .zones
            .iter()
            .copied()
            .filter(|(l, _)| *l != pad_layer)
            .collect();
        if far.is_empty() {
            return false;
        }
        let center = pad.center;
        let reaching = far
            .iter()
            .filter_map(|(l, _)| self.menu.smallest(center, pad_layer, *l, &fan.vias));
        let Some((_, via)) = reaching.min_by_key(|(_, v)| v.to - v.from) else {
            return false;
        };
        let via_r = via.diameter.0 / 2;
        let spacing = via.drill.0.saturating_add(super::VIA_HOLE_GAP.0);
        let apart = self.board.distances.as_ref().map_or(Nm::ZERO, |d| d.widest());
        let reach = REACH * STEP + via_r + fan.clearance.max(apart).0 + fan.width.0;
        let near = |o: &Obstacle| {
            o.shape.bounds(Nm(reach)).is_some_and(|(lo, hi)| {
                lo.x <= center.x && center.x <= hi.x && lo.y <= center.y && center.y <= hi.y
            })
        };
        let nearby: Vec<&Obstacle> = self.obstacles.iter().filter(|o| near(o)).collect();
        let other = |o: &Obstacle| o.net.as_deref() != Some(&*fan.net);
        let mut offsets: Vec<(i64, i64)> = Vec::new();
        for dj in -REACH..=REACH {
            for di in -REACH..=REACH {
                if di * di + dj * dj <= REACH * REACH && (di, dj) != (0, 0) {
                    offsets.push((di, dj));
                }
            }
        }
        offsets.sort_by_key(|&(di, dj)| (di * di + dj * dj, dj, di));
        let vias: Vec<Point2> = self
            .board
            .vias
            .iter()
            .chain(&self.out.vias)
            .map(|v| v.at)
            .collect();
        let edge = self.edge();
        let keep = edge.clearance.0;
        let spot = offsets.into_iter().find_map(|(di, dj)| {
            let p = Point2::new(Nm(center.x.0 + di * STEP), Nm(center.y.0 + dj * STEP));
            let ok = edge.allows(p, p, Nm(via_r + keep))
                && edge.allows(center, p, Nm(fan.width.0 / 2))
                && self.menu.at(p).any(|(_, here)| *here == via)
                && pours.iter().any(|(l, piece)| {
                    *l != pad_layer && (via.from..=via.to).contains(l) && piece.contains(p)
                })
                && vias.iter().all(|v| {
                    let (dx, dy) = (i128::from(v.x.0 - p.x.0), i128::from(v.y.0 - p.y.0));
                    dx * dx + dy * dy >= i128::from(spacing) * i128::from(spacing)
                })
                && nearby.iter().all(|o| {
                    if !o.vias_only && !(via.from..=via.to).contains(&o.layer) {
                        return true;
                    }
                    // No via on or next to any pad, its own included; other nets' copper keeps its
                    // clearance on every layer, and the stub's on the pad's layer.
                    if o.pad && o.shape.within(p, Nm(via_r + VIA_PAD_GAP_FANOUT.0)) {
                        return false;
                    }
                    if o.vias_only {
                        return !o.shape.within(p, Nm(via_r));
                    }
                    if !other(o) {
                        return true;
                    }
                    let own = self.gap(Some(&fan.net), fan.clearance, o);
                    let gap = far
                        .iter()
                        .find(|(l, _)| *l == o.layer)
                        .map_or(own, |(_, c)| own.max(*c));
                    !o.shape.within(p, Nm(via_r + gap.0))
                        && (o.layer != pad_layer
                            || !o.shape.segment_within(center, p, Nm(fan.width.0 / 2 + own.0)))
                });
            ok.then_some(p)
        });
        let Some(p) = spot else {
            return false;
        };
        let net = fan.net.to_string();
        self.lay(Some(&net), pad_layer, vec![center, p], fan.width);
        self.lay_via(Some(&net), p, &via);
        true
    }

    /// Vias through the exposed pads whose net pours on another layer, in a grid as far as nothing is in the way: such a pad
    /// is the ground of its part and its way for the heat, and no via fits beside it. They are made from the parts and the
    /// stated copper on every build like a pour, so nothing about them is pinned; what is routed keeps clear of them.
    /// `stated` are the vias of the tracks, which are laid later.
    pub(super) fn thermal_vias(&mut self, layout: &zap_model::BoardLayout, stated: &[Point2]) {
        if !self.fan_out || layout.autoroutes.is_empty() {
            return;
        }
        let zoned = self.zone_nets(layout);
        let exposed: Vec<(Terminal, super::PadEnd)> = self
            .ends
            .iter()
            .filter(|(_, pad)| pad.exposed)
            .map(|(end, pad)| (end.clone(), pad.clone()))
            .collect();
        for (end, pad) in exposed {
            let net = self.netlist.net_of(&end.pin).map(|n| n.name.clone());
            let (Some(net), [pad_layer]) = (net.filter(|n| zoned.contains(n)), &pad.layers[..]) else {
                continue;
            };
            let fan = self.fan_net(layout, &net);
            let far = fan.zones.iter().filter(|(l, _)| l != pad_layer);
            let reaching = far.filter_map(|(l, _)| self.menu.smallest(pad.center, *pad_layer, *l, &fan.vias));
            let Some((_, via)) = reaching.min_by_key(|(_, v)| v.to - v.from) else {
                continue;
            };
            self.by = self.fan_by(layout, &net, &end);
            for at in grid_in(&pad, via.diameter, via.drill) {
                if self.takes_via(&fan, at, &via, stated) {
                    self.lay_via(Some(&net), at, &via);
                }
            }
        }
    }

    /// Whether a via of the net may stand at `at` in a pad of its own.
    fn takes_via(&self, fan: &FanNet<'_>, at: Point2, via: &ViaChoice, stated: &[Point2]) -> bool {
        let radius = via.diameter.0 / 2;
        let edge = self.edge();
        let spacing = i128::from(via.drill.0.saturating_add(super::VIA_HOLE_GAP.0));
        let apart = |v: Point2| {
            let (dx, dy) = (i128::from(v.x.0 - at.x.0), i128::from(v.y.0 - at.y.0));
            dx * dx + dy * dy >= spacing * spacing
        };
        edge.allows(at, at, Nm(radius + edge.clearance.0))
            && self.menu.at(at).any(|(_, here)| here == via)
            && self.board.vias.iter().chain(&self.out.vias).all(|v| apart(v.at))
            && stated.iter().all(|v| apart(*v))
            && self.obstacles.iter().all(|o| {
                if o.vias_only {
                    return !o.shape.within(at, Nm(radius));
                }
                !(via.from..=via.to).contains(&o.layer)
                    || o.net.as_deref() == Some(&*fan.net)
                    || !o
                        .shape
                        .within(at, Nm(radius + self.gap(Some(&fan.net), fan.clearance, o).0))
            })
    }
}
