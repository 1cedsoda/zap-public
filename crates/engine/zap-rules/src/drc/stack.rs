//! The rules of the stackup over a finished board: what `zap_geom::stack` says about its vias, regions and bends, as
//! places on the board ([`Measure::Stack`]).

use std::collections::BTreeMap;

use zap_base::diag::Code;
use zap_base::num::{Nm, Point2};
use zap_geom::board::Board;
use zap_geom::board::measure::{Item, Owner, Said, Spot, StackRule};
use zap_geom::poly::Rect;
use zap_geom::stack::{BoardStack, Named, PlacedVia, StackFab, StackKind, ViaKind, check_vias, codes};

use super::elements::{Copper, Elements};
use super::index::Grid;
use super::measure::{CELL, dot, item, spot};

/// In a wider pad (the exposed pad of a package) open vias are usual: they lead heat away, and the paste is printed
/// around them.
pub(super) const SMALL_PAD: Nm = Nm(1_000_000);

fn rule(code: Code) -> Option<StackRule> {
    Some(match code {
        codes::VIA_KIND => StackRule::ViaKind,
        codes::VIA_SPAN => StackRule::ViaSpan,
        codes::VIA_DRILL => StackRule::ViaDrill,
        codes::VIA_RING => StackRule::ViaRing,
        codes::VIA_ASPECT => StackRule::ViaAspect,
        codes::VIA_IN_PAD => StackRule::ViaInPad,
        codes::VIA_BACKDRILL => StackRule::ViaBackdrill,
        codes::VIA_STACKING => StackRule::ViaStacking,
        codes::VIA_SPACING => StackRule::ViaSpacing,
        codes::LAYER_REGION => StackRule::LayerRegion,
        codes::BEND_RADIUS => StackRule::BendRadius,
        codes::BEND_KEEPOUT => StackRule::BendKeepout,
        codes::FAB_STACKUP => StackRule::Stackup,
        codes::FAB_STIFFENER => StackRule::Stiffener,
        _ => return None,
    })
}

/// What the board is checked for, by the names under which `zap_geom::stack` reports it.
struct Subjects {
    by_name: BTreeMap<String, (Item, Option<Rect>, Option<usize>)>,
}

impl Subjects {
    fn add(&mut self, name: String, item: Item, at: Option<Rect>, layer: Option<usize>) -> String {
        self.by_name.insert(name.clone(), (item, at, layer));
        name
    }

    /// `text` with the names of vias as places.
    fn told(&self, text: &str) -> String {
        let mut out = text.to_owned();
        let quoted: Vec<&str> = text.split('`').skip(1).step_by(2).collect();
        for name in quoted.into_iter().filter(|n| n.starts_with('#')) {
            if let Some((_, Some(at), _)) = self.by_name.get(name) {
                let mm = |n: Nm| n.0 as f64 / 1e6;
                let place = format!("the via at ({} mm, {} mm)", mm(at.min.x), mm(at.min.y));
                out = out.replace(&format!("`{name}`"), &place);
            }
        }
        out
    }
}

/// Every place where the board breaks a rule of its stackup or of the process `fab`.
pub(super) fn faults(e: &Elements, board: &Board, fab: Option<&StackFab>) -> Vec<(StackRule, Spot)> {
    let mut subjects = Subjects {
        by_name: BTreeMap::new(),
    };
    let stack = board.stack();
    let stated = !board.regions.regions.is_empty();
    let vias = vias(e, board, &mut subjects);
    let mut found = Vec::new();
    if stated {
        regions(board, &stack, &mut subjects);
        let copper = copper(e, board, &mut subjects);
        let (pads, other): (Vec<_>, Vec<_>) = copper.into_iter().partition(|(pad, _)| *pad);
        let named = |all: Vec<(bool, Named)>| all.into_iter().map(|(_, n)| n).collect::<Vec<_>>();
        // A shape beyond the range of the polygon kernel is off the board, which has a rule of its own.
        let read = stack.check(None).unwrap_or_default();
        let limits = stack.check(fab).unwrap_or_default();
        // What no fab could make is reported where the layout is read.
        found.extend(limits.into_iter().filter(|d| !read.contains(d)));
        found.extend(stack.check_vias(fab, &vias).unwrap_or_default());
        found.extend(stack.check_pads(fab, &named(pads)).unwrap_or_default());
        found.extend(stack.check_copper(&named(other)));
    } else if let Some(region) = stack.regions.first() {
        found.extend(check_vias(&region.stack, fab, &vias));
    }
    let mut out = Vec::new();
    for finding in found {
        let Some(rule) = rule(finding.code) else { continue };
        // Without limits of a process the holes are the business of the profile.
        if fab.is_none() && rule == StackRule::ViaSpacing {
            continue;
        }
        let text = subjects.told(&finding.message);
        let limit = finding.hints.first().cloned();
        if let Some(name) = finding.path.as_deref() {
            out.extend(subjects.spot(name, text, limit).map(|s| (rule, s)));
        }
    }
    if fab.is_none() {
        out.extend(standard_only(&stack, &vias, &subjects));
    }
    out
}

impl Subjects {
    fn spot(&self, name: &str, detail: String, limit: Option<String>) -> Option<Spot> {
        let (item, at, layer) = self.by_name.get(name)?;
        Some(Spot {
            measured: false,
            said: Some(Said { detail, limit }),
            ..spot(vec![item.clone()], *at, *layer, Nm::ZERO, Nm::ZERO)
        })
    }
}

/// What a fab of standard boards does not make: vias that are not through, and flexible parts.
fn standard_only(stack: &BoardStack, vias: &[PlacedVia], subjects: &Subjects) -> Vec<(StackRule, Spot)> {
    let mut out = Vec::new();
    for via in vias.iter().filter(|v| v.style.kind != ViaKind::Through) {
        let detail = format!(
            "the fab makes through vias only, this one is {}",
            via.style.kind.name()
        );
        out.extend(
            subjects
                .spot(&via.name, detail, None)
                .map(|s| (StackRule::ViaSpan, s)),
        );
    }
    for region in stack.regions.iter().filter(|r| r.stack.kind == StackKind::Flex) {
        let detail = "the fab makes no flexible boards".to_owned();
        let spot = subjects.spot(&region.name, detail, None);
        out.extend(spot.map(|s| (StackRule::Stackup, s)));
    }
    out
}

fn vias(e: &Elements, board: &Board, subjects: &mut Subjects) -> Vec<PlacedVia> {
    let small = |r: &Rect| Nm((r.max.x.0 - r.min.x.0).min(r.max.y.0 - r.min.y.0)) <= SMALL_PAD;
    let of_pad = |c: &&Copper| matches!(c.owner, Owner::Pad { .. }) && c.layers.len() == 1 && small(&c.bbox);
    let pads: Vec<&Copper> = e.copper.iter().filter(of_pad).collect();
    let boxes: Vec<Rect> = pads.iter().map(|c| c.bbox).collect();
    let grid = Grid::new(&boxes, Nm(1), CELL);
    let in_pad = |at: Point2, layers: [usize; 2]| {
        let mut near = grid.near(&Rect { min: at, max: at }).into_iter().map(|i| pads[i]);
        near.any(|c| c.layers.iter().all(|l| layers.contains(l)) && c.shape.contains(at))
    };
    let mut out = Vec::new();
    for (index, via) in board.vias.iter().enumerate() {
        // One that joins nothing or has no ring is a fault of its own (`drc.via`).
        if via.from >= via.to || via.drill >= via.diameter {
            continue;
        }
        let Some(mut style) = via.style(board) else {
            continue;
        };
        style.in_pad = in_pad(via.at, [via.from, via.to]);
        let of = item(board, &Owner::Via { index }, via.net.as_ref());
        let name = subjects.add(format!("#{index}"), of, Some(dot(via.at)), None);
        out.push(PlacedVia {
            name,
            net: via.net.clone(),
            at: via.at,
            style,
        });
    }
    out
}

/// The pads and the other copper, each on one layer.
fn copper(e: &Elements, board: &Board, subjects: &mut Subjects) -> Vec<(bool, Named)> {
    let mut out = Vec::new();
    for (i, c) in e.copper.iter().enumerate() {
        if matches!(c.owner, Owner::Via { .. }) {
            continue;
        }
        for layer in &c.layers {
            let Some(position) = board.stackup.copper_position(*layer) else {
                continue;
            };
            let of = item(board, &c.owner, c.net.as_ref());
            let name = subjects.add(format!("copper {i} {layer}"), of, Some(c.bbox), Some(*layer));
            let named = Named {
                name,
                layer: position,
                shape: c.shape.clone(),
            };
            out.push((matches!(c.owner, Owner::Pad { .. }), named));
        }
    }
    out
}

fn regions(board: &Board, stack: &BoardStack, subjects: &mut Subjects) {
    for (index, region) in stack.regions.iter().enumerate() {
        let of = item(board, &Owner::Region { index }, None);
        let at = region.area.bbox();

        subjects.add(region.name.clone(), of, at, None);
    }
    for (index, bend) in stack.bends.iter().enumerate() {
        let of = item(board, &Owner::Bend { index }, None);
        let (a, b) = (bend.from, bend.to);
        let at = Rect {
            min: Point2::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point2::new(a.x.max(b.x), a.y.max(b.y)),
        };
        subjects.add(bend.name.clone(), of, Some(at), None);
    }
}
