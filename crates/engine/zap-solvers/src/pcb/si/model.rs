use zap_base::num::Nm;

use super::closed::stripline::Sides;
use super::closed::{coplanar, microstrip, stripline};
use super::impedance::Modes;
use super::line::{Above, Line};

/// A closed-form model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Model {
    Microstrip,
    /// A microstrip under solder mask or laminate.
    CoveredMicrostrip,
    /// Centred or off-centre, with one or two dielectrics.
    Stripline,
    /// A coplanar waveguide over a ground plane.
    GroundedCoplanar,
    MicrostripPair,
    StriplinePair,
}

/// A ratio that says how far a line is from what a model was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Parameter {
    /// Trace width over the height to the plane, the smaller one between two planes.
    WidthToHeight,
    /// Copper thickness over the same height.
    ThicknessToHeight,
    ThicknessToWidth,
    /// Pair gap over the same height.
    GapToHeight,
    ThicknessToGap,
    CoplanarGapToHeight,
    ThicknessToCoplanarGap,
    /// The larger height over the smaller one between two planes.
    HeightRatio,
    /// Permittivity below the trace over the one above it, or the inverse, whichever is above 1.
    PermittivityRatio,
    /// The larger permittivity next to the trace.
    Permittivity,
    /// Height of the cover's top over the substrate, over the substrate's height.
    CoverToHeight,
    CoverPermittivity,
}

/// The values of a parameter for which a model holds its error.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub parameter: Parameter,
    pub min: f64,
    pub max: f64,
}

/// A line that leaves the range of its model: the error of the model is not known there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Excursion {
    pub range: Range,
    pub value: f64,
}

/// What is known about a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelInfo {
    pub name: &'static str,
    pub references: &'static [&'static str],
    pub ranges: &'static [Range],
    /// Largest relative error of an impedance within the ranges, against the field solver (`tests.rs`).
    pub impedance_error: f64,
    /// The same for the delay per length.
    pub delay_error: f64,
}

const HAMMERSTAD: &str = "E. Hammerstad, O. Jensen, \"Accurate Models for Microstrip Computer-Aided Design\", \
    IEEE MTT-S Digest, 1980, pp. 407-409";
const KIRSCHNING: &str = "M. Kirschning, R. H. Jansen, \"Accurate Wide-Range Design Equations for the \
    Frequency-Dependent Characteristic of Parallel Coupled Microstrip Lines\", IEEE Trans. MTT-32, 1984, \
    pp. 83-90 (corrected MTT-33, 1985, p. 288)";
const JANSEN: &str = "R. H. Jansen, \"High-Speed Computation of Single and Coupled Microstrip Parameters \
    Including Dispersion, High-Order Modes, Loss and Finite Strip Thickness\", IEEE Trans. MTT-26, 1978, \
    pp. 75-82";
const SVACINA: &str = "J. Svacina, \"Analysis of Multilayer Microstrip Lines by a Conformal Mapping Method\", \
    IEEE Trans. MTT-40, 1992, pp. 769-772";
const WHEELER: &str = "H. A. Wheeler, \"Transmission-Line Properties of a Strip Line Between Parallel Planes\", \
    IEEE Trans. MTT-26, 1978, pp. 866-876";
const COHN_1954: &str = "S. B. Cohn, \"Characteristic Impedance of the Shielded-Strip Transmission Line\", \
    IRE Trans. MTT-2, 1954, pp. 52-57";
const COHN_1955: &str = "S. B. Cohn, \"Shielded Coupled-Strip Transmission Line\", IRE Trans. MTT-3, 1955, \
    pp. 29-38";
const WADELL: &str = "B. C. Wadell, \"Transmission Line Design Handbook\", Artech House, 1991, section 3.6.3 \
    (off-centre strip as two centred ones)";
const GHIONE: &str = "G. Ghione, C. U. Naldi, \"Coplanar Waveguides for MMIC Applications\", IEEE Trans. \
    MTT-35, 1987, pp. 260-267";

const fn range(parameter: Parameter, min: f64, max: f64) -> Range {
    Range { parameter, min, max }
}

impl Model {
    pub const ALL: [Model; 6] = [
        Model::Microstrip,
        Model::CoveredMicrostrip,
        Model::Stripline,
        Model::GroundedCoplanar,
        Model::MicrostripPair,
        Model::StriplinePair,
    ];

    pub const fn info(self) -> ModelInfo {
        use Parameter as P;
        match self {
            Model::Microstrip => ModelInfo {
                name: "microstrip",
                references: &[HAMMERSTAD],
                ranges: const {
                    &[
                        range(P::WidthToHeight, 0.1, 20.0),
                        range(P::ThicknessToHeight, 0.0, 0.5),
                        range(P::ThicknessToWidth, 0.0, 0.5),
                        range(P::Permittivity, 2.0, 10.0),
                    ]
                },
                impedance_error: 0.01,
                delay_error: 0.01,
            },
            Model::CoveredMicrostrip => ModelInfo {
                name: "covered microstrip",
                references: &[HAMMERSTAD, SVACINA],
                ranges: const {
                    &[
                        range(P::WidthToHeight, 0.1, 20.0),
                        range(P::ThicknessToHeight, 0.0, 0.5),
                        range(P::ThicknessToWidth, 0.0, 0.5),
                        range(P::Permittivity, 2.0, 6.0),
                        range(P::CoverToHeight, 0.02, 2.0),
                        range(P::CoverPermittivity, 2.0, 6.0),
                    ]
                },
                impedance_error: 0.03,
                delay_error: 0.03,
            },
            Model::Stripline => ModelInfo {
                name: "stripline",
                references: &[WHEELER, COHN_1954, WADELL],
                ranges: const {
                    &[
                        range(P::WidthToHeight, 0.1, 20.0),
                        range(P::ThicknessToHeight, 0.0, 0.5),
                        range(P::ThicknessToWidth, 0.0, 0.5),
                        range(P::HeightRatio, 1.0, 10.0),
                        range(P::PermittivityRatio, 1.0, 1.33),
                        range(P::Permittivity, 2.0, 10.0),
                    ]
                },
                impedance_error: 0.025,
                delay_error: 0.01,
            },
            Model::GroundedCoplanar => ModelInfo {
                name: "grounded coplanar waveguide",
                references: &[GHIONE],
                ranges: const {
                    &[
                        range(P::WidthToHeight, 0.1, 5.0),
                        range(P::ThicknessToCoplanarGap, 0.0, 0.5),
                        range(P::ThicknessToWidth, 0.0, 0.5),
                        range(P::CoplanarGapToHeight, 0.05, 2.0),
                        range(P::Permittivity, 2.0, 10.0),
                    ]
                },
                impedance_error: 0.055,
                delay_error: 0.035,
            },
            Model::MicrostripPair => ModelInfo {
                name: "edge-coupled microstrip",
                references: &[KIRSCHNING, HAMMERSTAD, JANSEN],
                ranges: const {
                    &[
                        range(P::WidthToHeight, 0.1, 10.0),
                        range(P::GapToHeight, 0.1, 10.0),
                        range(P::ThicknessToHeight, 0.0, 0.5),
                        range(P::ThicknessToWidth, 0.0, 0.5),
                        range(P::ThicknessToGap, 0.0, 0.5),
                        range(P::Permittivity, 2.0, 10.0),
                    ]
                },
                impedance_error: 0.035,
                delay_error: 0.03,
            },
            Model::StriplinePair => ModelInfo {
                name: "edge-coupled stripline",
                references: &[COHN_1955, COHN_1954, WHEELER, WADELL],
                ranges: const {
                    &[
                        range(P::WidthToHeight, 0.1, 20.0),
                        range(P::GapToHeight, 0.1, 10.0),
                        range(P::ThicknessToHeight, 0.0, 0.5),
                        range(P::ThicknessToWidth, 0.0, 0.5),
                        range(P::ThicknessToGap, 0.0, 0.5),
                        range(P::HeightRatio, 1.0, 10.0),
                        range(P::PermittivityRatio, 1.0, 1.33),
                        range(P::Permittivity, 2.0, 10.0),
                    ]
                },
                impedance_error: 0.06,
                delay_error: 0.015,
            },
        }
    }

    /// The model for the kind of cross-section, whether or not its range covers the numbers.
    pub fn of(line: &Line) -> Option<Model> {
        match (line.pair_gap, line.coplanar_gap, cover(line), line.above) {
            (None, None, _, Above::Plane(_)) => Some(Model::Stripline),
            (Some(_), None, _, Above::Plane(_)) => Some(Model::StriplinePair),
            (None, None, None, Above::Open(_)) => Some(Model::Microstrip),
            (None, None, Some(_), Above::Open(_)) => Some(Model::CoveredMicrostrip),
            (None, Some(_), None, Above::Open(_)) => Some(Model::GroundedCoplanar),
            (Some(_), None, None, Above::Open(_)) => Some(Model::MicrostripPair),
            _ => None,
        }
    }

    /// Where the line leaves the ranges of the model.
    pub fn excursions(self, line: &Line) -> Vec<Excursion> {
        let values = parameters(line);
        self.info()
            .ranges
            .iter()
            .filter_map(|&range| {
                let &(_, value) = values.iter().find(|(p, _)| *p == range.parameter)?;
                // A ratio of whole nanometres that meets the limit may miss it by rounding.
                let slack = 1e-9 * range.max;
                (value < range.min - slack || value > range.max + slack).then_some(Excursion { range, value })
            })
            .collect()
    }
}

/// The cover, if it changes anything.
fn cover(line: &Line) -> Option<super::Cover> {
    match line.above {
        Above::Open(c) => c.filter(|c| c.er > 1.0 && c.on_base.0.max(c.on_trace.0) > 0),
        Above::Plane(_) => None,
    }
}

/// Lengths are at most 1 m in nanometres, so the conversion is exact.
fn f(x: Nm) -> f64 {
    x.0 as f64
}

/// Height over the substrate up to which the cover counts as filling the space. A coat that follows the copper
/// fills less than its height over the trace would say; a quarter of the copper's thickness, fitted to the
/// field solver, stands for the coat on the flanks.
fn cover_top(line: &Line, cover: &super::Cover) -> f64 {
    let coat = f(cover.on_trace) + 0.25 * f(line.thickness);
    coat.max(f(cover.on_base))
}

fn parameters(line: &Line) -> Vec<(Parameter, f64)> {
    let (w, t) = (f(line.width), f(line.thickness));
    let mut h = f(line.below.height);
    let mut er = line.below.er;
    let mut values = Vec::with_capacity(12);
    if let Above::Plane(d) = line.above {
        let up = f(d.height);
        values.push((Parameter::HeightRatio, h.max(up) / h.min(up)));
        values.push((Parameter::PermittivityRatio, er.max(d.er) / er.min(d.er)));
        h = h.min(up);
        er = er.max(d.er);
    }
    if let Some(c) = cover(line) {
        values.push((Parameter::CoverToHeight, cover_top(line, &c) / h));
        values.push((Parameter::CoverPermittivity, c.er));
    }
    if let Some(g) = line.pair_gap.map(f) {
        values.push((Parameter::GapToHeight, g / h));
        values.push((Parameter::ThicknessToGap, t / g));
    }
    if let Some(g) = line.coplanar_gap.map(f) {
        values.push((Parameter::CoplanarGapToHeight, g / h));
        values.push((Parameter::ThicknessToCoplanarGap, t / g));
    }
    values.push((Parameter::WidthToHeight, w / h));
    values.push((Parameter::ThicknessToHeight, t / h));
    values.push((Parameter::ThicknessToWidth, t / w));
    values.push((Parameter::Permittivity, er));
    values
}

/// Impedance and effective permittivity of each mode of a checked line by its closed form.
pub(super) fn closed_form(line: &Line) -> Option<(Model, Modes<(f64, f64)>)> {
    let model = Model::of(line)?;
    let (w, t, h, er) = (
        f(line.width),
        f(line.thickness),
        f(line.below.height),
        line.below.er,
    );
    let pair = |[even, odd]: [(f64, f64); 2]| Modes::Pair { even, odd };
    let modes = match (line.above, line.pair_gap, line.coplanar_gap) {
        (Above::Plane(d), gap, _) => {
            let sides = Sides {
                below: (h, er),
                above: (f(d.height), d.er),
            };
            match gap {
                Some(g) => pair(stripline::pair(w, f(g), t, sides)),
                None => Modes::Single(stripline::single(w, t, sides)),
            }
        }
        (Above::Open(_), Some(g), _) => pair(microstrip::pair(w / h, f(g) / h, t / h, er)),
        (Above::Open(_), None, Some(g)) => Modes::Single(coplanar::single(w, f(g), t, h, er)),
        (Above::Open(_), None, None) => {
            let (z, e) = microstrip::single(w / h, t / h, er);
            let under = cover(line).map_or(e, |c| {
                microstrip::covered(w / h, cover_top(line, &c) / h, e, er, c.er)
            });
            Modes::Single((z * zap_base::num::math::sqrt(e / under), under))
        }
    };
    Some((model, modes))
}
