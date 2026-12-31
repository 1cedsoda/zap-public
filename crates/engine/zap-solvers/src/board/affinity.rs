//! Affinities as objectives of the placement solver.

use zap_geom::board::Footprints;
use zap_geom::board::affinity::attractions;
use zap_model::{Affinity, AffinityEnd, AffinityKind, Design, NodeKind, Path, PlaceAnchor};

use crate::board::{PlaceOptions, SoftTerm};

/// Placement options whose soft objectives are the design's distance affinities that prefer lower
/// values (the default): each pin on one end pulls the other end's part, or pin, toward it, ranked
/// below every placement constraint ([`crate::board::solve_layout`]). A group pulls its parts together,
/// a loop its pins, and `apart` pushes. Other preferences are left to the measurement
/// ([`zap_geom::board::affinity::evaluate`]); so are ends without a pad.
pub fn place_options(design: &Design, affinities: &[Affinity], footprints: &Footprints) -> PlaceOptions {
    let mut options = PlaceOptions {
        soft: attractions(design, affinities, footprints)
            .into_iter()
            .map(|(a, b)| SoftTerm::Attract { a, b, weight: 1 })
            .collect(),
        ..PlaceOptions::default()
    };
    for affinity in affinities {
        match &affinity.kind {
            AffinityKind::Distance { a, b } if affinity.keeps_apart() => {
                let (a, b) = (representatives(design, a), representatives(design, b));
                // Each part of one end against one of the other: a push does not need every pair.
                for (i, from) in a.iter().enumerate() {
                    if let Some(to) = b
                        .get(i % b.len().max(1))
                        .filter(|b| b.instance() != from.instance())
                    {
                        options.repel.push((from.clone(), to.clone()));
                    }
                }
            }
            AffinityKind::Distance { .. } => {}
            AffinityKind::Loop { pins } => {
                let pins: Vec<PlaceAnchor> = pins.iter().filter_map(|p| pin(design, p)).collect();
                let Some(first) = pins.first().map(|p| p.instance().clone()) else {
                    continue;
                };
                for (a, b) in pins.iter().zip(pins.iter().cycle().skip(1)) {
                    if a.instance() == b.instance() {
                        continue;
                    }
                    // The loop is stated for its first part, which comes.
                    let (a, b) = if *b.instance() == first { (b, a) } else { (a, b) };
                    options.gather.push((a.clone(), b.clone()));
                }
            }
            AffinityKind::Hull { of } => {
                let parts: Vec<Path> = of.iter().flat_map(|p| parts_below(design, p)).collect();
                if let Some((first, rest)) = parts.split_first() {
                    let center = |p: &Path| PlaceAnchor::Center(p.clone());
                    options
                        .gather
                        .extend(rest.iter().map(|p| (center(p), center(first))));
                }
            }
        }
    }
    options
}

fn parts_below(design: &Design, path: &Path) -> Vec<Path> {
    let inside = design.instances().range(path.clone()..);
    let inside = inside.take_while(|(p, _)| p.starts_with(path)).map(|(p, _)| p);
    inside.filter(|p| design.is_on_board(p)).cloned().collect()
}

fn pin(design: &Design, pin: &Path) -> Option<PlaceAnchor> {
    let node = design.nodes().get(pin).filter(|n| n.kind == NodeKind::Pin)?;
    Some(PlaceAnchor::Pin {
        part: node.scope.clone(),
        pin: pin.clone(),
    })
}

fn representatives(design: &Design, end: &AffinityEnd) -> Vec<PlaceAnchor> {
    match end {
        AffinityEnd::Part(p) => parts_below(design, p)
            .into_iter()
            .map(PlaceAnchor::Center)
            .collect(),
        AffinityEnd::Pins(pins) => pins.iter().filter_map(|p| pin(design, p)).collect(),
    }
}
