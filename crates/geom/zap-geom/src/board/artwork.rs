//! Shapes the design draws on the board: silkscreen, openings of the mask, copper of any form (`marking`, `copper`).

use zap_base::diag::Diagnostic;
use zap_base::num::Point2;
use zap_model::{ArtworkKind, ArtworkLayer, ArtworkSpec, Design, Path};

use super::copper::{CopperGeometry, CopperItem, LaidBy};
use super::zones::zone_layer;
use super::{Board, codes};
use crate::layers::{Side, SideKind, Target};
use crate::poly::Shape;

/// A shape on a layer that is no copper, in board coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marking {
    /// The layer of the stackup, or the drawing layer (courtyard, fab, assembly, glue), that `kind` on `side` is.
    pub target: Target,
    pub side: Side,
    pub kind: SideKind,
    /// The module that states it.
    pub instance: Path,
    /// Its index among the stated shapes of the layout.
    pub index: usize,
    pub shape: Shape,
}

/// What [`artwork`] makes of the stated shapes.
#[derive(Clone, Debug, Default)]
pub struct Artwork {
    pub markings: Vec<Marking>,
    pub copper: Vec<CopperItem>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The stated shapes on `board`, in their order. A shape of a module without a placement of its own lies as if the module
/// stood at the origin of the board, as a zone does.
pub fn artwork(specs: &[ArtworkSpec], design: &Design, board: &Board) -> Artwork {
    let mut out = Artwork::default();
    if specs.is_empty() {
        return out;
    }
    let netlist = design.netlist();
    for (index, spec) in specs.iter().enumerate() {
        let frame = board.placements.frame(&spec.instance).unwrap_or_default();
        let place = |c: &Vec<Point2>| {
            c.iter()
                .map(|p| frame.apply_point(*p))
                .collect::<Option<Vec<_>>>()
        };
        let Some(contours) = spec.contours.iter().map(place).collect::<Option<Vec<_>>>() else {
            let message = "this shape lies outside the coordinate range";
            out.diagnostics
                .push(Diagnostic::error(codes::OVERFLOW, spec.span, message));
            continue;
        };
        let shape = match Shape::from_contours(&contours) {
            Ok(shape) => shape,
            Err(error) => {
                let message = format!("this shape cannot be constructed: {error}");
                out.diagnostics
                    .push(Diagnostic::error(codes::ARTWORK_INVALID, spec.span, message));
                continue;
            }
        };
        let missing = |what: &str| {
            let message = format!("the stackup has no {what} layer for this shape");
            Diagnostic::error(codes::ARTWORK_INVALID, spec.span, message)
        };
        match &spec.layer {
            ArtworkLayer::Copper(layer) => match zone_layer(&board.stackup, layer) {
                Some(layer) => out.copper.push(CopperItem {
                    layer,
                    net: spec
                        .net
                        .as_ref()
                        .and_then(|n| netlist.net_of(n))
                        .map(|n| n.name.clone()),
                    geometry: CopperGeometry::Area(shape),
                    by: LaidBy::Artwork(index),
                }),
                None => out.diagnostics.push(missing("copper")),
            },
            ArtworkLayer::Side { kind, bottom } => {
                let kind = side_kind(*kind);
                let side = if *bottom { Side::Bottom } else { Side::Top };
                let target = match kind.physical() {
                    Some(physical) => board.stackup.outer(physical, side).map(Target::Physical),
                    None => Some(Target::Drawing(kind, side)),
                };
                match target {
                    Some(target) => out.markings.push(Marking {
                        target,
                        side,
                        kind,
                        instance: spec.instance.clone(),
                        index,
                        shape,
                    }),
                    None => out.diagnostics.push(missing(&kind.name().to_lowercase())),
                }
            }
        }
    }
    out
}

fn side_kind(kind: ArtworkKind) -> SideKind {
    match kind {
        ArtworkKind::Silk => SideKind::Silk,
        ArtworkKind::Mask => SideKind::Mask,
        ArtworkKind::Paste => SideKind::Paste,
        ArtworkKind::Courtyard => SideKind::Courtyard,
        ArtworkKind::Fab => SideKind::Fab,
        ArtworkKind::Assembly => SideKind::Assembly,
        ArtworkKind::Glue => SideKind::Glue,
    }
}
