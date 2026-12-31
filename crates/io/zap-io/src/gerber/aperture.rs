//! Apertures: a pad shape at a rotation normalized to the simplest Gerber aperture that images it
//! exactly. Standard apertures (`C`, `R`, `O`) cover every shape at multiples of 90°; other angles and
//! rounded rectangles use three macros whose parameters are the shape's corner points, already rotated,
//! so the macro bodies need no trigonometry and every reader evaluates them the same way.

use zap_base::num::{Angle, Nm, Vec2};

use crate::gerber::fmt::mm;
use crate::gerber::model::PadShape;

#[cfg(test)]
mod tests;

/// A point relative to the flash position, in nanometers.
pub type Offset = (i64, i64);

/// An aperture as written in an `%AD` statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Aperture {
    Circle(Nm),
    Rect(Nm, Nm),
    Obround(Nm, Nm),
    /// Macro `RoundRect`: corner circle diameter and the four corner centers, counterclockwise.
    RoundRect {
        diameter: Nm,
        corners: [Offset; 4],
    },
    /// Macro `RotRect`: the four corners, counterclockwise.
    RotRect {
        corners: [Offset; 4],
    },
    /// Macro `RotObround`: the diameter and the two end centers.
    RotObround {
        diameter: Nm,
        ends: [Offset; 2],
    },
}

/// The macros an aperture list may need, by name, in the order they are written.
pub const MACROS: [(&str, &str); 3] = [
    (
        "RoundRect",
        "0 Rounded rectangle: $1 corner diameter, $2..$9 corner centers counterclockwise*\n\
         4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*\n\
         1,1,$1,$2,$3*\n\
         1,1,$1,$4,$5*\n\
         1,1,$1,$6,$7*\n\
         1,1,$1,$8,$9*\n\
         20,1,$1,$2,$3,$4,$5,0*\n\
         20,1,$1,$4,$5,$6,$7,0*\n\
         20,1,$1,$6,$7,$8,$9,0*\n\
         20,1,$1,$8,$9,$2,$3,0*",
    ),
    (
        "RotRect",
        "0 Rotated rectangle: $1..$8 corners counterclockwise*\n\
         4,1,4,$1,$2,$3,$4,$5,$6,$7,$8,$1,$2,0*",
    ),
    (
        "RotObround",
        "0 Rotated obround: $1 diameter, $2..$5 end centers*\n\
         1,1,$1,$2,$3*\n\
         1,1,$1,$4,$5*\n\
         20,1,$1,$2,$3,$4,$5,0*",
    ),
];

impl Aperture {
    /// The simplest aperture for `shape` turned by `rotation`; `None` if a corner overflows.
    pub fn of(shape: PadShape, rotation: Angle) -> Option<Aperture> {
        // Every shape is symmetric under a half turn.
        let rotation = Angle(rotation.normalized().0 % 180_000_000);
        let quarter = rotation.quarter_turns();
        let swap = |w: Nm, h: Nm| if quarter == Some(1) { (h, w) } else { (w, h) };
        match shape {
            PadShape::Circle { diameter } => Some(Aperture::Circle(diameter)),
            PadShape::Obround { w, h } if w == h => Some(Aperture::Circle(w)),
            PadShape::RoundRect { w, h, r } if r.0 <= 0 => Aperture::of(PadShape::Rect { w, h }, rotation),
            PadShape::RoundRect { w, h, r } if 2 * r.0 >= w.0.min(h.0) => {
                Aperture::of(PadShape::Obround { w, h }, rotation)
            }
            PadShape::Rect { w, h } => match quarter {
                Some(_) => {
                    let (w, h) = swap(w, h);
                    Some(Aperture::Rect(w, h))
                }
                None => Some(Aperture::RotRect {
                    corners: corners(w.0 / 2, h.0 / 2, rotation)?,
                }),
            },
            PadShape::Obround { w, h } => match quarter {
                Some(_) => {
                    let (w, h) = swap(w, h);
                    Some(Aperture::Obround(w, h))
                }
                None => {
                    let d = w.min(h);
                    let half = (w.0.max(h.0) - d.0) / 2;
                    let axis = if w > h {
                        Vec2::new(Nm(half), Nm(0))
                    } else {
                        Vec2::new(Nm(0), Nm(half))
                    };
                    let a = axis.rotate(rotation)?;
                    Some(Aperture::RotObround {
                        diameter: d,
                        ends: [(-a.x.0, -a.y.0), (a.x.0, a.y.0)],
                    })
                }
            },
            PadShape::RoundRect { w, h, r } => Some(Aperture::RoundRect {
                diameter: Nm(2 * r.0),
                corners: corners(w.0 / 2 - r.0, h.0 / 2 - r.0, rotation)?,
            }),
        }
    }

    /// The text after `%ADDnn`: `C,0.5`, `RoundRect,0.25X-0.4X..`.
    pub fn definition(&self) -> String {
        let join =
            |values: &[i64]| -> String { values.iter().map(|v| mm(Nm(*v))).collect::<Vec<_>>().join("X") };
        match self {
            Aperture::Circle(d) => format!("C,{}", mm(*d)),
            Aperture::Rect(w, h) => format!("R,{}X{}", mm(*w), mm(*h)),
            Aperture::Obround(w, h) => format!("O,{}X{}", mm(*w), mm(*h)),
            Aperture::RoundRect { diameter, corners } => {
                let mut v = vec![diameter.0];
                v.extend(corners.iter().flat_map(|(x, y)| [*x, *y]));
                format!("RoundRect,{}", join(&v))
            }
            Aperture::RotRect { corners } => {
                let v: Vec<i64> = corners.iter().flat_map(|(x, y)| [*x, *y]).collect();
                format!("RotRect,{}", join(&v))
            }
            Aperture::RotObround { diameter, ends } => {
                let mut v = vec![diameter.0];
                v.extend(ends.iter().flat_map(|(x, y)| [*x, *y]));
                format!("RotObround,{}", join(&v))
            }
        }
    }

    /// The macro this aperture instantiates, if any.
    pub fn macro_name(&self) -> Option<&'static str> {
        match self {
            Aperture::RoundRect { .. } => Some("RoundRect"),
            Aperture::RotRect { .. } => Some("RotRect"),
            Aperture::RotObround { .. } => Some("RotObround"),
            _ => None,
        }
    }
}

/// The corners `(±hx, ±hy)` turned by `rotation`, counterclockwise from the lower left.
fn corners(hx: i64, hy: i64, rotation: Angle) -> Option<[Offset; 4]> {
    let mut out = [(0, 0); 4];
    for (slot, (x, y)) in out.iter_mut().zip([(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)]) {
        let v = Vec2::new(Nm(x), Nm(y)).rotate(rotation)?;
        *slot = (v.x.0, v.y.0);
    }
    Some(out)
}
