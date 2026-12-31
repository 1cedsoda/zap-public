//! Frames: placements of a child coordinate system in its parent (`docs/02-core.typ`, "Frames").

use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::sketch::arith::{norm_angle, pt, vec2};
use crate::sketch::value::{Dir, Line};

#[cfg(test)]
mod tests;

/// A rigid 2D transform from child to parent coordinates:
/// `p ↦ translation + R(rotation) · M · p`, where `M` mirrors across the child's y axis (`(x, y) ↦ (−x, y)`)
/// when `mirror` is set. Mirroring across the y axis is what flipping a part to the far side of a board
/// does; any other mirror axis is this mirror plus a rotation.
///
/// Rotations compose as exact angles, so a chain of frames never drifts. Applying a frame to a point is
/// exact for multiples of 90° and rounded half away from zero otherwise (`Vec2::rotate` in `zap_base::num`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Frame {
    pub translation: Vec2,
    pub rotation: Angle,
    pub mirror: bool,
}

impl Default for Frame {
    fn default() -> Frame {
        Frame::IDENTITY
    }
}

impl Frame {
    pub const IDENTITY: Frame = Frame {
        translation: Vec2 { x: Nm(0), y: Nm(0) },
        rotation: Angle(0),
        mirror: false,
    };

    pub fn new(translation: Vec2, rotation: Angle, mirror: bool) -> Frame {
        Frame {
            translation,
            rotation: rotation.normalized(),
            mirror,
        }
    }

    pub fn translate(v: Vec2) -> Frame {
        Frame {
            translation: v,
            ..Frame::IDENTITY
        }
    }

    pub fn rotate(a: Angle) -> Frame {
        Frame::new(Frame::IDENTITY.translation, a, false)
    }

    pub fn mirrored() -> Frame {
        Frame {
            mirror: true,
            ..Frame::IDENTITY
        }
    }

    /// The linear part `R · M` applied to a vector.
    pub fn apply_vec(&self, v: Vec2) -> Option<Vec2> {
        let x = if self.mirror { v.x.checked_neg()? } else { v.x };
        Vec2 { x, y: v.y }.rotate(self.rotation)
    }

    pub fn apply_point(&self, p: Point2) -> Option<Point2> {
        let v = self.apply_vec(Vec2 { x: p.x, y: p.y })?;
        pt(self.translation.x.0, self.translation.y.0).checked_add(v)
    }

    pub fn apply_dir(&self, d: Dir) -> Dir {
        let d = if self.mirror {
            Dir::new(-d.dx(), d.dy()).unwrap_or(d)
        } else {
            d
        };
        d.rotated(self.rotation)
    }

    /// Maps a direction angle (counterclockwise from +x); exact.
    pub fn apply_angle(&self, a: Angle) -> Angle {
        let local = if self.mirror {
            180_000_000 - i128::from(a.0)
        } else {
            i128::from(a.0)
        };
        norm_angle(local + i128::from(self.rotation.0))
    }

    pub fn apply_line(&self, l: Line) -> Option<Line> {
        Some(Line {
            through: self.apply_point(l.through)?,
            dir: self.apply_dir(l.dir),
        })
    }

    /// `self` first, then `outer`: the frame of a grandchild in its grandparent when `self` places the
    /// grandchild in the child and `outer` places the child in the grandparent. The rotation is exact; the
    /// translation is `outer` applied to `self.translation` (rounded only if `outer` is not a multiple of 90°).
    pub fn then(&self, outer: &Frame) -> Option<Frame> {
        // M · R(θ) = R(−θ) · M, so pulling the inner rotation through the outer mirror negates it.
        let inner = i128::from(self.rotation.0);
        let rotation = if outer.mirror {
            norm_angle(i128::from(outer.rotation.0) - inner)
        } else {
            norm_angle(i128::from(outer.rotation.0) + inner)
        };
        let t = outer.apply_point(pt(self.translation.x.0, self.translation.y.0))?;
        Some(Frame {
            translation: vec2(t.x.0, t.y.0),
            rotation,
            mirror: self.mirror != outer.mirror,
        })
    }

    /// The parent-to-child frame. Exact when the rotation is a multiple of 90°; otherwise the translation is
    /// rounded, so `f.then(&f.inverse())` may be off by a nanometer.
    pub fn inverse(&self) -> Option<Frame> {
        // (R(θ)·M)⁻¹ = M·R(−θ), which is R(θ)·M with a mirror and R(−θ) without.
        let rotation = if self.mirror {
            self.rotation.normalized()
        } else {
            norm_angle(-i128::from(self.rotation.0))
        };
        let linear = Frame {
            translation: Frame::IDENTITY.translation,
            rotation,
            mirror: self.mirror,
        };
        // Rounding half away from zero is odd-symmetric, so −round(L(t)) equals round(−L(t)).
        let t = linear.apply_vec(self.translation)?.checked_neg()?;
        Some(Frame {
            translation: t,
            ..linear
        })
    }

    /// Whether this frame maps every integer point to an integer point without rounding.
    pub fn is_exact(&self) -> bool {
        self.rotation.quarter_turns().is_some()
    }
}
