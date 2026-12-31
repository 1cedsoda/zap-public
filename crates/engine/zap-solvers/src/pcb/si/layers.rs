use zap_base::num::Nm;

use super::{Above, Cover, Dielectric, Line, SiError};

/// A layer of a board as the line needs it, listed from the top side to the bottom side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Layer {
    Copper {
        thickness: Nm,
    },
    /// Laminate; between two copper layers its height is the distance of their facing surfaces.
    Dielectric(Dielectric),
    /// A coat over the outer copper that follows its shape, with its thickness over laminate and over copper.
    Coat {
        on_base: Nm,
        on_trace: Nm,
        er: f64,
    },
}

/// The dimensions of the copper on the signal layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trace {
    pub width: Nm,
    pub pair_gap: Option<Nm>,
    pub coplanar_gap: Option<Nm>,
}

/// What lies between a signal and the next plane, or the outside, in one direction.
#[derive(Debug, Default)]
struct Side {
    height: i64,
    /// Sum of height over permittivity: laminates between trace and plane act in series.
    series: f64,
    plane: bool,
    coat: Option<Cover>,
}

impl Side {
    fn of<'a>(layers: impl Iterator<Item = (usize, &'a Layer)>, planes: &[usize]) -> Side {
        let mut side = Side::default();
        // Copper without a plane on it is etched away at the trace and filled with resin of the laminate next to
        // it.
        let (mut filling, mut er) = (0, None);
        for (i, layer) in layers {
            match *layer {
                Layer::Copper { .. } if planes.contains(&i) => {
                    side.plane = true;
                    break;
                }
                Layer::Copper { thickness } => match er {
                    Some(er) => side.add(thickness.0, er),
                    None => filling += thickness.0,
                },
                Layer::Dielectric(d) => {
                    side.add(d.height.0.saturating_add(filling), d.er);
                    filling = 0;
                    er = Some(d.er);
                }
                Layer::Coat {
                    on_base,
                    on_trace,
                    er,
                } => {
                    side.coat = Some(Cover {
                        on_base,
                        on_trace,
                        er,
                    })
                }
            }
        }
        side
    }

    fn add(&mut self, height: i64, er: f64) {
        self.height = self.height.saturating_add(height);
        self.series += height as f64 / er;
    }

    fn dielectric(&self) -> Option<Dielectric> {
        (self.height > 0).then(|| Dielectric {
            height: Nm(self.height),
            er: self.height as f64 / self.series,
        })
    }
}

/// The line that a trace on copper layer `signal` makes with the nearest of `planes` below and above it.
/// Several laminates in between count as one of the same height and series capacitance. With a plane on one side
/// only, laminate on the other side becomes a cover; a coat over such laminate is left out.
///
/// # Errors
/// [`SiError::Layer`] if `signal` or a plane is not a copper layer, [`SiError::NoReference`] without a plane on
/// either side, [`SiError::Geometry`] if the layers or the trace give a malformed line.
pub fn line_on(layers: &[Layer], signal: usize, planes: &[usize], trace: Trace) -> Result<Line, SiError> {
    let copper = |i: usize| match layers.get(i) {
        Some(Layer::Copper { thickness }) => Ok(*thickness),
        _ => Err(SiError::layer(i)),
    };
    let thickness = copper(signal)?;
    for &p in planes {
        copper(p)?;
    }
    if planes.contains(&signal) {
        return Err(SiError::layer(signal));
    }
    let up = Side::of(layers.iter().enumerate().take(signal).rev(), planes);
    let down = Side::of(layers.iter().enumerate().skip(signal + 1), planes);
    let (near, far) = if down.plane { (down, up) } else { (up, down) };
    if !near.plane {
        return Err(SiError::no_reference(signal));
    }
    let above = match (far.dielectric(), far.coat) {
        (Some(d), _) if far.plane => Above::Plane(d),
        (Some(d), _) => Above::Open(Some(Cover::embedding(d.height, thickness, d.er))),
        (None, coat) => Above::Open(coat),
    };
    let line = Line {
        width: trace.width,
        thickness,
        pair_gap: trace.pair_gap,
        coplanar_gap: trace.coplanar_gap,
        below: near
            .dielectric()
            .ok_or_else(|| SiError::geometry("below.height"))?,
        above,
    };
    line.check()?;
    Ok(line)
}
