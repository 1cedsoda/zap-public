use zap_base::num::Nm;

use super::SiError;
use super::field::{Conductor, Rect, Region, Role, Section, Wall};

/// Coordinates stay far from overflow in every derived cross-section.
const MAX_DIMENSION: i64 = 1_000_000_000;

/// A homogeneous dielectric between the trace and a plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dielectric {
    pub height: Nm,
    /// Relative permittivity at the frequency of interest.
    pub er: f64,
}

/// Dielectric over a trace without a plane above it, with air beyond.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cover {
    /// Thickness next to the trace, from the surface the trace lies on.
    pub on_base: Nm,
    /// Thickness on top of the trace. The flanks are coated as thick, as far as `on_base` does not bury them.
    pub on_trace: Nm,
    pub er: f64,
}

impl Cover {
    /// A coat that follows the copper, such as solder mask.
    pub fn conformal(thickness: Nm, er: f64) -> Cover {
        Cover {
            on_base: thickness,
            on_trace: thickness,
            er,
        }
    }

    /// Laminate pressed over a trace of the given thickness, flat on top (embedded microstrip).
    pub fn embedding(on_trace: Nm, trace_thickness: Nm, er: f64) -> Cover {
        Cover {
            on_base: Nm(on_trace.0.saturating_add(trace_thickness.0)),
            on_trace,
            er,
        }
    }
}

/// What lies on the far side of the trace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Above {
    /// Air, over an optional cover: a microstrip.
    Open(Option<Cover>),
    /// A second plane: a stripline. The height is from the top of the trace to the plane.
    Plane(Dielectric),
}

/// The cross-section of a trace or of an edge-coupled pair over a reference plane. A line on the bottom side
/// is the same line seen from below.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub width: Nm,
    /// Copper thickness of the trace (and of the coplanar ground).
    pub thickness: Nm,
    /// Edge to edge distance of the two traces of a pair; `None` is a single trace.
    pub pair_gap: Option<Nm>,
    /// Distance to ground copper on the same layer on both sides.
    pub coplanar_gap: Option<Nm>,
    pub below: Dielectric,
    pub above: Above,
}

impl Line {
    /// # Errors
    /// [`SiError::Geometry`] for a dimension that is not positive (thicknesses may be zero) or above 1 m, and
    /// for a permittivity below 1.
    pub fn check(&self) -> Result<(), SiError> {
        let length = |field, v: Nm, min| {
            if (min..=MAX_DIMENSION).contains(&v.0) {
                Ok(())
            } else {
                Err(SiError::geometry(field))
            }
        };
        let er = |field, v: f64| {
            if v.is_finite() && v >= 1.0 {
                Ok(())
            } else {
                Err(SiError::geometry(field))
            }
        };
        length("width", self.width, 1)?;
        length("thickness", self.thickness, 0)?;
        length("pair_gap", self.pair_gap.unwrap_or(Nm(1)), 1)?;
        length("coplanar_gap", self.coplanar_gap.unwrap_or(Nm(1)), 1)?;
        length("below.height", self.below.height, 1)?;
        er("below.er", self.below.er)?;
        match self.above {
            Above::Open(None) => Ok(()),
            Above::Open(Some(c)) => {
                length("cover.on_base", c.on_base, 0)?;
                length("cover.on_trace", c.on_trace, 0)?;
                er("cover.er", c.er)
            }
            Above::Plane(d) => {
                length("above.height", d.height, 1)?;
                er("above.er", d.er)
            }
        }
    }

    /// The cross-section for the field solver, in a box so large that its walls do not matter.
    pub fn section(&self) -> Section {
        let (w, t, h) = (self.width.0, self.thickness.0, self.below.height.0);
        let pitch = self.pair_gap.map_or(0, |g| (w + g.0) / 2);
        // An odd sum of width and gap would shift one trace by half a nanometre; the gap decides.
        let traces: Vec<(i64, i64)> = match self.pair_gap {
            None => vec![(-(w / 2), w - w / 2)],
            Some(g) => {
                let left = -(g.0 / 2);
                vec![(left - w, left), (left + g.0, left + g.0 + w)]
            }
        };
        let half = pitch + w;
        let coplanar = self.coplanar_gap.map_or(0, |g| g.0);
        let (top, far) = match self.above {
            Above::Open(cover) => {
                let cover = cover.map_or(0, |c| c.on_base.0.max(c.on_trace.0));
                let far = 60 * (half + h + t + cover + coplanar);
                (far, far)
            }
            // The field between two planes decays as exp(-πx/b).
            Above::Plane(d) => {
                let b = h + t + d.height.0;
                (b, half + coplanar + 8 * b)
            }
        };
        let rect = |x0, y0, x1, y1| Rect {
            x0: Nm(x0),
            y0: Nm(y0),
            x1: Nm(x1),
            y1: Nm(y1),
        };
        let bounds = rect(-far, 0, far, top);

        let mut copper: Vec<(i64, i64, Role)> = traces
            .iter()
            .enumerate()
            .map(|(i, &(x0, x1))| (x0, x1, Role::Signal(i)))
            .collect();
        if let (Some(g), Some(first), Some(last)) = (self.coplanar_gap, traces.first(), traces.last()) {
            copper.insert(0, (-far, first.0 - g.0, Role::Ground));
            copper.push((last.1 + g.0, far, Role::Ground));
        }

        let mut regions = vec![Region {
            rect: rect(-far, 0, far, h),
            er: self.below.er,
        }];
        match self.above {
            Above::Open(None) => {}
            Above::Open(Some(c)) => {
                let mut coat = |x0: i64, y1, x1: i64| {
                    let r = rect(x0.max(-far), h, x1.min(far), y1);
                    if r.y1 > r.y0 {
                        regions.push(Region { rect: r, er: c.er });
                    }
                };
                coat(-far, h + c.on_base.0, far);
                if t + c.on_trace.0 > c.on_base.0 {
                    for &(x0, x1, _) in &copper {
                        coat(x0 - c.on_trace.0, h + t + c.on_trace.0, x1 + c.on_trace.0);
                    }
                }
            }
            // The boundary between two laminates lies at mid-trace, as the closed form assumes: which side the
            // resin fills depends on the build-up, and both fill in part.
            Above::Plane(d) => {
                regions[0].rect.y1 = Nm(h + t / 2);
                regions.push(Region {
                    rect: rect(-far, h + t / 2, far, top),
                    er: d.er,
                });
            }
        }
        Section {
            bounds,
            bottom: Wall::Ground,
            top: match self.above {
                Above::Open(_) => Wall::Open,
                Above::Plane(_) => Wall::Ground,
            },
            sides: Wall::Open,
            regions,
            conductors: copper
                .into_iter()
                .map(|(x0, x1, role)| Conductor {
                    rect: rect(x0, h, x1, h + t),
                    role,
                })
                .collect(),
        }
    }
}
