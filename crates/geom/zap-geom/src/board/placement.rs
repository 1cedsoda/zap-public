//! Placement as constants (`docs/07-layout.typ`, "Three ways to place": free placement). The source form
//! `place(c_out, at: (12.5mm, 3mm), rot: 90deg, side: bottom)` is lowered to these values by the front end; this
//! module only holds and composes them.

use std::collections::BTreeMap;

use crate::cad::Pose;
use crate::layers::Side;
use crate::sketch::Frame;
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_model::{Path, PlaceAxis, Segment};

#[cfg(test)]
mod tests;

/// Where one instance sits in its parent's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Placement {
    /// The instance's origin in the parent frame.
    pub position: Point2,
    /// Counterclockwise, seen from the top, applied after the bottom-side mirror.
    pub rotation: Angle,
    /// `Bottom` mirrors the instance across its own y axis (seen from the top) and swaps `Near` and `Far`.
    pub side: Side,
    /// Mirrors the layout of a module about its own axis, before `side`; it stays on its side of the board and the
    /// parts in it keep their packages.
    pub mirror: Option<PlaceAxis>,
    /// Tools must not move a locked placement; the solver treats it as fixed.
    pub locked: bool,
}

impl Placement {
    /// At `position`, unrotated, on the top, not locked.
    pub fn at(position: Point2) -> Placement {
        Placement {
            position,
            rotation: Angle::ZERO,
            side: Side::Top,
            mirror: None,
            locked: false,
        }
    }

    pub fn rotated(mut self, rotation: Angle) -> Placement {
        self.rotation = rotation;
        self
    }

    pub fn on(mut self, side: Side) -> Placement {
        self.side = side;
        self
    }

    pub fn locked(mut self) -> Placement {
        self.locked = true;
        self
    }

    /// The placement a `place` statement states (as the evaluator returns it).
    pub fn from_placed(placed: &zap_model::Placed) -> Placement {
        Placement {
            position: placed.position,
            rotation: placed.rotation,
            side: if placed.bottom { Side::Bottom } else { Side::Top },
            mirror: placed.mirror,
            locked: placed.locked,
        }
    }

    /// The child-to-parent transform: mirror, turn over (bottom), rotate, translate.
    pub fn frame(&self) -> Frame {
        // Mirroring about the x axis is mirroring about the y axis and half a turn.
        let half = match self.mirror {
            Some(PlaceAxis::X) => Angle(Angle::FULL_TURN.0 / 2),
            _ => Angle::ZERO,
        };
        Frame::new(
            Vec2::new(self.position.x, self.position.y),
            Angle(self.rotation.normalized().0 + half.0),
            self.side.is_bottom() != self.mirror.is_some(),
        )
    }
}

/// An instance's placement composed through its placed ancestors: in board coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorldPlacement {
    /// Instance frame to board frame.
    pub frame: Frame,
    /// The physical side the instance ends up on (a block on the bottom flips what it contains).
    pub side: Side,
    pub locked: bool,
}

impl WorldPlacement {
    /// Where a body in the frame of the instance stands on a board of this thickness, whose lower face lies at z = 0.
    pub fn pose(&self, thickness: Nm) -> Pose {
        let at = self.frame.translation;
        match self.side {
            Side::Top => Pose {
                at: [at.x, at.y, thickness],
                rot: [Angle::ZERO, Angle::ZERO, self.frame.rotation],
            },
            // Rx(180°) puts the body under the board and maps (x, y) to (x, -y); Rz(θ + 180°) then gives
            // R(θ)·(-x, y), the frame's mirror and rotation.
            Side::Bottom => {
                let half_turn = Angle(180_000_000);
                Pose {
                    at: [at.x, at.y, Nm::ZERO],
                    rot: [
                        half_turn,
                        Angle::ZERO,
                        // Both terms are in [0°, 360°): the sum cannot overflow.
                        Angle(self.frame.rotation.normalized().0 + half_turn.0).normalized(),
                    ],
                }
            }
        }
    }
}
/// The placements of a design, by instance path. A placement is relative to the nearest placed ancestor
/// instance (an unplaced block is transparent: its children are placed in the grandparent's frame).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placements {
    map: BTreeMap<Path, Placement>,
}

impl Placements {
    pub fn new() -> Placements {
        Placements::default()
    }

    /// The placements the evaluator derived from `place` statements, by instance path.
    pub fn from_placed<'a>(
        placed: impl IntoIterator<Item = (&'a Path, &'a zap_model::Placed)>,
    ) -> Placements {
        Placements {
            map: placed
                .into_iter()
                .map(|(path, p)| (path.clone(), Placement::from_placed(p)))
                .collect(),
        }
    }

    /// Sets the placement of `path`, returning the previous one.
    pub fn place(&mut self, path: Path, placement: Placement) -> Option<Placement> {
        self.map.insert(path, placement)
    }

    pub fn remove(&mut self, path: &Path) -> Option<Placement> {
        self.map.remove(path)
    }

    pub fn get(&self, path: &Path) -> Option<&Placement> {
        self.map.get(path)
    }

    /// In path order.
    pub fn iter(&self) -> impl Iterator<Item = (&Path, &Placement)> {
        self.map.iter()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The placements that lead to `path`, itself included, outermost first.
    fn chain(&self, path: &Path) -> impl Iterator<Item = &Placement> {
        let segments = path.segments();
        (1..=segments.len())
            // Only names start an instance step; `led[3]` is placed as `led[3]`, never as `led`.
            .filter(move |end| {
                !matches!(
                    segments.get(*end),
                    Some(Segment::Index(_) | Segment::Key(_) | Segment::Made(_))
                )
            })
            .filter_map(move |end| self.map.get(&segments[..end]))
    }

    fn is_bottom(&self, path: &Path) -> bool {
        self.chain(path).filter(|p| p.side.is_bottom()).count() % 2 == 1
    }

    /// Whether the layout of the module `path` lies mirrored on the side of the board it is on.
    pub fn is_mirrored(&self, path: &Path) -> bool {
        self.frame(path).is_some_and(|f| f.mirror != self.is_bottom(path))
    }
    /// The transform from the frame of the instance `path` to the board. In a mirrored module it mirrors what the
    /// instance's layout states, on the side of the board it is on. `None` if `path` itself has no placement, or if
    /// composing overflows.
    pub fn frame(&self, path: &Path) -> Option<Frame> {
        self.map.get(path)?;
        let mut frame = Frame::IDENTITY;
        for placement in self.chain(path) {
            frame = placement.frame().then(&frame)?;
        }
        Some(frame)
    }

    /// The placement of `path` as a tool shows and changes it: where it lies on the board and how it is turned there. That
    /// of something inside a placed instance is composed with the placements around it, its own `mirror` left as stated.
    /// `None` if `path` itself has no placement, or if composing overflows.
    pub fn on_board(&self, path: &Path) -> Option<Placement> {
        let own = *self.map.get(path)?;
        let depth = self.chain(path).count();
        if depth == 1 {
            return Some(own);
        }
        let plain = Placement { mirror: None, ..own };
        let around = self.chain(path).take(depth - 1);
        let (mut frame, mut bottom) = (Frame::IDENTITY, false);
        for placement in around.chain([&plain]) {
            frame = placement.frame().then(&frame)?;
            bottom ^= placement.side.is_bottom();
        }
        let frame = package_frame(frame, bottom)?;
        Some(Placement {
            position: Point2::new(frame.translation.x, frame.translation.y),
            rotation: frame.rotation.normalized(),
            side: if bottom { Side::Bottom } else { Side::Top },
            ..own
        })
    }

    /// The board placement of the part `path`: its own placement composed with those of its placed ancestors.
    /// `None` if `path` itself has no placement, or if composing overflows.
    pub fn world(&self, path: &Path) -> Option<WorldPlacement> {
        let own = self.map.get(path)?;
        let (mut frame, mut bottom) = (Frame::IDENTITY, false);
        for placement in self.chain(path) {
            frame = placement.frame().then(&frame)?;
            bottom ^= placement.side.is_bottom();
        }
        Some(WorldPlacement {
            frame: package_frame(frame, bottom)?,
            side: if bottom { Side::Bottom } else { Side::Top },
            locked: own.locked,
        })
    }
}

/// `frame` for a package: it has no mirror image, so in a mirrored module its x axis points where the mirror image of the
/// x axis does, and its y axis the other way.
fn package_frame(frame: Frame, bottom: bool) -> Option<Frame> {
    if frame.mirror == bottom {
        return Some(frame);
    }
    let own_x = Frame::new(Vec2::new(Nm::ZERO, Nm::ZERO), Angle(Angle::FULL_TURN.0 / 2), true);
    own_x.then(&frame)
}
