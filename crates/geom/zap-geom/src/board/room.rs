//! Rooms (spec section 12.5): the parts of a module lie in its room, and those of nobody else. A room is a rule about
//! places, not copper.

use std::collections::BTreeSet;

use zap_base::diag::Diagnostic;
use zap_base::num::{Nm, Point2};
use zap_model::{BoardLayout, Design, Path, RoomSpec};

use super::footprint::Footprints;
use super::relation::{About, Judge, Lying, ROUNDING, is_known};
use super::{Board, Placements, codes};
use crate::layers::Side;
use crate::poly::{Join, Shape};

/// Names as many parts as somebody reads.
const NAMED: usize = 3;

/// The area of a room on the board, and the sides it has parts on. Empty while nothing places them.
pub fn region(judge: &Judge<'_>, room: &RoomSpec) -> (Shape, BTreeSet<Side>) {
    let sides = judge.below(&room.subject).iter().map(|p| p.side).collect();
    (judge.region(&room.shape, &room.instance), sides)
}

/// The room of a module as a view shows it, in board coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// Its index in the layout.
    pub index: usize,
    /// Whose room it is.
    pub name: String,
    pub rings: Vec<Vec<Point2>>,
    /// The upper left corner of the name: below the area, as designators stand above their parts.
    pub at: Point2,
    /// The height of the name.
    pub height: Nm,
}

/// The rooms of `layout` that have an area on `board`; one that follows from parts has none while nothing places them.
pub fn draw(design: &Design, layout: &BoardLayout, board: &Board, footprints: &Footprints) -> Vec<Drawn> {
    if layout.rooms.is_empty() {
        return Vec::new();
    }
    let judge = Judge::new(design, footprints, &board.placements);
    let height = super::dimension::text_height(board);
    let rooms = layout.rooms.iter().enumerate();
    rooms
        .filter_map(|(index, room)| {
            let (area, _) = region(&judge, room);
            let polygons = area.polygons().iter();
            let rings = polygons.flat_map(|p| std::iter::once(p.outer()).chain(p.holes()));
            let rings: Vec<Vec<Point2>> = rings.map(|r| r.points().to_vec()).collect();
            let corners = || rings.iter().flatten();
            let (left, low) = (corners().map(|p| p.x).min()?, corners().map(|p| p.y).min()?);
            Some(Drawn {
                index,
                name: room.subject.to_string(),
                at: Point2::new(left, Nm(low.0.saturating_sub(height.0 / 3))),
                rings,
                height,
            })
        })
        .collect()
}

/// `layout.room` for each room that a part breaks: at the room, with the parts that do.
pub fn findings(
    design: &Design,
    layout: &BoardLayout,
    (placements, footprints): (&Placements, &Footprints),
    stated: &Placements,
    about: About,
) -> Vec<Diagnostic> {
    let judge = Judge::new(design, footprints, placements);
    let mut out = Vec::new();
    for room in &layout.rooms {
        let (area, sides) = region(&judge, room);
        // What rounding moves over the edge is on it.
        let grown = |by: i64| area.offset(Nm(by), Join::Bevel, Nm(ROUNDING)).ok();
        let (Some(inner), Some(outer)) = (grown(-ROUNDING), grown(ROUNDING)) else {
            continue;
        };
        if area.is_empty() {
            continue;
        }
        let follows = room.shape.follows().iter();
        let area_is_known = follows.clone().all(|p| is_known(design, p, stated));
        let (mut away, mut strange): (Vec<&Path>, Vec<&Path>) = Default::default();
        for path in design.instances().keys().filter(|p| design.is_on_board(p)) {
            let is_stated = area_is_known && stated.world(path).is_some();
            if is_stated != (about == About::Stated) {
                continue;
            }
            let Some(part) = judge.part(path) else { continue };
            let Some(body) = courtyard(&part) else { continue };
            if path.starts_with(&room.subject) {
                if !body.difference(&outer).is_empty() {
                    away.push(path);
                }
            } else if sides.contains(&part.side) && !body.intersection(&inner).is_empty() {
                strange.push(path);
            }
        }
        for (parts, what) in [(away, "outside the room of"), (strange, "in the room of")] {
            let Some(first) = parts.first() else { continue };
            let mut names: Vec<String> = parts.iter().take(NAMED).map(|p| format!("`{p}`")).collect();
            if parts.len() > NAMED {
                names.push(format!("{} more", parts.len() - NAMED));
            }
            let verb = if parts.len() == 1 { "lies" } else { "lie" };
            let message = format!("{} {verb} {what} `{}`", names.join(", "), room.subject);
            out.push(Diagnostic::error(codes::ROOM, room.span, message).with_path(first.to_string()));
        }
    }
    out
}

fn courtyard(part: &Lying) -> Option<Shape> {
    Shape::from_contours(std::slice::from_ref(&part.courtyard)).ok()
}
